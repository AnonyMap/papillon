#!/usr/bin/env python3
"""Single sign-on against real identity providers: Keycloak for OpenID Connect, and OpenLDAP.

Usage: tests/sso.py [path to papillon binary]. tests/all.sh runs it. Needs Podman or Docker and Python's standard library.
"""
import html, json, os, re, shutil, socket, subprocess as sp, sys, tempfile, time, urllib.error, urllib.parse, urllib.request, http.cookiejar
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BIN = os.path.abspath(sys.argv[1] if len(sys.argv) > 1 else ROOT / "target/debug/papillon")
TMP = Path(tempfile.mkdtemp(prefix="papillon-sso-"))
E = os.environ.get("CONTAINER_ENGINE") or shutil.which("podman") or shutil.which("docker")
TAG, PW = f"pp-sso-{os.getpid()}", "keep it secret 1"
passed, failed = 0, []

def check(name, ok, detail=""):
    global passed
    if ok: passed += 1; print(f"  ok    {name}")
    else: failed.append(name); print(f"  FAIL  {name}   {str(detail)[:600]}")
def until(f, secs):
    end = time.time() + secs
    while time.time() < end:
        try:
            if r := f(): return r
        except OSError: pass
        time.sleep(.5)
def free():
    with socket.socket() as s: s.bind(("127.0.0.1", 0)); return s.getsockname()[1]
def run(*a, **k): return sp.run([E, *map(str, a)], capture_output=True, text=True, **k)

class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *a): return None
def call(url, method="GET", body=None, headers={}, opener=None):
    data = body if body is None or isinstance(body, bytes) else (urllib.parse.urlencode(body).encode() if headers.get("content-type", "").startswith("application/x-www") else json.dumps(body).encode())
    r = urllib.request.Request(url, data=data, method=method, headers=headers)
    try:
        with (opener or urllib.request.build_opener(NoRedirect)).open(r, timeout=30) as x: return x.status, x.read().decode(), x.headers
    except urllib.error.HTTPError as e: return e.code, e.read().decode(), e.headers

class Papillon:
    def __init__(s, url): s.url, s.h = url, {"content-type": "application/json"}
    def __call__(s, m, path, body=None):
        c, b, _ = call(s.url + path, m, body, s.h)
        try: return c, json.loads(b)
        except ValueError: return c, b
    def login(s, u, p):
        c, b, h = call(s.url + "/suite/api/login", "POST", {"username": u, "password": p}, {"content-type": "application/json"})
        if c == 200: s.h = {"content-type": "application/json", "cookie": h["set-cookie"].split(";")[0], "x-csrf": json.loads(b)["csrf"]}
        return c, b

def client_key():
    """An EC P-256 private key in PEM, and its public JWK with the RFC 7638 thumbprint as kid, made with openssl."""
    import base64, hashlib
    pem = sp.run("openssl ecparam -name prime256v1 -genkey -noout | openssl pkcs8 -topk8 -nocrypt", shell=True, capture_output=True, text=True, check=True).stdout
    der = sp.run(["openssl", "ec", "-pubout", "-outform", "DER"], input=pem.encode(), capture_output=True, check=True).stdout
    b64 = lambda b: base64.urlsafe_b64encode(b).rstrip(b"=").decode()
    point = der[-64:]
    jwk = {"crv": "P-256", "kty": "EC", "x": b64(point[:32]), "y": b64(point[32:])}
    kid = b64(hashlib.sha256(json.dumps(jwk, separators=(",", ":"), sort_keys=True).encode()).digest())
    return pem, {**jwk, "kid": kid, "use": "sig", "alg": "ES256"}

