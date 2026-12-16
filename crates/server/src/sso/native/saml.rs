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
pub fn metadata(app: &App, r: &Req) -> Result<Resp> {
    let (sp, acs) = addresses(app, r)?;
    Ok(Resp::bytes(
        "application/samlmetadata+xml",
        format!(
            r#"<EntityDescriptor xmlns="urn:oasis:names:tc:SAML:2.0:metadata" entityID="{}">
<SPSSODescriptor AuthnRequestsSigned="false" WantAssertionsSigned="true" protocolSupportEnumeration="{P}">
<AssertionConsumerService Binding="{POST}" Location="{}" index="0" isDefault="true"/>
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
    url.query_pairs_mut()
        .append_pair("SAMLRequest", &STANDARD.encode(deflate.finish()?))
        .append_pair("RelayState", &state);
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
            && algorithm(transforms[1], C14N)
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
    let dir = std::env::temp_dir().join(format!("papillon-saml-{}", auth::token()));
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(&dir)?;
    let result = (|| -> Result<()> {
        fs::write(dir.join("idp.pem"), cert)?;
        fs::write(dir.join("response.xml"), checked)?;
        let output = Command::new("xmlsec1")
            .current_dir(&dir)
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
    })();
    fs::remove_dir_all(dir)?;
    result
}

fn read(i: &Idp, xml: &str, request: &str, sp: &str, acs: &str) -> Result<Person> {
    validate(&i.cfg)?;
    ensure!(
        !xml.contains("<!"),
        "Unsupported XML declaration or comment"
    );
    let doc = roxmltree::Document::parse(xml)?;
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
    })
}
