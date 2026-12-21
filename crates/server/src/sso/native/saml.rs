//! SP-initiated SAML 2.0, Redirect out and POST back.
use super::*;
use anyhow::ensure;
use base64::{engine::general_purpose::STANDARD, Engine};
use chrono::{DateTime, Utc};
use flate2::{write::DeflateEncoder, Compression};
use papillon_package::xml::esc_attr;
use roxmltree::Node;
use std::{fs, io::Write, process::Command};

const A: &str = "urn:oasis:names:tc:SAML:2.0:assertion";
const P: &str = "urn:oasis:names:tc:SAML:2.0:protocol";
const POST: &str = "urn:oasis:names:tc:SAML:2.0:bindings:HTTP-POST";
const DS: &str = "http://www.w3.org/2000/09/xmldsig#";
const C14N: &str = "http://www.w3.org/2001/10/xml-exc-c14n#";

const RSA_SHA256: &str = "http://www.w3.org/2001/04/xmldsig-more#rsa-sha256";

pub fn sp_key(cert: &str, secret: &str) -> Result<Box<dyn rustls::sign::Signer>> {
    use rustls::pki_types::{pem::PemObject, CertificateDer, PrivateKeyDer};
    ensure!(
        cert.starts_with("-----BEGIN CERTIFICATE-----")
            && cert.ends_with("-----END CERTIFICATE-----")
            && cert.matches("-----BEGIN").count() == 1,
        "Expected one SP certificate"
    );
    let cert = CertificateDer::from_pem_slice(cert.as_bytes())?;
    let key = PrivateKeyDer::from_pem_slice(secret.as_bytes())
        .context("Supply an unencrypted RSA private key in PEM format")?;
    let pair = rustls::sign::CertifiedKey::from_der(vec![cert], key, &crate::tls::provider())
        .context("Check SP key and certificate")?;
    pair.keys_match()?;
    pair.key
        .choose_scheme(&[rustls::SignatureScheme::RSA_PKCS1_SHA256])
        .context("Expected an RSA signing key")
}

pub fn validate(cfg: &J) -> Result<()> {
    let get = |k: &str| cfg[k].as_str().unwrap_or("").trim();
    ensure!(
        !get("issuer").is_empty(),
        "Set the SAML identity provider entity ID"
    );
    let endpoint = url::Url::parse(get("url")).context("Set the SAML sign-in URL")?;
    ensure!(
        endpoint.username().is_empty() && endpoint.password().is_none(),
        "Remove credentials from the sign-in URL"
    );
    secure(endpoint.as_str(), &["https://"], "http://")?;
    ensure!(
        endpoint.fragment().is_none(),
        "Remove the fragment from the sign-in URL"
    );
    ensure!(
        !endpoint.query_pairs().any(|(k, _)| matches!(
            k.as_ref(),
            "SAMLRequest" | "RelayState" | "SigAlg" | "Signature" | "SAMLResponse"
        )),
        "Reserved SAML query parameter"
    );
    ensure!(
        cfg["requireEncryption"] != true || !get("spCertificate").is_empty(),
        "Encrypted assertions need the SP certificate and key"
    );
    let cert = get("certificate");
    ensure!(
        cert.starts_with("-----BEGIN CERTIFICATE-----")
            && cert.ends_with("-----END CERTIFICATE-----")
            && cert.matches("-----BEGIN").count() == 1,
        "Paste one PEM signing certificate"
    );
    ensure!(
        !get("groupsAttribute").is_empty()
            || cfg["managedGroups"].as_array().is_none_or(Vec::is_empty),
        "Set the groups attribute for managed groups"
    );
    Ok(())
}
pub fn test(i: &Idp) -> Result<String> {
    validate(&i.cfg)?;
    if !i.s("spCertificate").is_empty() {
        sp_key(
            &i.s("spCertificate"),
            i.secret.as_deref().context("Missing SP key")?,
        )?;
    }
    ensure!(
        Command::new("xmlsec1")
            .arg("--version")
            .output()?
            .status
            .success(),
        "Install xmlsec1"
    );
    Ok("SAML settings present and xmlsec1 available. Sign in to test the provider and certificate.".into())
}