def keycloak_sign_in(app, idp, user, pw, query=""):
    """Does what a browser does: Papillon, then Keycloak's sign-in form, then back. Returns Papillon's last answer and its session cookie."""
    c, _, h = call(f"{app.url}/suite/auth/oidc/{idp}?back=/suite/design{query}")
    if c != 302: return c, None, None
    sso = h["set-cookie"].split(";")[0]
    jar = http.cookiejar.CookieJar(); kc = urllib.request.build_opener(urllib.request.HTTPCookieProcessor(jar), NoRedirect)
    c, page, _ = call(h["location"], opener=kc)
    form = re.search(r'<form[^>]+action="([^"]+)"', page)
    if not form: return c, None, page[:300]
    # Browsers send Secure cookies to 127.0.0.1 over plain HTTP; Python's cookie jar doesn't
    for k in jar: k.secure = False
    c, page, h2 = call(html.unescape(form[1]), "POST", {"username": user, "password": pw, "credentialId": ""}, {"content-type": "application/x-www-form-urlencoded"}, kc)
    if c != 302: return c, None, (re.findall(r'(?s)class="[^"]*(?:alert|error)[^"]*"[^>]*>(.*?)<', page) or [page[-600:]])
    back = h2["location"]
    c, b, h3 = call(back, headers={"cookie": sso})
    session = next((x.split(";")[0] for x in h3.get_all("set-cookie") or [] if x.startswith("papillon_session=") and "Max-Age=0" not in x), None)
    return c, session, (h3["location"], back, sso)

