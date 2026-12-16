"""Small local Redirect/POST IdP. Sign the assertion with a disposable RSA key."""
import base64, http.client, subprocess, urllib.parse as url, xml.etree.ElementTree as ET, zlib
from datetime import datetime, timedelta, timezone

def exercise(admin, client, tmp, eq, sql_one):
    def run(*args):
        return subprocess.run(args, check=True, capture_output=True, cwd=tmp).stdout
    for name in ("staff", "other", "sp"):
        run("openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "1", "-subj", "/CN="+name,
            "-keyout", name+".key", "-out", name+".pem")
    path = "/suite/auth/saml/"
    meta = ET.fromstring(client.raw("GET", path+"metadata")[1])
    sp = meta.attrib["entityID"]
    acs = meta.find(".//{*}AssertionConsumerService").attrib["Location"]
    eq("SP metadata", (sp, acs), (client.node.url+path+"metadata", client.node.url+path+"acs"))
    cfg = dict(url="http://127.0.0.1/idp", issuer="staff", certificate=(tmp/"staff.pem").read_text(),
               createUsers=True, usernameAttribute="uid", emailAttribute="address", groupsAttribute="teams", designerGroups=["Design"])
    api = "/suite/api/admin/idps"
    status, result = admin("POST", api, dict(kind="saml", name="Staff", config=cfg))
    assert status == 200, result
    provider = result["id"]
    eq("SAML offered", client("GET", "/suite/api/login/options")[1]["providers"][0]["kind"], "saml")
    conn = http.client.HTTPConnection("127.0.0.1", client.node.port, timeout=10)
    def redirect(method, endpoint, body=None, cookie=""):
        conn.request(method, path+endpoint, body, {"Cookie":cookie, "Content-Type":"application/x-www-form-urlencoded"})
        r = conn.getresponse()
        r.read()
        assert r.status == 302, r.status
        return r.headers["location"], r.headers["set-cookie"].split(";")[0]

    def sign_in(case, encrypted=False):
        location, cookie = redirect("GET", provider+"?back=/suite/tasks")
        params = url.parse_qs(url.urlsplit(location).query)
        if "spCertificate" in cfg:
            query = url.urlsplit(location).query
            assert query.startswith("tenant=staff&SAMLRequest=")
            payload, signature = query.removeprefix("tenant=staff&").split("&Signature=")
            assert [k.split("=")[0] for k in payload.split("&")] == ["SAMLRequest","RelayState","SigAlg"]
            assert params["SigAlg"] == ["http://www.w3.org/2001/04/xmldsig-more#rsa-sha256"]
            (tmp/"request.sig").write_bytes(base64.b64decode(url.unquote(signature)))
            (tmp/"request.txt").write_text(payload)
            run("openssl","dgst","-sha256","-verify","sp.pub","-signature","request.sig","request.txt")
        else:
            assert "Signature" not in params and "SigAlg" not in params
        request = ET.fromstring(zlib.decompress(base64.b64decode(params["SAMLRequest"][0]), -15))
        assert request.attrib["AssertionConsumerServiceURL"] == acs and request[0].text == sp
        nonce = request.attrib["ID"]
        expires = (datetime.now(timezone.utc)+timedelta(minutes=-5 if case=="expired" else 5)).isoformat()
        audience = sp+"other" if case=="wrong audience" else sp
        ref = "_wrong" if case=="wrong request" else nonce
        okta = case in ("okta", "prefixes on the wrong transform")
        c14n = '<Transform Algorithm="http://www.w3.org/2001/10/xml-exc-c14n#"><ec:InclusiveNamespaces xmlns:ec="http://www.w3.org/2001/10/xml-exc-c14n#" PrefixList="xs"/></Transform>' if case == "okta" else '<Transform Algorithm="http://www.w3.org/2001/10/xml-exc-c14n#"/>'
        enveloped = '<Transform Algorithm="http://www.w3.org/2000/09/xmldsig#enveloped-signature"><ec:InclusiveNamespaces xmlns:ec="http://www.w3.org/2001/10/xml-exc-c14n#" PrefixList="xs"/></Transform>' if case == "prefixes on the wrong transform" else '<Transform Algorithm="http://www.w3.org/2000/09/xmldsig#enveloped-signature"/>'
        typed = ' xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance"' if okta else ''
        uid_type = ' xsi:type="xs:string"' if okta else ''
        assertion = f"""<Assertion xmlns="urn:oasis:names:tc:SAML:2.0:assertion" ID="_a" Version="2.0"{typed}>
<Issuer>staff</Issuer>
<Signature xmlns="http://www.w3.org/2000/09/xmldsig#"><SignedInfo>
<CanonicalizationMethod Algorithm="http://www.w3.org/2001/10/xml-exc-c14n#"/>
<SignatureMethod Algorithm="http://www.w3.org/2001/04/xmldsig-more#rsa-sha256"/>
<Reference URI="#_a"><Transforms>
{enveloped}
{c14n}
</Transforms><DigestMethod Algorithm="http://www.w3.org/2001/04/xmlenc#sha256"/><DigestValue/></Reference>
</SignedInfo><SignatureValue/><KeyInfo><KeyName>test</KeyName><X509Data><X509Certificate/></X509Data></KeyInfo></Signature>
<Subject><NameID>ignored</NameID><SubjectConfirmation Method="urn:oasis:names:tc:SAML:2.0:cm:bearer">
<SubjectConfirmationData Recipient="{acs}" InResponseTo="{ref}" NotOnOrAfter="{expires}"/></SubjectConfirmation></Subject>
<Conditions NotOnOrAfter="{expires}"><AudienceRestriction><Audience>{audience}</Audience></AudienceRestriction></Conditions>
<AuthnStatement/><AttributeStatement>
<Attribute Name="uid"><AttributeValue{uid_type}>samtest</AttributeValue></Attribute>
<Attribute Name="givenName"><AttributeValue>Sam</AttributeValue></Attribute>
<Attribute Name="sn"><AttributeValue>Test</AttributeValue></Attribute>
<Attribute Name="address"><AttributeValue>sam@example.org</AttributeValue></Attribute>
<Attribute Name="teams"><AttributeValue>Staff</AttributeValue><AttributeValue>Design</AttributeValue></Attribute>
</AttributeStatement></Assertion>"""
        xml = f"""<Response xmlns="urn:oasis:names:tc:SAML:2.0:protocol" Version="2.0" Destination="{acs}" InResponseTo="{nonce}">
<Status><StatusCode Value="urn:oasis:names:tc:SAML:2.0:status:Success"/></Status>{assertion}</Response>"""
        (tmp/"response.xml").write_text(xml)
        key = "other" if case=="wrong key" else "staff"
        signed = run("xmlsec1", "--sign", "--privkey-pem:test", key+".key,"+key+".pem", "--id-attr:ID", "urn:oasis:names:tc:SAML:2.0:assertion:Assertion", "response.xml")
        if case=="unsigned": signed = xml.replace(xml[xml.index("<Signature "):xml.index("</Signature>")+12], "").encode()
        if case=="changed": signed = signed.replace(b"samtest", b"other")
        if case=="duplicate": signed = signed.replace(b"</Response>", assertion.encode()+b"</Response>")
        if encrypted:
            start = signed.index(b"<Assertion ")
            end = signed.index(b"</Assertion>") + len(b"</Assertion>")
            (tmp/"plain.xml").write_bytes(signed[start:end])
            (tmp/"template.xml").write_text("""<EncryptedData xmlns="http://www.w3.org/2001/04/xmlenc#" xmlns:ds="http://www.w3.org/2000/09/xmldsig#" Type="http://www.w3.org/2001/04/xmlenc#Element">
<EncryptionMethod Algorithm="http://www.w3.org/2009/xmlenc11#aes256-gcm"/>
<ds:KeyInfo><EncryptedKey><EncryptionMethod Algorithm="http://www.w3.org/2001/04/xmlenc#rsa-oaep-mgf1p"/>
<ds:KeyInfo><ds:KeyName>sp</ds:KeyName></ds:KeyInfo><CipherData><CipherValue/></CipherData></EncryptedKey></ds:KeyInfo>
<CipherData><CipherValue/></CipherData></EncryptedData>""")
            cert = "other.pem" if case == "wrong recipient key" else "sp.pem"
            data = run("xmlsec1","--encrypt","--pubkey-cert-pem:sp",cert,"--session-key","aes-256","--xml-data","plain.xml","template.xml")
            wrapper = b'<EncryptedAssertion xmlns="urn:oasis:names:tc:SAML:2.0:assertion">' + data[data.index(b"<EncryptedData"):] + b'</EncryptedAssertion>'
            signed = signed[:start] + wrapper + signed[start if case=="mixed" else end:]
        form = url.urlencode(dict(RelayState=params["RelayState"][0], SAMLResponse=base64.b64encode(signed)))
        post = lambda: redirect("POST", "acs", form, cookie)
        ok = case in ("", "okta")
        if not case:
            wrong_browser, _ = redirect("POST", "acs", form, "papillon_sso=different")
            eq("reject another browser without consuming the request", wrong_browser.startswith("/suite/?signin-error="), True)
        dest, session = post()
        if not ok:
            eq("reject "+("encrypted " if encrypted else "")+case, dest.startswith("/suite/?signin-error="), True)
        else:
            eq("return to tasks"+(" with Okta's prefix list" if case else ""), dest, "/suite/tasks")
            client.h["cookie"] = session
            user = client("GET", "/suite/api/me")[1]["user"]
            eq("attribute mapping", (user["username"], user["name"], user["role"]), ("samtest", "Sam Test", "designer"))
            eq("mapped email", sql_one("select email from pp_user where username='samtest'"), "sam@example.org")
            eq("reject replay", post()[0].startswith("/suite/?signin-error="), True)
    for case in ("unsigned", "wrong key", "changed", "duplicate", "expired", "wrong request", "wrong audience", "prefixes on the wrong transform", "", "okta"):
        sign_in(case)
    cfg.update(spCertificate=(tmp/"sp.pem").read_text(), url="http://127.0.0.1/idp?tenant=staff")
    update = dict(kind="saml",name="Staff",config=cfg)
    assert admin("PUT",api+"/"+provider,dict(update,secret=(tmp/"other.key").read_text()))[0] != 200
    assert admin("PUT",api+"/"+provider,dict(update,secret=(tmp/"sp.key").read_text()))[0] == 200
    assert admin("PUT",api+"/"+provider,update)[0] == 200
    assert "PRIVATE KEY" not in str(admin("GET",api)[1])
    for suffix in ("", "?provider="+provider):
        meta = ET.fromstring(client.raw("GET",path+"metadata"+suffix)[1])
        eq("metadata advertises signing",meta[0].attrib["AuthnRequestsSigned"],"true")
        keys = meta.findall(".//{*}KeyDescriptor")
        assert [k.attrib["use"] for k in keys] == ["signing","encryption"]
        for k in keys:
            assert base64.b64decode(k.find(".//{*}X509Certificate").text) == run("openssl","x509","-in","sp.pem","-outform","DER")
    (tmp/"sp.pub").write_bytes(run("openssl","x509","-in","sp.pem","-pubkey","-noout"))
    sign_in("")
    for case in ("unsigned","wrong key","changed","expired","wrong request","wrong audience","mixed","wrong recipient key",""):
        sign_in(case, True)
    cfg.update(requireEncryption=True)
    assert admin("PUT",api+"/"+provider,dict(kind="saml",name="Staff",config=cfg))[0] == 200
    sign_in("plaintext when encryption is required")
    sign_in("", True)
    cfg.update(spCertificate="")
    assert admin("PUT",api+"/"+provider,dict(kind="saml",name="Staff",config=cfg))[0] != 200
    cfg.update(requireEncryption=False)
    assert admin("PUT",api+"/"+provider,dict(kind="saml",name="Staff",config=cfg))[0] == 200
    eq("clearing the SP certificate drops its key", sql_one("select secret is null from pp_idp where id='"+provider.replace("'","''")+"'"), "t")
    conn.close()
    admin("DELETE", api+"/"+provider)