fn addresses(app: &App, r: &Req) -> Result<(String, String)> {
    let base = r.base(app);
    secure(&base, &["https://"], "http://")?;
    Ok((
        format!("{base}/suite/auth/saml/metadata"),
        format!("{base}/suite/auth/saml/acs"),
    ))
}
pub fn metadata(app: &App, r: &Req, c: &mut Conn) -> Result<Resp> {
    use rustls::pki_types::{pem::PemObject, CertificateDer};
    let filter = r.q("provider");
    let mut keys = String::new();
    let mut count = 0;
    let mut signed = true;
    for i in all(c, app.cfg.get("secret.key"))?
        .into_iter()
        .filter(|i| i.kind == "saml" && filter.as_ref().map_or(i.enabled, |id| id == &i.id))
    {
        count += 1;
        let cert = i.s("spCertificate");
        if cert.is_empty() {
            signed = false;
            continue;
        }
        let der = STANDARD.encode(CertificateDer::from_pem_slice(cert.as_bytes())?);
        for usage in ["signing", "encryption"] {
            keys.push_str(&format!(r#"<KeyDescriptor use="{usage}"><KeyInfo xmlns="{DS}"><X509Data><X509Certificate>{der}</X509Certificate></X509Data></KeyInfo></KeyDescriptor>"#));
        }
    }
    ensure!(filter.is_none() || count == 1, "Unknown SAML provider");
    signed &= count > 0;
    let (sp, acs) = addresses(app, r)?;
    Ok(Resp::bytes(
        "application/samlmetadata+xml",
        format!(
            r#"<EntityDescriptor xmlns="urn:oasis:names:tc:SAML:2.0:metadata" entityID="{}">
<SPSSODescriptor AuthnRequestsSigned="{signed}" WantAssertionsSigned="true" protocolSupportEnumeration="{P}">
{keys}<AssertionConsumerService Binding="{POST}" Location="{}" index="0" isDefault="true"/>
</SPSSODescriptor></EntityDescriptor>"#,
            esc_attr(&sp),
            esc_attr(&acs)
        ).into(),
    ))
}

pub fn route(app: &App, r: &Req, c: &mut Conn, id: &str) -> Result<Resp> {
    let (sp, acs) = addresses(app, r)?;
    let providers = all(c, app.cfg.get("secret.key"))?;
    let find = |id: &str| {
        providers
            .iter()
            .find(|i| i.id == id && i.kind == "saml" && i.enabled)
            .context("SAML provider unavailable")
    };
    if id == "acs" {
        ensure!(
            r.method == http::Method::POST && r.body.len() <= 512 * 1024,
            "Expected a SAML POST up to 512 KiB"
        );
        let form: HashMap<_, _> = url::form_urlencoded::parse(&r.body).collect();
        let state = form.get("RelayState").context("No RelayState")?;
        let browser = cookie(r, "papillon_sso").context("Missing sign-in cookie")?;
        let row = c.query_opt(
            "delete from pp_auth_state where hash=$1 and verifier=$2 and expires>now() returning idp,nonce,back",
            &[&auth::sha(state), &auth::sha(&browser)],
        )?.context("Wrong browser or expired sign-in")?;
        let i = find(&row.get::<_, String>(0))?;
        let raw = STANDARD.decode(
            form.get("SAMLResponse")
                .context("Missing SAMLResponse")?
                .split_whitespace()
                .collect::<String>(),
        )?;
        let person = read(
            i,
            std::str::from_utf8(&raw)?,
            &row.get::<_, String>(1),
            &sp,
            &acs,
        )?;
        return signed_in(app, r, c, i, &person, "", row.get(2));
    }
    let i = find(id)?;
    validate(&i.cfg)?;
    let back = r
        .q("back")
        .filter(|b| b.starts_with("/suite/") && !b.contains('\\'))
        .unwrap_or_else(|| "/suite/".into());
    let (state, browser, request) = (auth::token(), auth::token(), format!("_{}", auth::token()));
    c.execute(
        "insert into pp_auth_state values ($1,$2,$3,$4,$5, now()+interval '10 minutes')",
        &[
            &auth::sha(&state),
            &i.id,
            &auth::sha(&browser),
            &request,
            &back,
        ],
    )?;
    let mut url = url::Url::parse(&i.s("url"))?;
    let xml = format!(
        r#"<p:AuthnRequest xmlns:p="{P}" ID="{request}" Version="2.0" IssueInstant="{}" Destination="{}" AssertionConsumerServiceURL="{}" ProtocolBinding="{POST}"><Issuer xmlns="{A}">{}</Issuer></p:AuthnRequest>"#,
        Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        esc_attr(&i.s("url")),
        esc_attr(&acs),
        esc_attr(&sp)
    );
    let mut deflate = DeflateEncoder::new(Vec::new(), Compression::fast());
    deflate.write_all(xml.as_bytes())?;
    let mut query = url::form_urlencoded::Serializer::new(String::new());
    query
        .append_pair("SAMLRequest", &STANDARD.encode(deflate.finish()?))
        .append_pair("RelayState", &state);
    let cert = i.s("spCertificate");
    if !cert.is_empty() {
        let signer = sp_key(&cert, i.secret.as_deref().context("Missing SP key")?)?;
        query.append_pair("SigAlg", RSA_SHA256);
        let encoded = query.finish();
        let signature = signer.sign(encoded.as_bytes())?;
        query = url::form_urlencoded::Serializer::new(encoded);
        query.append_pair("Signature", &STANDARD.encode(signature));
    }
    let prefix = url
        .query()
        .filter(|q| !q.is_empty())
        .map(|q| format!("{q}&"))
        .unwrap_or_default();
    url.set_query(Some(&format!("{prefix}{}", query.finish())));
    let policy = if sp.starts_with("https:") {
        "None; Secure"
    } else {
        "Lax"
    };
    let cookie = format!(
        "papillon_sso={browser}; Path=/suite/auth; HttpOnly; SameSite={policy}; Max-Age=600"
    );
    Ok(Resp::text("")
        .code(302)
        .with("location", url.to_string())
        .with("set-cookie", cookie))
}

fn one<'a>(parent: Node<'a, 'a>, ns: &str, name: &str) -> Result<Node<'a, 'a>> {
    let mut nodes = parent.children().filter(|n| n.has_tag_name((ns, name)));
    let n = nodes.next().with_context(|| format!("Missing {name}"))?;
    ensure!(nodes.next().is_none(), "Duplicate {name}");
    Ok(n)
}
fn text(n: Node) -> Result<String> {
    ensure!(n.children().all(|c| c.is_text()), "Expected plain text");
    Ok(n.text().unwrap_or("").trim().to_string())
}

// Only a single enveloped signature referencing the direct assertion by ID.
// No external references, XPath, XSLT, manifests or message-provided keys.
fn verify(xml: &str, root: Node, a: Node, cert: &str) -> Result<()> {
    let id = a.attribute("ID").context("Missing assertion ID")?;
    ensure!(
        !id.is_empty()
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b)),
        "Invalid assertion ID"
    );
    let sig = one(a, DS, "Signature")?;
    for n in root.descendants().filter(Node::is_element) {
        ensure!(
            !n.has_attribute(("http://www.w3.org/XML/1998/namespace", "id")),
            "Unexpected xml:id"
        );
        ensure!(
            n == a || !n.has_tag_name((A, "Assertion")),
            "Unexpected assertion"
        );
        ensure!(
            n == sig || !n.has_tag_name((DS, "Signature")),
            "Unexpected signature"
        );
        ensure!(
            n == a
                || !n
                    .attributes()
                    .any(|v| v.name().eq_ignore_ascii_case("id") && v.value() == id),
            "Ambiguous assertion ID"
        );
    }
    let info = one(sig, DS, "SignedInfo")?;
    let reference = one(info, DS, "Reference")?;
    let target = format!("#{id}");
    ensure!(
        reference.attribute("URI") == Some(target.as_str()),
        "Signature must cover the assertion"
    );
    let algorithm = |n: Node, alg: &str| {
        n.attribute("Algorithm") == Some(alg) && !n.children().any(|c| c.is_element())
    };
    // Okta names namespace prefixes to keep, such as xs for typed attribute values. That only adds
    // declarations to what is signed, so it is allowed on the exclusive canonicalization transform alone
    let inclusive = |n: Node| {
        let kids: Vec<_> = n.children().filter(|c| c.is_element()).collect();
        n.attribute("Algorithm") == Some(C14N)
            && kids.len() == 1
            && kids[0].has_tag_name((C14N, "InclusiveNamespaces"))
            && !kids[0].children().any(|c| c.is_element())
            && kids[0].attributes().all(|a| a.name() == "PrefixList" && a.namespace().is_none())
            && kids[0].attribute("PrefixList").is_some_and(|l| {
                !l.trim().is_empty()
                    && l.split_ascii_whitespace().all(|p| {
                        p == "#default"
                            || (p.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
                                && p.chars().all(|c| c.is_ascii_alphanumeric() || "_-.".contains(c)))
                    })
            })
    };
    let transforms: Vec<_> = one(reference, DS, "Transforms")?
        .children()
        .filter(Node::is_element)
        .collect();
    ensure!(
        transforms.len() == 2
            && transforms.iter().all(|n| n.has_tag_name((DS, "Transform")))
            && algorithm(
                transforms[0],
                "http://www.w3.org/2000/09/xmldsig#enveloped-signature"
            )
            && (algorithm(transforms[1], C14N) || inclusive(transforms[1]))
            && algorithm(one(info, DS, "CanonicalizationMethod")?, C14N)
            && algorithm(
                one(info, DS, "SignatureMethod")?,
                "http://www.w3.org/2001/04/xmldsig-more#rsa-sha256"
            )
            && algorithm(
                one(reference, DS, "DigestMethod")?,
                "http://www.w3.org/2001/04/xmlenc#sha256"
            ),
        "Unsupported signature profile"
    );
    let mut checked = xml[root.range()].to_string();
    // KeyInfo is outside SignedInfo and excluded by the enveloped transform.
    // Remove it before xmlsec sees the document, even if it names another key.
    if sig.children().any(|n| n.has_tag_name((DS, "KeyInfo"))) {
        let range = one(sig, DS, "KeyInfo")?.range();
        ensure!(
            range.start >= one(sig, DS, "SignatureValue")?.range().end,
            "Misplaced KeyInfo"
        );
        checked.replace_range(
            range.start - root.range().start..range.end - root.range().start,
            "",
        );
    }
    let at = one(sig, DS, "SignatureValue")?.range().end - root.range().start;
    checked.insert_str(
        at,
        &format!(r#"<KeyInfo xmlns="{DS}"><KeyName>configured</KeyName></KeyInfo>"#),
    );
    ensure!(
        sig.children().filter(Node::is_element).all(|n| n == info
            || n.has_tag_name((DS, "SignatureValue"))
            || n.has_tag_name((DS, "KeyInfo"))),
        "Unexpected signature content"
    );
    with_dir(|dir| {
        fs::write(dir.join("idp.pem"), cert)?;
        fs::write(dir.join("response.xml"), checked)?;
        let output = Command::new("xmlsec1")
            .current_dir(dir)
            .args([
                "--verify",
                "--enabled-reference-uris",
                "same-doc",
                "--pubkey-cert-pem:configured",
                "idp.pem",
                "--id-attr:ID",
                &format!("{A}:Assertion"),
                "response.xml",
            ])
            .output()
            .context("Install xmlsec1 for SAML")?;
        ensure!(output.status.success(), "SAML signature failed");
        Ok(())
    })
}