def main():
    section = lambda t: print(f"\n{t}")
    section("Starting PostgreSQL, Keycloak, OpenLDAP and Papillon")
    pp, kcp, ldp = free(), free(), free()
    run("run", "-d", "--rm", "--name", TAG + "-db", "-e", "POSTGRES_USER=papillon", "-e", "POSTGRES_PASSWORD=test", "-p", "127.0.0.1::5432", "docker.io/library/postgres:17", check=True)
    dbport = int(run("port", TAG + "-db", "5432").stdout.split(":")[-1])
    key_pem, key_jwk = client_key()
    realm = {"realm": "staff", "enabled": True, "groups": [{"name": "EQ Approvers"}, {"name": "Other"}],
        "clients": [{"clientId": "papillon", "secret": "client-secret-123", "publicClient": False, "standardFlowEnabled": True, "redirectUris": [f"http://127.0.0.1:{pp}/suite/auth/oidc/callback"], "attributes": {"post.logout.redirect.uris": f"http://127.0.0.1:{pp}/suite/"},
            "protocolMappers": [{"name": "groups", "protocol": "openid-connect", "protocolMapper": "oidc-group-membership-mapper", "config": {"claim.name": "groups", "full.path": "false", "id.token.claim": "true", "access.token.claim": "true", "userinfo.token.claim": "true"}}]},
            # A service, which gets tokens with the client credentials grant and calls Papillon's APIs with them
            {"clientId": "papillon-svc", "secret": "svc-secret-456", "publicClient": False, "standardFlowEnabled": False, "serviceAccountsEnabled": True,
             "protocolMappers": [{"name": "api audience", "protocol": "openid-connect", "protocolMapper": "oidc-audience-mapper", "config": {"included.custom.audience": "papillon-api", "access.token.claim": "true", "id.token.claim": "false"}}]},
            # No shared secret: Keycloak checks a signed assertion against this public key, as Okta and Entra ID can
            {"clientId": "papillon-key", "publicClient": False, "standardFlowEnabled": True, "clientAuthenticatorType": "client-jwt", "redirectUris": [f"http://127.0.0.1:{pp}/suite/auth/oidc/callback"],
             "attributes": {"use.jwks.url": "false", "use.jwks.string": "true", "jwks.string": json.dumps({"keys": [key_jwk]}), "token.endpoint.auth.signing.alg": "ES256"}}],
        "users": [{"username": u, "enabled": True, "firstName": f, "lastName": l, "email": f"{u}@example.com", "emailVerified": True, "groups": g, "credentials": [{"type": "password", "value": PW, "temporary": False}]}
            for u, f, l, g in [("kim", "Kim", "Sato", ["/EQ Approvers"]), ("admin", "Not", "Theadmin", []), ("newbie", "New", "Person", [])]]}
    (TMP / "realm.json").write_text(json.dumps(realm))
    run("run", "-d", "--rm", "--name", TAG + "-kc", "--security-opt", "label=disable", "-p", f"127.0.0.1:{kcp}:8080", "-v", f"{TMP}/realm.json:/opt/keycloak/data/import/realm.json:ro", "-e", "KC_BOOTSTRAP_ADMIN_USERNAME=admin", "-e", "KC_BOOTSTRAP_ADMIN_PASSWORD=admin", "quay.io/keycloak/keycloak:26.4", "start-dev", "--import-realm", check=True)
    run("run", "-d", "--rm", "--name", TAG + "-ldap", "-p", f"127.0.0.1:{ldp}:389", "-e", "LDAP_ORGANISATION=Example", "-e", "LDAP_DOMAIN=example.org", "-e", "LDAP_ADMIN_PASSWORD=ldap-admin-pw", "-e", "LDAP_TLS=false", "docker.io/osixia/openldap:1.5.0", check=True)
    home = TMP / "node"; env = {**{k: v for k, v in os.environ.items() if not k.startswith("PAPILLON_")}, "PAPILLON_HOME": str(home)}
    sets = {"server.port": pp, "db.host": "127.0.0.1", "db.port": dbport, "db.user": "papillon", "db.password": "test", "db.name": "papillon", "log.stdout": "false", "server.drain-seconds": 0, "login.max-failures": 3, "password.min-length": 12}
    cli = lambda *a, stdin=None: sp.run([BIN, *map(str, a)], env=env, input=stdin, capture_output=True, text=True, timeout=120)
    until(lambda: run("exec", TAG + "-db", "pg_isready", "-U", "papillon").returncode == 0, 60); time.sleep(2)
    run("exec", TAG + "-db", "psql", "-U", "papillon", "-c", "create database papillon")
    r = cli("configure", "--unattended", *[x for k, v in sets.items() for x in ("--set", f"{k}={v}")]); assert r.returncode == 0, r.stderr
    r = cli("start"); assert r.returncode == 0, r.stdout + r.stderr
    r = cli("user", "add", "admin", "--role", "admin", "--password-stdin", stdin="short pw 1\n"); check("password.min-length applies", r.returncode != 0 and "12" in r.stderr, r.stderr)
    cli("user", "add", "admin", "--role", "admin", "--password-stdin", stdin="long enough console pw\n")
    key = re.search(r"\S{30,}", cli("key", "add", "sso", "--user", "admin").stdout)[0]
    r = sp.run([BIN, "deploy", "import", ROOT / "examples/equipment-requests.zip", "--name", "EQ"], env={**env, "PAPILLON_API_KEY": key, "PAPILLON_URL": f"http://127.0.0.1:{pp}"}, capture_output=True, text=True); assert "COMPLETED" in r.stdout, r.stdout + r.stderr
    app = Papillon(f"http://127.0.0.1:{pp}"); app.login("admin", "long enough console pw")
    gl = app("GET", "/suite/api/admin/groups"); assert isinstance(gl[1], list), gl
    groups = {g["name"]: g["uuid"] for g in gl[1]}
    ldif = """dn: ou=people,dc=example,dc=org\nobjectClass: organizationalUnit\nou: people\n\ndn: uid=lee,ou=people,dc=example,dc=org\nobjectClass: inetOrgPerson\nuid: lee\ncn: Lee Park\ngivenName: Lee\nsn: Park\nmail: lee@example.org\ndepartmentNumber: EQ Users\nuserPassword: lee directory pw\n"""
    if not until(lambda: run("exec", "-i", TAG + "-ldap", "ldapadd", "-x", "-H", "ldap://localhost", "-D", "cn=admin,dc=example,dc=org", "-w", "ldap-admin-pw", input=ldif).returncode == 0, 60): sys.exit("OpenLDAP didn't start")
    if not until(lambda: call(f"http://127.0.0.1:{kcp}/realms/staff/.well-known/openid-configuration")[0] == 200, 180): sys.exit("Keycloak didn't start")

    section("Papillon's own passwords")
    for _ in range(3): Papillon(app.url).login("admin", "wrong password here")
    c, b = Papillon(app.url).login("admin", "long enough console pw"); check("login.max-failures locks an account", c == 429 and "15 minutes" in b, (c, b))
    check("an administrator unlocks the account", app("POST", "/suite/api/admin/users/admin/unlock", {})[0] == 200)
    idle = Papillon(app.url)
    check("the same password works again", idle.login("admin", "long enough console pw")[0] == 200)
    run("exec", TAG + "-db", "psql", "-U", "papillon", "-c", "update pp_session set seen = now() - interval '2 hours' where hash in (select hash from pp_session order by expires desc limit 1)")
    check("an idle session ends", idle("GET", "/suite/api/me")[0] == 401)

    section("OpenID Connect with Keycloak")
    check("require two-step for all local non-admin passwords", app("PUT", "/suite/api/admin/two-step", ["user", "designer"])[0] == 200)
    iss = f"http://127.0.0.1:{kcp}/realms/staff"
    c, r = app("POST", "/suite/api/admin/idps", {"kind": "oidc", "name": "Staff login", "secret": "client-secret-123", "config": {"issuer": iss, "clientId": "papillon", "groupsClaim": "groups", "createUsers": True, "managedGroups": [groups["EQ Approvers"], groups["EQ Users"]]}})
    check("an administrator adds a provider", c == 200, r); idp = r["id"]
    c, r = app("POST", f"/suite/api/admin/idps/{idp}/test", {}); check("the test finds it", c == 200 and "RS256" in r["message"], r)
    c, o = Papillon(app.url)("GET", "/suite/api/login/options"); check("the sign-in page offers it", o["providers"][0]["name"] == "Staff login" and o["passwords"], o)
    c, sess, info = keycloak_sign_in(app, idp, "kim", PW)
    check("someone new signs in, and goes back where they were", c == 302 and sess and info[0] == "/suite/design", (c, info))
    kim = Papillon(app.url); kim.h = {"content-type": "application/json", "cookie": sess}
    c, me = kim("GET", "/suite/api/me"); kim.h["x-csrf"] = me.get("csrf", ""); check("their account was made from the claims", c == 200 and me["user"]["name"] == "Kim Sato", me)
    members = {g["name"]: [m["id"] for m in g["members"]] for g in app("GET", "/suite/api/admin/groups")[1]}
    check("groups follow the groups claim", "kim" in members["EQ Approvers"] and "kim" not in members["EQ Users"], members)
    check("the code can't be used again", call(info[1], headers={"cookie": info[2]})[2]["location"].startswith("/suite/?signin-error="))
    c, _, h = call(f"{app.url}/suite/auth/oidc/{idp}"); u = urllib.parse.urlparse(h["location"]); st = urllib.parse.parse_qs(u.query)["state"][0]
    c, _, h = call(f"{app.url}/suite/auth/oidc/callback?state={st}&code=x"); check("a sign-in started in another browser is refused", "another+browser" in h["location"] or "another%20browser" in h["location"], h["location"])
    c, _, h = call(f"{app.url}/suite/auth/oidc/{idp}?back=https://evil.example/"); check("it can't be used to send people to another site", "redirect_uri" in h["location"] and call(f"{app.url}/suite/auth/oidc/{idp}?back=//evil.example")[0] == 302)
    c, b = Papillon(app.url).login("kim", PW); check("they can't use a password instead", c == 401 and "Staff login" in b, b)
    check("the account is linked to Keycloak's subject", next(x for x in app("GET", "/suite/api/admin/users")[1] if x["username"] == "kim")["ssoLinked"])
    run("exec", TAG + "-db", "psql", "-U", "papillon", "-c", "update pp_user set sso_subject = 'elsewhere' where username = 'kim'")  # as if the username moved to another person
    c, sess, info = keycloak_sign_in(app, idp, "kim", PW); check("a username that moved to another person at the provider can't take the account", sess is None and "different person" in urllib.parse.unquote_plus(str(info[0])), info)
    check("an administrator unlinks it", app("POST", "/suite/api/admin/users/kim/unlink-sso", {})[0] == 200)
    c, sess, info = keycloak_sign_in(app, idp, "kim", PW); check("and the next sign-in links it again", c == 302 and sess, info)
    c, r = kim("POST", "/suite/api/logout"); check("signing out also signs out at Keycloak", r.get("redirect", "").startswith(iss + "/protocol/openid-connect/logout"), r)
    cfg = {"issuer": iss, "clientId": "papillon", "groupsClaim": "groups", "createUsers": True, "managedGroups": [groups["EQ Approvers"], groups["EQ Users"]]}
    app("PUT", f"/suite/api/admin/idps/{idp}", {"kind": "oidc", "name": "Staff login", "config": {**cfg, "emailClaim": "no_such_claim"}})
    c, sess, info = keycloak_sign_in(app, idp, "newbie", PW); check("an account isn't made without the details it needs", sess is None and "email" in urllib.parse.unquote_plus(str(info[0])), info)
    app("PUT", f"/suite/api/admin/idps/{idp}", {"kind": "oidc", "name": "Staff login", "config": cfg})
    c, sess, info = keycloak_sign_in(app, idp, "admin", PW); check("a provider can't sign in to an account that has a password, such as admin", sess is None and "password" in urllib.parse.unquote_plus(str(info[0])), info)
    app("POST", "/suite/api/admin/users", {"username": "newbie", "firstName": "Someone", "lastName": "Else", "email": "someone.else@example.org", "role": "user"})
    run("exec", TAG + "-db", "psql", "-U", "papillon", "-c", "update pp_user set password = null where username = 'newbie'")  # as SCIM provisioning leaves it
    c, sess, info = keycloak_sign_in(app, idp, "newbie", PW); check("a provider can't claim an account given to someone with another email", sess is None and "different email" in urllib.parse.unquote_plus(str(info[0])), info)
    role = lambda u: next(x["role"] for x in app("GET", "/suite/api/admin/users")[1] if x["username"] == u)
    app("PUT", f"/suite/api/admin/idps/{idp}", {"kind": "oidc", "name": "Staff login", "config": {**cfg, "designerGroups": ["EQ Approvers"]}})
    keycloak_sign_in(app, idp, "kim", PW); check("a role follows the provider's groups", role("kim") == "designer", role("kim"))
    app("PUT", f"/suite/api/admin/idps/{idp}", {"kind": "oidc", "name": "Staff login", "config": {**cfg, "adminGroups": ["Other"]}})
    keycloak_sign_in(app, idp, "kim", PW); check("and goes when they leave the group", role("kim") == "user", role("kim"))
    c, r = app("PUT", f"/suite/api/admin/idps/{idp}", {"kind": "oidc", "name": "Staff login", "config": {**cfg, "groupsClaim": "", "adminGroups": ["Other"]}}); check("roles from groups need the groups claim", c == 400, r)
    app("PUT", f"/suite/api/admin/idps/{idp}", {"kind": "oidc", "name": "Staff login", "config": cfg})
    app("PUT", f"/suite/api/admin/idps/{idp}", {"kind": "oidc", "name": "Staff login", "config": {**cfg, "requiredAuth": "hwk, sc", "acrValues": "1"}})
    c, _, h = call(f"{app.url}/suite/auth/oidc/{idp}"); check("it asks for the authentication context", "acr_values=1" in h["location"], h["location"])
    c, sess, info = keycloak_sign_in(app, idp, "kim", PW); check("a sign-in without a required method, such as a smart card, is refused", sess is None and "didn't confirm" in urllib.parse.unquote_plus(str(info[0])), info)
    app("PUT", f"/suite/api/admin/idps/{idp}", {"kind": "oidc", "name": "Staff login", "config": {**cfg, "requiredAuth": "hwk, 1"}})
    c, sess, info = keycloak_sign_in(app, idp, "kim", PW); check("one the provider confirms in acr is accepted", c == 302 and sess, info)
    app("PUT", f"/suite/api/admin/idps/{idp}", {"kind": "oidc", "name": "Staff login", "config": cfg})
    app("PUT", f"/suite/api/admin/idps/{idp}", {"kind": "oidc", "name": "Staff login", "config": {"issuer": iss, "clientId": "papillon", "groupsClaim": "groups", "createUsers": True, "authGroup": groups["EQ Users"], "managedGroups": [groups["EQ Approvers"]]}})
    c, sess, info = keycloak_sign_in(app, idp, "admin", PW); check("with one, it can't sign in as someone outside it", sess is None and "allowed" in urllib.parse.unquote_plus(str(info[0])), info)
    c, b = app("GET", "/suite/api/admin/idps"); check("the client secret never comes back", "client-secret-123" not in json.dumps(b) and b["providers"][0]["hasSecret"])

    section("OpenID Connect with a private key instead of a secret")
    kcfg = {"issuer": iss, "clientId": "papillon-key", "clientAuth": "private_key_jwt", "createUsers": True}
    c, r = app("POST", "/suite/api/admin/idps", {"kind": "oidc", "name": "Key login", "secret": "not a key", "config": kcfg}); check("a private key that can't be read is refused", c == 400 and "PEM" in str(r), r)
    c, r = app("POST", "/suite/api/admin/idps", {"kind": "oidc", "name": "Key login", "secret": key_pem, "config": kcfg}); check("an administrator adds one with a private key", c == 200, r); kidp = r["id"]
    c, j = Papillon(app.url)("GET", f"/suite/auth/oidc/{kidp}/jwks"); check("Papillon publishes its public key, with the standard thumbprint as key ID", c == 200 and j["keys"][0]["kid"] == key_jwk["kid"] and "d" not in j["keys"][0], j)
    check("a provider with a secret publishes no key", Papillon(app.url)("GET", f"/suite/auth/oidc/{idp}/jwks")[0] == 404)
    c, sess, info = keycloak_sign_in(app, kidp, "kim", PW); check("someone signs in, and Keycloak accepted the signed assertion", c == 302 and sess and info[0] == "/suite/design", (c, info))
    other_pem, _ = client_key()
    app("PUT", f"/suite/api/admin/idps/{kidp}", {"kind": "oidc", "name": "Key login", "secret": other_pem, "config": kcfg})
    c, sess, info = keycloak_sign_in(app, kidp, "kim", PW); check("with a key Keycloak doesn't know, nobody signs in", sess is None and "refused" in urllib.parse.unquote_plus(str(info[0])), info)
    c, r = app("PUT", f"/suite/api/admin/idps/{kidp}", {"kind": "oidc", "name": "Key login", "config": {**kcfg, "clientAuth": "client_secret"}}); check("switching back to a secret needs the secret, so the key is never sent as one", c == 400, r)
    pub = sp.run(["openssl", "pkey", "-pubout"], input=key_pem, capture_output=True, text=True).stdout
    c, r = app("PUT", f"/suite/api/admin/idps/{kidp}", {"kind": "oidc", "name": "Key login", "secret": pub, "config": kcfg}); check("a public key pasted by mistake is refused", c == 400, r)
    p384 = sp.run("openssl ecparam -name secp384r1 -genkey -noout | openssl pkcs8 -topk8 -nocrypt", shell=True, capture_output=True, text=True).stdout
    c, r = app("PUT", f"/suite/api/admin/idps/{kidp}", {"kind": "oidc", "name": "Key login", "secret": p384, "config": kcfg}); check("so is a key on another curve", c == 400, r)
    c, r = app("PUT", f"/suite/api/admin/idps/{idp}", {"kind": "oidc", "name": "Staff login", "config": {**cfg, "clientAuth": "private_key_jwt"}}); check("but a stored secret isn't taken as a key", c == 400, r)
    app("DELETE", f"/suite/api/admin/idps/{kidp}")

    section("Services calling the APIs with the provider's access tokens")
    token = lambda: json.loads(call(f"{iss}/protocol/openid-connect/token", "POST", {"grant_type": "client_credentials", "client_id": "papillon-svc", "client_secret": "svc-secret-456"}, {"content-type": "application/x-www-form-urlencoded"})[1])["access_token"]
    svc = lambda t: call(f"{app.url}/suite/api/me", headers={"authorization": "Bearer " + t})
    at = token()
    check("without an API audience set, its token is refused", svc(at)[0] == 401)
    c, r = app("PUT", f"/suite/api/admin/idps/{idp}", {"kind": "oidc", "name": "Staff login", "config": {**cfg, "apiAudience": "papillon", "apiGroup": groups["EQ Users"]}}); check("the API audience can't be the client ID, so sign-in tokens can't call the APIs", c == 400, r)
    app("PUT", f"/suite/api/admin/idps/{idp}", {"kind": "oidc", "name": "Staff login", "config": {**cfg, "apiAudience": "papillon-api", "apiUserClaim": "azp", "apiGroup": groups["EQ Users"]}})
    app("POST", "/suite/api/admin/users", {"username": "papillon-svc", "firstName": "Papillon", "lastName": "Service", "email": "svc@example.com", "role": "user"})
    c, b, _ = svc(at); check("a service account outside the API group can't use one", c == 401 and "API group" in b, (c, b))
    app("POST", f"/suite/api/admin/groups/{groups['EQ Users']}/members", {"id": "papillon-svc"})
    c, b, _ = svc(at); check("in it, the service is signed in as its account", c == 200 and json.loads(b)["user"]["username"] == "papillon-svc", (c, b))
    run("exec", TAG + "-db", "psql", "-U", "papillon", "-c", "update pp_user set sso_subject = 'elsewhere' where username = 'papillon-svc'")
    c, b, _ = svc(at); check("a token for someone other than the linked subject can't use the account", c == 401 and "different person" in b, (c, b))
    check("unlinking lets the service in again", app("POST", "/suite/api/admin/users/papillon-svc/unlink-sso", {})[0] == 200 and svc(at)[0] == 200)
    head, body, sig = at.split(".")
    check("a token with a broken signature is refused", svc(f"{head}.{body}.{sig[:-4]}AAAA")[0] == 401)
    app("PUT", f"/suite/api/admin/idps/{idp}", {"kind": "oidc", "name": "Staff login", "config": cfg})
    check("and with the audience removed, tokens stop working", svc(at)[0] == 401)

    section("A notice to accept before signing in")
    sets_notice = lambda v: app("PUT" if v else "DELETE", "/suite/api/admin/settings/login.notice", {"value": v} if v else None)[0]
    check("an administrator sets a notice", sets_notice("Authorized use only.") == 200)
    c, _, h = call(f"{app.url}/suite/auth/oidc/{idp}?back=/suite/design"); check("starting single sign-on without accepting it goes back to the sign-in page", c == 302 and h["location"] == "/suite/design", (c, h["location"]))
    c, _, h = call(f"{app.url}/suite/auth/oidc/{idp}?back=//evil.example"); check("and only to a page in Papillon", h["location"] == "/suite/", h["location"])
    c, _, h = call(f"{app.url}/suite/auth/oidc/{idp}?back=/suite/design&accepted=1"); check("once accepted it goes to the provider", c == 302 and h["location"].startswith(iss), h["location"])
    check("the notice is removed", sets_notice("") == 200)

    section("Single sign-on set in configuration")
    (TMP / "client-secret").write_text("client-secret-123\n")
    sso_env = {"PAPILLON_SSO_OIDC_ISSUER": iss, "PAPILLON_SSO_OIDC_CLIENT_ID": "papillon", "PAPILLON_SSO_OIDC_CLIENT_SECRET_FILE": str(TMP / "client-secret"), "PAPILLON_SSO_OIDC_NAME": "Company login",
        "PAPILLON_SSO_OIDC_GROUPS_CLAIM": "groups", "PAPILLON_SSO_OIDC_ADMIN_GROUPS": "Nobody Here", "PAPILLON_SSO_OIDC_DESIGNER_GROUPS": "EQ Approvers", "PAPILLON_SSO_OIDC_MANAGED_GROUPS": "EQ Approvers"}
    restart = lambda extra: (sp.run([BIN, "stop"], env=env, capture_output=True), sp.run([BIN, "start"], env={**env, **extra}, capture_output=True, text=True))[1]
    r = restart({**sso_env, "PAPILLON_SSO_OIDC_AUTH_GROUP": "No Such Group"}); check("a group named in the settings must exist, or Papillon won't start", r.returncode != 0 and "No Such Group" in (r.stdout + r.stderr + (home / "logs/server.log").read_text()), r.stdout + r.stderr)
    r = restart(sso_env); check("Papillon starts with single sign-on from environment variables", r.returncode == 0, r.stdout + r.stderr)
    until(lambda: call(f"{app.url}/health/ready")[0] == 200, 60)
    c, o = Papillon(app.url)("GET", "/suite/api/login/options"); check("the sign-in page offers it first", o["providers"][0]["name"] == "Company login", o)
    c, b = app("GET", "/suite/api/admin/idps"); x = next(p for p in b["providers"] if p["name"] == "Company login")
    check("the admin console shows it as set in configuration, with no secret", x["config"].get("configured") is True and "client-secret-123" not in json.dumps(b) and x["hasSecret"], x)
    eq_ = lambda a_, b_: a_ == b_
    check("and won't change it", app("PUT", f"/suite/api/admin/idps/{x['id']}", {"kind": "oidc", "name": "Mine now", "config": {"issuer": iss, "clientId": "x"}})[0] == 400 and app("DELETE", f"/suite/api/admin/idps/{x['id']}")[0] == 400)
    c, sess, info = keycloak_sign_in(app, x["id"], "kim", PW); check("people sign in with it, with the role their groups give", sess is not None and role("kim") == "designer", (info, role("kim")))
    r = restart({}); until(lambda: call(f"{app.url}/health/ready")[0] == 200, 60)
    c, b = app("GET", "/suite/api/admin/idps"); check("removing the settings removes the provider", r.returncode == 0 and not any(p["name"] == "Company login" for p in b["providers"]), b)

    section("LDAP with OpenLDAP")
    c, r = app("POST", "/suite/api/admin/idps", {"kind": "ldap", "name": "Directory", "secret": "ldap-admin-pw", "config": {"url": f"ldap://127.0.0.1:{ldp}", "bindDn": "cn=admin,dc=example,dc=org", "baseDn": "ou=people,dc=example,dc=org", "groupsAttribute": "departmentNumber", "createUsers": True, "managedGroups": [groups["EQ Users"], groups["EQ Approvers"]]}})
    lid = r["id"]
    c, r = app("POST", f"/suite/api/admin/idps/{lid}/test", {"username": "lee", "password": "lee directory pw"}); check("the test finds someone and checks their password", "Lee Park" in r["message"] and "lee@example.org" in r["message"] and "right" in r["message"], r)
    c, b = Papillon(app.url).login("lee", "wrong"); check("a wrong directory password fails", c == 401, b)
    c, b = Papillon(app.url).login("lee", ""); check("an empty password never passes", c == 401, b)
    lee = Papillon(app.url); c, b = lee.login("lee", "lee directory pw"); check("someone new signs in with the directory", c == 200 and json.loads(b)["user"]["name"] == "Lee Park", b)
    members = {g["name"]: [m["id"] for m in g["members"]] for g in app("GET", "/suite/api/admin/groups")[1]}
    check("their groups come from the directory", "lee" in members["EQ Users"] and "lee" not in members["EQ Approvers"], members)
    c, b = Papillon(app.url).login("*", "lee directory pw"); check("a username can't be a search pattern", c == 401, b)
    c, r = lee("POST", "/suite/api/password", {"old": "lee directory pw", "new": "a brand new password"}); check("directory people change passwords in the directory", c == 400 and "organisation" in r["error"], r)
    logs = (home / "logs/server.log").read_text() + (home / "logs/audit.csv").read_text()
    check("no secrets in the logs", not any(s in logs for s in ("client-secret-123", "ldap-admin-pw", "lee directory pw", PW)))
    cli("stop")

try:
    if not E: sys.exit("Podman or Docker is needed")
    main()
except AssertionError as e: import traceback; traceback.print_exc(); failed.append(f"the scenario ran to the end: {e}")
finally:
    if os.environ.get("KEEP"): print(f"Left running: {TMP} and containers {TAG}-*")
    else:
        sp.run([BIN, "stop"], env={**os.environ, "PAPILLON_HOME": str(TMP / "node")}, capture_output=True)
        for x in ("db", "kc", "ldap"): run("rm", "-f", f"{TAG}-{x}")
        if not failed: shutil.rmtree(TMP, ignore_errors=True)
print(f"\n{passed} passed, {len(failed)} failed" + "".join(f"\n  {f}" for f in failed)); sys.exit(bool(failed))