fn with_dir<T>(run: impl FnOnce(&std::path::Path) -> Result<T>) -> Result<T> {
    let dir = std::env::temp_dir().join(format!("papillon-saml-{}", auth::token()));
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(&dir)?;
    let result = run(&dir);
    fs::remove_dir_all(dir)?;
    result
}

// Pass only canonical base64 and fixed algorithm names to xmlsec. No
// message-provided keys, references, transforms or XML parser directives.
fn decrypt(i: &Idp, wrapper: Node) -> Result<String> {
    const X: &str = "http://www.w3.org/2001/04/xmlenc#";
    const X11: &str = "http://www.w3.org/2009/xmlenc11#";
    ensure!(
        !i.s("spCertificate").is_empty(),
        "SP encryption is disabled"
    );
    let private = i.secret.as_deref().context("Missing SP key")?;
    let data = one(wrapper, X, "EncryptedData")?;
    let key = one(one(data, DS, "KeyInfo")?, X, "EncryptedKey")?;
    ensure!(
        wrapper
            .descendants()
            .filter(|n| n.has_tag_name((X, "EncryptedData")) || n.has_tag_name((X, "EncryptedKey")))
            .count()
            == 2,
        "Ambiguous encrypted assertion"
    );
    let method = one(data, X, "EncryptionMethod")?;
    let aes = method.attribute("Algorithm").context("Missing cipher")?;
    ensure!(
        ["aes128-gcm", "aes192-gcm", "aes256-gcm"]
            .iter()
            .any(|a| aes == format!("{X11}{a}")),
        "Expected AES-GCM"
    );
    let transport = one(key, X, "EncryptionMethod")?;
    let rsa = transport
        .attribute("Algorithm")
        .context("Missing key transport")?;
    ensure!(
        rsa == format!("{X}rsa-oaep-mgf1p") || rsa == format!("{X11}rsa-oaep"),
        "Expected RSA-OAEP"
    );
    let mut params = String::new();
    for n in transport.children().filter(Node::is_element) {
        let alg = n.attribute("Algorithm").context("Missing OAEP algorithm")?;
        if n.has_tag_name((DS, "DigestMethod"))
            && (alg == format!("{X}sha256") || alg == format!("{DS}sha1"))
        {
            params.push_str(&format!(r#"<ds:DigestMethod Algorithm="{alg}"/>"#));
        } else if n.has_tag_name((X11, "MGF"))
            && (alg == format!("{X11}mgf1sha256") || alg == format!("{X11}mgf1sha1"))
        {
            params.push_str(&format!(r#"<MGF xmlns="{X11}" Algorithm="{alg}"/>"#));
        } else {
            bail!("Unsupported OAEP parameters")
        }
    }
    fn cipher(node: Node) -> Result<String> {
        let value = text(one(one(node, X, "CipherData")?, X, "CipherValue")?)?;
        Ok(STANDARD.encode(STANDARD.decode(value.split_whitespace().collect::<String>())?))
    }
    // Omitting Type requests raw bytes. Parse the result ourselves before
    // incorporating the one assertion into the original response.
    let input = format!(
        r#"<EncryptedData xmlns="{X}" xmlns:ds="{DS}">
<EncryptionMethod Algorithm="{aes}"/><ds:KeyInfo><EncryptedKey>
<EncryptionMethod Algorithm="{rsa}">{params}</EncryptionMethod>
<ds:KeyInfo><ds:KeyName>sp</ds:KeyName></ds:KeyInfo>
<CipherData><CipherValue>{}</CipherValue></CipherData></EncryptedKey></ds:KeyInfo>
<CipherData><CipherValue>{}</CipherValue></CipherData></EncryptedData>"#,
        cipher(key)?,
        cipher(data)?
    );
    let output = with_dir(|dir| {
        // Only the server's user may read the decrypted key, even briefly
        let mut opts = fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        std::io::Write::write_all(&mut opts.open(dir.join("key.pem"))?, private.as_bytes())?;
        fs::write(dir.join("cipher.xml"), input)?;
        let out = Command::new("xmlsec1")
            .current_dir(dir)
            .args(["--decrypt", "--privkey-pem:sp", "key.pem", "cipher.xml"])
            .stdin(std::process::Stdio::null())
            .output()?;
        ensure!(out.status.success(), "SAML decryption failed");
        Ok(String::from_utf8(out.stdout)?)
    })?;
    ensure!(!output.contains("<!"), "Unsupported decrypted XML");
    let doc = parse(&output)?;
    let root = doc.root_element();
    ensure!(
        root.has_tag_name((A, "Assertion")),
        "Expected decrypted assertion"
    );
    Ok(output[root.range()].to_string())
}

/// A real response has a few hundred elements. The sender isn't known yet when this runs.
fn parse(xml: &str) -> Result<roxmltree::Document<'_>> {
    papillon_package::xml::check_depth(xml, 128)?;
    Ok(roxmltree::Document::parse_with_options(xml, roxmltree::ParsingOptions { nodes_limit: 50_000, ..Default::default() })?)
}

fn plaintext(i: &Idp, xml: &str, root: Node) -> Result<String> {
    let wrapper = one(root, A, "EncryptedAssertion")?;
    ensure!(
        root.has_tag_name((P, "Response"))
            && root.descendants().all(|n| !n.has_tag_name((A, "Assertion"))
                && !n.has_tag_name((DS, "Signature"))
                && (n == wrapper || !n.has_tag_name((A, "EncryptedAssertion")))),
        "Ambiguous SAML response"
    );
    let mut result = xml.to_string();
    result.replace_range(wrapper.range(), &decrypt(i, wrapper)?);
    Ok(result)
}

fn read(i: &Idp, xml: &str, request: &str, sp: &str, acs: &str) -> Result<Person> {
    validate(&i.cfg)?;
    ensure!(
        !xml.contains("<!"),
        "Unsupported XML declaration or comment"
    );
    let doc = parse(xml)?;
    let root = doc.root_element();
    ensure!(
        root.has_tag_name((P, "Response"))
            && root.attribute("Version") == Some("2.0")
            && root.attribute("Destination") == Some(acs)
            && root.attribute("InResponseTo") == Some(request),
        "Wrong response destination or request"
    );
    ensure!(
        one(one(root, P, "Status")?, P, "StatusCode")?.attribute("Value")
            == Some("urn:oasis:names:tc:SAML:2.0:status:Success"),
        "Provider refused sign-in"
    );
    let decrypted;
    let inner;
    let (xml, root) = if root
        .descendants()
        .any(|n| n.has_tag_name((A, "EncryptedAssertion")))
    {
        decrypted = plaintext(i, xml, root)?;
        inner = parse(&decrypted)?;
        (decrypted.as_str(), inner.root_element())
    } else {
        // Attributes would have crossed the browser in the clear
        ensure!(i.cfg["requireEncryption"] != true, "The provider sent an unencrypted assertion, and this provider requires encryption");
        (xml, root)
    };
    ensure!(
        !root
            .descendants()
            .any(|n| n.has_tag_name((A, "EncryptedAssertion"))),
        "Nested encrypted assertion"
    );
    let a = one(root, A, "Assertion")?;
    verify(xml, root, a, &i.s("certificate"))?;
    ensure!(
        a.attribute("Version") == Some("2.0") && text(one(a, A, "Issuer")?)? == i.s("issuer"),
        "Wrong assertion issuer"
    );
    one(a, A, "AuthnStatement")?;
    let subject = one(a, A, "Subject")?;
    let confirmation = one(subject, A, "SubjectConfirmation")?;
    let data = one(confirmation, A, "SubjectConfirmationData")?;
    ensure!(
        confirmation.attribute("Method") == Some("urn:oasis:names:tc:SAML:2.0:cm:bearer")
            && data.attribute("Recipient") == Some(acs)
            && data.attribute("InResponseTo") == Some(request),
        "Wrong bearer confirmation"
    );
    let conditions = one(a, A, "Conditions")?;
    let now = Utc::now();
    // Allow for an identity provider whose clock is a little off
    let skew = chrono::Duration::minutes(2);
    for node in [conditions, data] {
        ensure!(
            DateTime::parse_from_rfc3339(
                node.attribute("NotOnOrAfter").context("Missing expiry")?
            )? > now - skew,
            "Expired assertion"
        );
        if let Some(t) = node.attribute("NotBefore") {
            ensure!(
                DateTime::parse_from_rfc3339(t)? <= now + skew,
                "Assertion not yet valid"
            );
        }
    }
    let restriction = one(conditions, A, "AudienceRestriction")?;
    ensure!(
        conditions
            .children()
            .filter(Node::is_element)
            .all(|n| n == restriction)
            && restriction
                .children()
                .any(|n| n.has_tag_name((A, "Audience")) && text(n).as_deref().ok() == Some(sp)),
        "Wrong audience or unsupported conditions"
    );
    let mut attrs = HashMap::new();
    for attr in a
        .children()
        .filter(|n| n.has_tag_name((A, "AttributeStatement")))
        .flat_map(|s| s.children())
        .filter(|n| n.has_tag_name((A, "Attribute")))
    {
        let name = attr.attribute("Name").context("Unnamed attribute")?;
        let values = attr
            .children()
            .filter(|n| n.has_tag_name((A, "AttributeValue")))
            .map(text)
            .collect::<Result<Vec<_>>>()?;
        ensure!(attrs.insert(name, values).is_none(), "Duplicate attribute");
    }
    let get = |key: &str, default: &str| -> Result<String> {
        let name = i.s(key);
        let Some(values) = attrs.get(if name.is_empty() { default } else { &name }) else {
            return Ok(String::new());
        };
        ensure!(values.len() == 1, "Expected one value for {key}");
        Ok(values[0].clone())
    };
    let username = if i.s("usernameAttribute").is_empty() {
        text(one(subject, A, "NameID")?)?
    } else {
        get("usernameAttribute", "")?
    };
    let groups = i.s("groupsAttribute");
    Ok(Person {
        username,
        first: get("firstNameAttribute", "givenName")?,
        last: get("lastNameAttribute", "sn")?,
        email: get("emailAttribute", "mail")?,
        groups: (!groups.is_empty()).then(|| attrs.remove(groups.as_str()).unwrap_or_default()),
        subject: None,
    })
}
