//! Signing in through an identity provider: OpenID Connect (Entra ID, Okta, Google, Keycloak and
//! others), SAML and LDAP directories (Active Directory, OpenLDAP). Set up in the admin console.
//!
//! As in Appian, each provider can have an authentication group. Its members sign in only through
//! that provider. A provider can create accounts on first sign-in, and keep the groups it manages
//! in step with what it says about each person. Administrators can always use a password at
//! `/suite/?signin=native`, so keep one administrator who isn't in any authentication group.
use crate::auth::{self, User};
use crate::db::Conn;
use crate::App;
use anyhow::{bail, Context, Result};
use serde_json::{json, Value as J};

pub struct Idp { pub id: String, pub kind: String, pub name: String, pub enabled: bool, pub cfg: J, pub secret: Option<String> }
impl Idp {
    fn s(&self, k: &str) -> String { self.cfg[k].as_str().unwrap_or("").trim().to_string() }
    fn on(&self, k: &str) -> bool { self.cfg[k] == true }
    fn auth_group(&self) -> Option<String> { Some(self.s("authGroup")).filter(|s| !s.is_empty()) }
}
pub fn all(c: &mut Conn, key: &str) -> Result<Vec<Idp>> {
    Ok(c.query("select id,kind,name,enabled,config,secret from pp_idp order by position, name", &[])?.iter().map(|r| Idp {
        id: r.get(0), kind: r.get(1), name: r.get(2), enabled: r.get(3), cfg: r.get(4),
        secret: r.get::<_, Option<Vec<u8>>>(5).and_then(|b| auth::decrypt(key, &b).ok()),
    }).collect())
}
/// The provider set in configuration (`sso.oidc.*`) rather than the admin console.
pub const CONFIGURED: &str = "configured-oidc";
/// Brings the configured provider in step with the settings, at start-up. Without an issuer, it goes.
pub fn from_config(cfg: &crate::config::Config, c: &mut Conn) -> Result<()> {
    let g = |k: &str| cfg.get(&format!("sso.oidc.{k}")).trim().to_string();
    let csv = |k: &str| -> Vec<String> { g(k).split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect() };
    if g("issuer").is_empty() { c.execute("delete from pp_idp where id=$1", &[&CONFIGURED])?; return Ok(()) }
    if g("client-id").is_empty() { bail!("sso.oidc.issuer is set, so sso.oidc.client-id must be too") }
    if !g("api-audience").is_empty() && (g("api-audience") == g("client-id") || g("api-group").is_empty()) { bail!("sso.oidc.api-audience must differ from sso.oidc.client-id, and needs sso.oidc.api-group") }
    if !g("scopes").split_whitespace().next().is_some_and(|s| s == "openid") { bail!("sso.oidc.scopes must start with openid") }
    // Papillon groups are named in settings, and kept by ID
    let group = |n: &str, c: &mut Conn| -> Result<String> { c.query_opt("select uuid from pp_object where kind='group' and not deleted and lower(name)=lower($1)", &[&n])?.map(|r| r.get(0)).with_context(|| format!("sso.oidc names the group {n}, which doesn't exist. Create it or import the application that has it first")) };
    let managed = csv("managed-groups").iter().map(|n| group(n, c)).collect::<Result<Vec<_>>>()?;
    let auth = if g("auth-group").is_empty() { String::new() } else { group(&g("auth-group"), c)? };
    let conf = json!({ "issuer": g("issuer"), "clientId": g("client-id"), "scopes": g("scopes"), "usernameClaim": g("username-claim"), "groupsClaim": g("groups-claim"),
        "apiAudience": g("api-audience"), "apiUserClaim": g("api-user-claim"), "apiGroup": if g("api-group").is_empty() { String::new() } else { group(&g("api-group"), c)? },
        "clientAuth": g("client-auth"), "acrValues": g("acr-values"), "requiredAuth": g("required-auth"), "createUsers": cfg.on("sso.oidc.create-users"), "adminGroups": csv("admin-groups"), "designerGroups": csv("designer-groups"), "managedGroups": managed, "authGroup": auth, "endSession": true, "configured": true });
    if (!conf["adminGroups"].as_array().unwrap().is_empty() || !conf["designerGroups"].as_array().unwrap().is_empty() || !managed.is_empty()) && g("groups-claim").is_empty() { bail!("sso.oidc.groups-claim must be set for the group settings to work") }
    match g("client-auth").as_str() {
        "" | "client_secret" => {}
        "private_key_jwt" => { #[cfg(not(target_arch = "wasm32"))] client_key(cfg.get("sso.oidc.client-secret")).context("sso.oidc.client-auth is private_key_jwt, so sso.oidc.client-secret must be the client's private key")?; }
        x => bail!("sso.oidc.client-auth must be client_secret or private_key_jwt, not {x}"),
    }
    let secret = match cfg.get("sso.oidc.client-secret") { "" => None, s => Some(auth::encrypt(cfg.get("secret.key"), s)?) };
    c.execute("insert into pp_idp(id,kind,name,enabled,config,secret,position) values ($1,'oidc',$2,true,$3,$4,0) on conflict (id) do update set name=$2, enabled=true, config=$3, secret=$4", &[&CONFIGURED, &g("name"), &conf, &secret])?;
    Ok(())
}
static KEY: std::sync::OnceLock<String> = std::sync::OnceLock::new();
/// Keeps the key that stored secrets are encrypted with. `auth::configure` calls this.
pub fn set_key(k: &str) { let _ = KEY.set(k.to_string()); }
pub(crate) fn key() -> String { KEY.get().cloned().unwrap_or_default() }

pub enum Pass { Local, Checked(bool), Elsewhere(String) }
/// Decides who checks a password, and checks it if that is a directory.
pub fn password(c: &mut Conn, name: &str, pw: &str) -> Result<Pass> {
    if !c.query_one("select exists (select 1 from pp_idp where enabled)", &[])?.get::<_, bool>(0) { return Ok(Pass::Local) }
    let idps: Vec<Idp> = all(c, &key())?.into_iter().filter(|i| i.enabled).collect();
    let user = c.query_opt("select username, idp from pp_user where lower(username)=lower($1)", &[&name])?;
    let Some(user) = user else {
        // Someone new: a directory that may create accounts can vouch for them
        for i in idps.iter().filter(|i| i.kind == "ldap" && i.on("createUsers")) {
            if let Some(found) = ldap::find(i, name)? { return Ok(Pass::Checked(ldap::check(i, &found.dn, pw)? && sync(c, i, &found.person, true).is_ok())) }
        }
        return Ok(Pass::Local)
    };
    let (username, made_by): (String, Option<String>) = (user.get(0), user.get(1));
    let Some(i) = owner(c, &idps, &username, made_by.as_deref())? else { return Ok(Pass::Local) };
    if i.kind != "ldap" { return Ok(Pass::Elsewhere(i.name.clone())) }
    let Some(found) = ldap::find(i, &username)? else { return Ok(Pass::Checked(false)) };
    Ok(Pass::Checked(ldap::check(i, &found.dn, pw)? && sync(c, i, &found.person, false).is_ok()))
}
/// The provider someone signs in with: the first whose authentication group has them, or the one that made their account.
fn owner<'a>(c: &mut Conn, idps: &'a [Idp], username: &str, made_by: Option<&str>) -> Result<Option<&'a Idp>> {
    for i in idps { if let Some(g) = i.auth_group() { if c.query_opt("select 1 from pp_group_member where grp=$1 and lower(member)=lower($2) and not is_group", &[&g, &username])?.is_some() { return Ok(Some(i)) } } }
    Ok(made_by.and_then(|m| idps.iter().find(|i| i.id == m)))
}

/// The lasting identity an OpenID Connect token names: its issuer and subject.
pub(crate) fn oidc_subject(claims: &serde_json::Value) -> Option<String> {
    claims["sub"].as_str().filter(|x| !x.is_empty()).map(|x| format!("{}\n{x}", claims["iss"].as_str().unwrap_or("").trim_end_matches('/')))
}

/// What a provider says about someone.
#[derive(Debug, Default)]
pub struct Person { pub username: String, pub first: String, pub last: String, pub email: String, pub groups: Option<Vec<String>>,
    /// Who the provider says this is, when it has a lasting identifier (OpenID Connect's issuer and subject). Usernames can change at the provider.
    pub subject: Option<String> }
/// Brings an account up to date with what the provider says, creating it if allowed.
pub fn sync(c: &mut Conn, i: &Idp, p: &Person, may_create: bool) -> Result<User> {
    let mut t = c.transaction()?;
    let c = &mut t;
    let u = p.username.trim();
    if u.is_empty() { bail!("{} didn't say who this is. Check the username claim or attribute", i.name) }
    match c.query_opt("select username, active, idp, password is not null, coalesce(email,''), sso_subject from pp_user where lower(username)=lower($1) for update", &[&u])? {
        Some(r) => {
            if !r.get::<_, bool>(1) { bail!("This account is turned off. Ask an administrator") }
            let name: String = r.get(0);
            // A provider only signs in to an account that is its own: one it made, one with no password (made by
            // provisioning or for single sign-on), or one in its sign-in group. Otherwise anyone the provider lets
            // pick a username, such as admin, could take over a local account
            let (mine, password) = (r.get::<_, Option<String>>(2).as_deref() == Some(i.id.as_str()), r.get::<_, bool>(3));
            // An account another provider made belongs to that provider, unless both are the same identity source
            // (the same issuer, directory or signing certificate set up twice, as when moving it into configuration)
            let other = match r.get::<_, Option<String>>(2).filter(|x| *x != i.id) {
                None => false,
                Some(o) => match c.query_opt("select kind, config from pp_idp where id=$1", &[&o])? {
                    None => false,
                    Some(row) => {
                        let (kind, cfg): (String, serde_json::Value) = (row.get(0), row.get(1));
                        let same = |k: &str| cfg[k].as_str().is_some_and(|v| !v.is_empty() && Some(v) == i.cfg[k].as_str());
                        !(kind == i.kind && ["issuer", "url", "certificate"].iter().any(|k| same(k)))
                    }
                },
            };
            if i.auth_group().is_none() && other { bail!("{name} signs in with another provider. An administrator can let it use {} by putting it in the provider's sign-in group", i.name) }
            if i.auth_group().is_none() && !mine && password { bail!("{name} signs in with a password. An administrator can let it use {} by putting it in the provider's sign-in group", i.name) }
            // Claiming an account nobody signs in to yet: when it has an email address, the provider must give the same, so a
            // provider that lets people choose their username can't take over an account someone else was given
            let (known, said) = (r.get::<_, String>(4), p.email.trim().to_string());
            if !mine && i.auth_group().is_none() && !known.is_empty() && !known.eq_ignore_ascii_case(&said) { bail!("{name} belongs to someone with a different email address than {} gave. An administrator can link it by putting it in the provider's sign-in group", i.name) }
            if !mine && i.auth_group().is_none() { c.execute("update pp_user set idp=$2 where username=$1 and idp is null", &[&name, &i.id])?; }
            if let Some(g) = i.auth_group() { if c.query_opt("select 1 from pp_group_member where grp=$1 and lower(member)=lower($2) and not is_group", &[&g, &name])?.is_none() { bail!("{name} isn't allowed to sign in with {}. Ask an administrator", i.name) } }
            // Once someone has signed in, the account stays theirs: a provider that lets people change their own
            // username can't hand it to another person, even one in the sign-in group
            if let (Some(said), Some(known)) = (&p.subject, r.get::<_, Option<String>>(5)) {
                if *said != known { bail!("{name} is linked to a different person at {}. An administrator can unlink it in Users", i.name) }
            }
            c.execute("update pp_user set first_name=coalesce(nullif($2,''),first_name), last_name=coalesce(nullif($3,''),last_name), email=coalesce(nullif($4,''),email), sso_subject=coalesce(sso_subject,$5) where username=$1", &[&name, &p.first, &p.last, &p.email, &p.subject])?;
        }
        None => {
            if !(may_create && i.on("createUsers")) { bail!("There's no Papillon account for {u}. Ask an administrator") }
            // Appian needs all four to create an account, and so do we
            if [&p.first, &p.last, &p.email].iter().any(|s| s.trim().is_empty()) { bail!("{} didn't send a first name, last name and email for {u}, which a new account needs", i.name) }
            if !u.chars().all(|c| c.is_alphanumeric() || "._-@+".contains(c)) || u.len() > 100 { bail!("{u} can't be a Papillon username") }
            c.execute("insert into pp_user(username,first_name,last_name,email,role,idp,sso_subject) values ($1,$2,$3,$4,'user',$5,$6)", &[&u, &p.first, &p.last, &p.email, &i.id, &p.subject])?;
            c.execute("insert into pp_group_member values ('SYSTEM_GROUP_ROLE_APPLICATION_USERS',$1,false) on conflict do nothing", &[&u])?;
            if let Some(g) = i.auth_group() { c.execute("insert into pp_group_member values ($1,$2,false) on conflict do nothing", &[&g, &u])?; }
            crate::store::audit(c, "system", "user-create", u, &format!("by {}", i.name))?;
        }
    }
    // Roles can follow the provider's groups: administrator, designer, or neither
    let list = |k: &str| -> Vec<String> { i.cfg[k].as_array().into_iter().flatten().filter_map(|g| g.as_str()).map(|g| g.trim().to_lowercase()).filter(|g| !g.is_empty()).collect() };
    let (admins, designers) = (list("adminGroups"), list("designerGroups"));
    if let (Some(have), false) = (&p.groups, admins.is_empty() && designers.is_empty()) {
        let have: Vec<String> = have.iter().map(|g| g.trim().to_lowercase()).collect();
        let want = if have.iter().any(|g| admins.contains(g)) { "admin" } else if have.iter().any(|g| designers.contains(g)) { "designer" } else { "user" };
        let r = c.query_one("select username, role from pp_user where lower(username)=lower($1)", &[&u])?;
        let (name, cur): (String, String) = (r.get(0), r.get(1));
        if cur != want {
            // Never leaves Papillon without an active administrator
            let others: i64 = c.query_one("select count(*) from pp_user where role='admin' and active and lower(username)<>lower($1)", &[&name])?.get(0);
            if cur == "admin" && others == 0 {
                crate::store::audit(c, "system", "user-change", &name, &format!("kept as administrator: {} would remove the last one", i.name))?;
            } else {
                c.execute("update pp_user set role=$2 where username=$1", &[&name, &want])?;
                crate::store::audit(c, "system", "user-change", &name, &format!("role {cur} to {want}, from {}", i.name))?;
            }
        }
    }
    // Only the groups this provider manages change. Members added by hand elsewhere stay
    if let (Some(have), Some(managed)) = (&p.groups, i.cfg["managedGroups"].as_array()) {
        let have: Vec<String> = have.iter().map(|g| g.to_lowercase()).collect();
        for g in managed.iter().filter_map(|g| g.as_str()) {
            let name: Option<String> = c.query_opt("select name from pp_object where uuid=$1 and kind='group' and not deleted", &[&g])?.map(|r| r.get(0));
            let Some(name) = name else { continue };
            if have.contains(&name.to_lowercase()) || have.contains(&g.to_lowercase()) {
                if c.execute("insert into pp_group_member values ($1,$2,false) on conflict do nothing", &[&g, &u])? > 0 {
                    crate::store::audit(c, "system", "group-member-add", g, &format!("{u}, from {}", i.name))?;
                }
            } else if c.execute("delete from pp_group_member where grp=$1 and lower(member)=lower($2) and not is_group", &[&g, &u])? > 0 {
                crate::store::audit(c, "system", "group-member-remove", g, &format!("{u}, from {}", i.name))?;
            }
        }
    }
    let user = auth::load_user(c,u)?.context("The account is unavailable")?;
    t.commit()?;
    Ok(user)
}

/// Only HTTPS and LDAPS, except on this machine, where tests and trials run.
fn secure(url: &str, tls: &[&str], plain: &str) -> Result<()> {
    let host = url.split("://").nth(1).unwrap_or("").split(['/', ':', '?']).next().unwrap_or("");
    if tls.iter().any(|s| url.starts_with(s)) || (url.starts_with(plain) && matches!(host, "localhost" | "127.0.0.1" | "[::1]")) { return Ok(()) }
    bail!("Use {} for {url}. Passwords and tokens mustn't cross the network unencrypted", tls[0])
}

#[cfg(not(target_arch = "wasm32"))]
pub use native::*;
#[cfg(target_arch = "wasm32")]
pub use stub::*;

#[cfg(target_arch = "wasm32")]
mod stub {
    use super::*;
    pub mod ldap { use super::*; pub struct Found { pub dn: String, pub person: Person } pub fn find(_: &Idp, _: &str) -> Result<Option<Found>> { bail!("The sample in your browser can't reach a directory") } pub fn check(_: &Idp, _: &str, _: &str) -> Result<bool> { Ok(false) } }
    pub fn test(_: &Idp, _: &str, _: &str) -> Result<String> { bail!("The sample in your browser can't reach identity providers") }
}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    pub mod saml;
    use super::*;
    use crate::http::{deny, Req, Resp};
    use std::collections::HashMap;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    fn agent() -> ureq::Agent {
        let mut a = ureq::AgentBuilder::new().timeout(Duration::from_secs(10));
        if let Some(c) = crate::tls::OIDC.get() { a = a.tls_config(c.clone()); }
        a.build()
    }
    /// Discovery documents and signing keys, kept for an hour
    static CACHE: Mutex<Option<HashMap<String, (Instant, J)>>> = Mutex::new(None);
    fn fetch(url: &str, fresh: bool) -> Result<J> {
        if !fresh { if let Some((at, j)) = CACHE.lock().unwrap().get_or_insert_with(HashMap::new).get(url) { if at.elapsed() < Duration::from_secs(3600) { return Ok(j.clone()) } } }
        let j: J = agent().get(url).call().with_context(|| format!("Can't read {url}"))?.into_json().with_context(|| format!("{url} didn't return JSON"))?;
        CACHE.lock().unwrap().get_or_insert_with(HashMap::new).insert(url.into(), (Instant::now(), j.clone()));
        Ok(j)
    }
    fn discover(i: &Idp) -> Result<J> {
        let iss = i.s("issuer").trim_end_matches('/').to_string();
        secure(&iss, &["https://"], "http://")?;
        let d = fetch(&format!("{iss}/.well-known/openid-configuration"), false)?;
        // A provider may only speak for itself
        if d["issuer"].as_str().map(|x| x.trim_end_matches('/')) != Some(iss.as_str()) { bail!("{} says its issuer is {}, not {iss}", i.name, d["issuer"]) }
        for k in ["authorization_endpoint", "token_endpoint", "jwks_uri"] { secure(d[k].as_str().with_context(|| format!("{} has no {k}", i.name))?, &["https://"], "http://")?; }
        Ok(d)
    }
    fn b64(b: &[u8]) -> String { use base64::Engine; base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b) }
    fn enc(s: &str) -> String { s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect() }
    fn callback(app: &App, r: &Req) -> String { format!("{}/suite/auth/oidc/callback", r.base(app)) }
    fn cookie(r: &Req, n: &str) -> Option<String> { r.headers.get_all("cookie").iter().filter_map(|v| v.to_str().ok()).flat_map(|v| v.split(';')).find_map(|p| p.trim().strip_prefix(&format!("{n}=")).map(Into::into)) }
    fn to_signin(m: &str) -> Resp { Resp::text("").code(302).with("location", format!("/suite/?signin-error={}", enc(m))).with("set-cookie", "papillon_sso=; Path=/suite/auth; Max-Age=0") }

    /// `/suite/auth/oidc/{id}` sends the browser to the provider; `/suite/auth/oidc/callback` brings it back.
    pub fn route(app: &App, r: &Req, rest: &[&str]) -> Result<Resp> {
        let mut c = app.pool.get()?;
        // Starting a sign-in needs the sign-in notice accepted first: back to the sign-in page, which shows it
        let starting = matches!(rest, ["oidc", id] | ["saml", id] if !["callback", "acs", "metadata"].contains(id));
        if starting && r.q("accepted").as_deref() != Some("1") && crate::http::notice(app, &mut c)?.is_some() {
            let back = r.q("back").filter(|b| b.starts_with("/suite/") && !b.starts_with("//") && !b.contains('\\')).unwrap_or_else(|| "/suite/".into());
            return Ok(Resp::text("").code(302).with("location", back));
        }
        match rest {
            ["saml", "metadata"] => saml::metadata(app, r, &mut c),
            ["saml", id] => Ok(saml::route(app, r, &mut c, id).unwrap_or_else(|e| {
                app.log.audit("", &r.ip, "sign-in-failed", &format!("{e:#}"));
                to_signin("SAML sign-in failed. Try again or ask an administrator to check the audit log")
            })),
            ["oidc", id, "jwks"] => {
                let i = all(&mut c, app.cfg.get("secret.key"))?.into_iter().find(|i| i.id == *id && i.kind == "oidc" && i.s("clientAuth") == "private_key_jwt");
                match i.and_then(|i| public_jwks(i.secret.as_deref().unwrap_or("")).ok()) { Some(k) => Ok(Resp::json(k)), None => deny(404, "This provider doesn't use a key") }
            }
            ["oidc", "callback"] => Ok(finish(app, r, &mut c).unwrap_or_else(|e| { app.log.audit("", &r.ip, "sign-in-failed", &format!("{e:#}")); to_signin(&format!("{e:#}")) })),
            ["oidc", id] => {
                let i = all(&mut c, app.cfg.get("secret.key"))?.into_iter().find(|i| i.id == *id && i.enabled && i.kind == "oidc");
                let Some(i) = i else { return deny(404, "There is no such identity provider") };
                let d = match discover(&i) { Ok(d) => d, Err(e) => { app.log.error(&format!("{}: {e:#}", i.name)); return Ok(to_signin(&format!("Can't reach {} right now. Try again, or ask an administrator", i.name))) } };
                // Only addresses in Papillon, so this can't send anyone elsewhere
                let back = r.q("back").filter(|b| b.starts_with("/suite/") && !b.starts_with("//") && !b.contains('\\')).unwrap_or_else(|| "/suite/".into());
                let (state, nonce, verifier) = (auth::token(), auth::token(), auth::token() + &auth::token());
                c.execute("insert into pp_auth_state values ($1,$2,$3,$4,$5, now() + interval '10 minutes')", &[&auth::sha(&state), &i.id, &verifier, &nonce, &back])?;
                use sha2::Digest;
                let scope = { let s = i.s("scopes"); if s.is_empty() { "openid profile email".to_string() } else { s } };
                let url = format!("{}{}response_type=code&client_id={}&redirect_uri={}&scope={}&state={}&nonce={}&code_challenge={}&code_challenge_method=S256",
                    d["authorization_endpoint"].as_str().unwrap_or(""), if d["authorization_endpoint"].as_str().unwrap_or("").contains('?') { "&" } else { "?" },
                    enc(&i.s("clientId")), enc(&callback(app, r)), enc(&scope), state, nonce, b64(&sha2::Sha256::digest(verifier.as_bytes())))
                    + &Some(i.s("acrValues")).filter(|a| !a.is_empty()).map(|a| format!("&acr_values={}", enc(&a))).unwrap_or_default();
                let sec = if app.cfg.get("server.url").starts_with("https") { "; Secure" } else { "" };
                // The state is also kept in this browser, so nobody can finish a sign-in that someone else started
                Ok(Resp::text("").code(302).with("location", url).with("set-cookie", format!("papillon_sso={state}; Path=/suite/auth; HttpOnly; SameSite=Lax; Max-Age=600{sec}")))
            }
            _ => deny(404, "Not found"),
        }
    }
    fn finish(app: &App, r: &Req, c: &mut Conn) -> Result<Resp> {
        if let Some(e) = r.q("error") { bail!("The identity provider refused: {}", r.q("error_description").unwrap_or(e)) }
        let state = r.q("state").unwrap_or_default();
        if state.is_empty() || cookie(r, "papillon_sso").as_deref() != Some(state.as_str()) { bail!("This sign-in started in another browser, or took too long. Try again") }
        let s = c.query_opt("delete from pp_auth_state where hash=$1 and expires > now() returning idp,verifier,nonce,back", &[&auth::sha(&state)])?.context("This sign-in took too long. Try again")?;
        let (idp, verifier, nonce, back): (String, String, String, String) = (s.get(0), s.get(1), s.get(2), s.get(3));
        let i = all(c, app.cfg.get("secret.key"))?.into_iter().find(|i| i.id == idp && i.enabled && i.kind == "oidc").context("That identity provider was turned off")?;
        let d = discover(&i)?;
        let code = r.q("code").context("The identity provider sent no code")?;
        let mut form = vec![("grant_type", "authorization_code".to_string()), ("code", code), ("redirect_uri", callback(app, r)), ("code_verifier", verifier), ("client_id", i.s("clientId"))];
        let secret = i.secret.clone().unwrap_or_default();
        let mut req = agent().post(d["token_endpoint"].as_str().unwrap_or(""));
        // client_secret_basic is the default; some providers only take the secret in the form
        let basic = d["token_endpoint_auth_methods_supported"].as_array().is_none_or(|m| m.iter().any(|x| x == "client_secret_basic"));
        if i.s("clientAuth") == "private_key_jwt" {
            // A signed assertion instead of a shared secret: the provider checks it with Papillon's published public key
            form.push(("client_assertion_type", "urn:ietf:params:oauth:client-assertion-type:jwt-bearer".into()));
            form.push(("client_assertion", assertion(&i, &secret, d["token_endpoint"].as_str().unwrap_or(""))?));
        } else if !secret.is_empty() { if basic { use base64::Engine; req = req.set("Authorization", &format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(format!("{}:{}", enc(&i.s("clientId")), enc(&secret))))) } else { form.push(("client_secret", secret)) } }
        let pairs: Vec<(&str, &str)> = form.iter().map(|(k, v)| (*k, v.as_str())).collect();
        let t: J = match req.send_form(&pairs) { Ok(x) => x.into_json()?, Err(ureq::Error::Status(s, x)) => bail!("{} refused the sign-in ({s}): {}", i.name, x.into_string().unwrap_or_default().chars().take(300).collect::<String>()), Err(e) => bail!("Can't reach {}: {e}", i.name) };
        let idt = t["id_token"].as_str().context("The identity provider sent no ID token")?;
        let mut claims = verify(&i, &d, idt, &nonce)?;
        if i.on("useUserInfo") {
            if let (Some(u), Some(at)) = (d["userinfo_endpoint"].as_str(), t["access_token"].as_str()) {
                secure(u, &["https://"], "http://")?;
                let x: J = agent().get(u).set("Authorization", &format!("Bearer {at}")).call()?.into_json()?;
                // The answer must be about the same person
                if x["sub"] != claims["sub"] { bail!("The user info is about someone else") }
                if let (Some(m), Some(x)) = (claims.as_object_mut(), x.as_object()) { for (k, v) in x { m.insert(k.clone(), v.clone()); } }
            }
        }
        let claim = |k: &str, dflt: &str| { let n = i.s(k); let n = if n.is_empty() { dflt.to_string() } else { n }; match &claims[&n] { J::String(s) => s.clone(), J::Null => String::new(), v => v.to_string() } };
        let groups = Some(i.s("groupsClaim")).filter(|g| !g.is_empty()).map(|g| match &claims[&g] { J::Array(a) => a.iter().filter_map(|x| x.as_str().map(Into::into)).collect(), J::String(s) => vec![s.clone()], _ => vec![] });
        assurance(&i, &claims)?;
        let subject = oidc_subject(&claims);
        let p = Person { username: claim("usernameClaim", "preferred_username"), first: claim("firstNameClaim", "given_name"), last: claim("lastNameClaim", "family_name"), email: claim("emailClaim", "email"), groups, subject };
        signed_in(app, r, c, &i, &p, idt, back)
    }
    fn signed_in(app: &App, r: &Req, c: &mut Conn, i: &Idp, p: &Person, idt: &str, back: String) -> Result<Resp> {
        let user = sync(c, i, p, true)?;
        if user.must_change { c.execute("update pp_user set must_change=false where username=$1", &[&user.username])?; }
        let (token, _) = auth::start(c, &user, Some((&i.id, idt)))?;
        c.execute("insert into pp_login(username,ip,ok) values ($1,$2,true)", &[&user.username, &r.ip])?;
        app.log.audit(&user.username, &r.ip, "sign-in", &i.name);
        let sec = if app.cfg.get("server.url").starts_with("https") { "; Secure" } else { "" };
        Ok(Resp::text("").code(302).with("location", back).with("set-cookie", format!("papillon_session={token}; Path=/suite; HttpOnly; SameSite=Lax{sec}")).with("set-cookie", "papillon_sso=; Path=/suite/auth; Max-Age=0"))
    }
    /// With `requiredAuth` set, the provider must say it used one of those methods: the ID token's `acr` is one
    /// of them, or its `amr` lists one. A policy at the provider that slips can't then let someone in without, say, a smart card.
    fn assurance(i: &Idp, claims: &J) -> Result<()> {
        let want: Vec<String> = i.s("requiredAuth").split([',', ' ']).map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect();
        if want.is_empty() { return Ok(()) }
        let acr = claims["acr"].as_str().map(|a| vec![a.to_string()]).unwrap_or_default();
        let amr: Vec<String> = claims["amr"].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(Into::into)).collect();
        if acr.iter().chain(&amr).any(|m| want.iter().any(|w| w == m)) { return Ok(()) }
        let used = acr.iter().chain(&amr).cloned().collect::<Vec<_>>();
        bail!("{} didn't confirm a sign-in method Papillon requires ({}). It reported {}", i.name, want.join(", "), if used.is_empty() { "none".into() } else { used.join(", ") })
    }
    /// Reads a private key for `private_key_jwt`: RSA (signed with RS256) or EC P-256 (ES256), in PEM.
    pub fn client_key(pem: &str) -> Result<(jsonwebtoken::EncodingKey, jsonwebtoken::Algorithm)> {
        use jsonwebtoken::{Algorithm, EncodingKey};
        // A trial signature, since a public key or another curve would otherwise only fail at sign-in
        let works = |k: &EncodingKey, a| jsonwebtoken::encode(&jsonwebtoken::Header::new(a), &json!({ "trial": true }), k).is_ok() && jsonwebtoken::jwk::Jwk::from_encoding_key(k, a).is_ok();
        if let Ok(k) = EncodingKey::from_rsa_pem(pem.as_bytes()) { if works(&k, Algorithm::RS256) { return Ok((k, Algorithm::RS256)) } }
        if let Ok(k) = EncodingKey::from_ec_pem(pem.as_bytes()) { if works(&k, Algorithm::ES256) { return Ok((k, Algorithm::ES256)) } }
        bail!("The private key must be an RSA or EC P-256 private key in PEM, unencrypted (BEGIN PRIVATE KEY or BEGIN RSA PRIVATE KEY)")
    }
    /// The public half of the client key as a JWK set, for the provider to register or fetch.
    pub fn public_jwks(pem: &str) -> Result<J> {
        let (k, alg) = client_key(pem)?;
        let mut jwk = jsonwebtoken::jwk::Jwk::from_encoding_key(&k, alg)?;
        jwk.common.key_id = Some(jwk.thumbprint(jsonwebtoken::jwk::ThumbprintHash::SHA256)?);
        jwk.common.public_key_use = Some(jsonwebtoken::jwk::PublicKeyUse::Signature);
        Ok(json!({ "keys": [jwk] }))
    }
    fn assertion(i: &Idp, pem: &str, audience: &str) -> Result<String> {
        let (k, alg) = client_key(pem).context("The client's private key can't be read")?;
        let jwks = public_jwks(pem)?;
        let mut h = jsonwebtoken::Header::new(alg);
        h.kid = jwks["keys"][0]["kid"].as_str().map(Into::into);
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_secs();
        let id = i.s("clientId");
        Ok(jsonwebtoken::encode(&h, &json!({ "iss": id, "sub": id, "aud": audience, "jti": auth::token(), "iat": now, "nbf": now, "exp": now + 120 }), &k)?)
    }
    /// Checks an ID token: signed by the provider's published key, for this client, current, and for this sign-in.
    fn verify(i: &Idp, d: &J, token: &str, nonce: &str) -> Result<J> {
        let claims = signed(d, token, &i.s("clientId"))?;
        if claims["nonce"].as_str() != Some(nonce) { bail!("The ID token is from another sign-in") }
        if claims["aud"].as_array().is_some_and(|a| a.len() > 1) && claims["azp"].as_str() != Some(i.s("clientId").as_str()) { bail!("The ID token was issued to another client") }
        Ok(claims)
    }
    /// Checks a token is signed by the provider's published key, from its issuer, for `audience`, and current.
    fn signed(d: &J, token: &str, audience: &str) -> Result<J> {
        use jsonwebtoken::{jwk::JwkSet, Algorithm::*};
        let h = jsonwebtoken::decode_header(token)?;
        // Never a shared secret or no signature
        if !matches!(h.alg, RS256 | RS384 | RS512 | PS256 | PS384 | PS512 | ES256 | ES384 | EdDSA) { bail!("The ID token is signed with {:?}, which Papillon doesn't accept", h.alg) }
        let jwks = d["jwks_uri"].as_str().unwrap_or("");
        let pick = |fresh| -> Result<Option<jsonwebtoken::jwk::Jwk>> { let set: JwkSet = serde_json::from_value(fetch(jwks, fresh)?)?; Ok(match &h.kid { Some(k) => set.find(k).cloned(), None if set.keys.len() == 1 => set.keys.first().cloned(), None => None }) };
        // A key that isn't known yet may be new: the provider rotates them
        let jwk = match pick(false)? { Some(k) => k, None => pick(true)?.context("The ID token was signed with a key the provider doesn't publish")? };
        let mut v = jsonwebtoken::Validation::new(h.alg);
        v.set_issuer(&[d["issuer"].as_str().unwrap_or("")]); v.set_audience(&[audience]); v.leeway = 60; v.set_required_spec_claims(&["exp", "iss", "aud", "sub"]);
        Ok(jsonwebtoken::decode::<J>(token, &jsonwebtoken::DecodingKey::from_jwk(&jwk)?, &v).map_err(|e| anyhow::anyhow!("The token isn't valid: {e}"))?.claims)
    }
    /// A service calling Papillon's APIs with an access token from the identity provider, such as one from the client
    /// credentials grant, instead of a Papillon API key. Only providers with an API audience accept them, and only
    /// for accounts in the provider's API group, so a person's token can't become someone else's account.
    pub fn api_token(app: &App, c: &mut Conn, token: &str) -> Result<Option<User>> {
        if token.matches('.').count() != 2 { return Ok(None) }
        for i in all(c, app.cfg.get("secret.key"))?.into_iter().filter(|i| i.enabled && i.kind == "oidc" && !i.s("apiAudience").is_empty() && !i.s("apiGroup").is_empty()) {
            // Tokens from another issuer fail here quickly; the keys and discovery are cached
            let Ok(d) = discover(&i) else { continue };
            let Ok(claims) = signed(&d, token, &i.s("apiAudience")) else { continue };
            let n = { let k = i.s("apiUserClaim"); if k.is_empty() { "sub".to_string() } else { k } };
            let Some(name) = claims[&n].as_str().filter(|x| !x.is_empty()) else { continue };
            if c.query_opt("select 1 from pp_group_member where grp=$1 and lower(member)=lower($2) and not is_group", &[&i.s("apiGroup"), &name])?.is_none() {
                bail!("{name} isn't in {}'s API group, so its tokens can't call Papillon", i.name)
            }
            // A username can move to someone else at the provider; the account stays with the subject it was linked to
            if let Some(known) = c.query_opt("select sso_subject from pp_user where lower(username)=lower($1)", &[&name])?.and_then(|r| r.get::<_, Option<String>>(0)) {
                if oidc_subject(&claims).as_deref() != Some(known.as_str()) { bail!("{name} is linked to a different person at {}, so this token can't call Papillon as {name}", i.name) }
            }
            return auth::load(c, name)
        }
        Ok(None)
    }
    /// Where to send someone who signs out, so they sign out at the provider too.
    pub fn sign_out(app: &App, r: &Req, c: &mut Conn, session: &str) -> Result<Option<String>> {
        let Some(s) = c.query_opt("select idp, id_token from pp_session where hash=$1 and idp is not null", &[&auth::sha(session)])? else { return Ok(None) };
        let (idp, idt): (String, Option<String>) = (s.get(0), s.get(1));
        let Some(i) = all(c, app.cfg.get("secret.key"))?.into_iter().find(|i| i.id == idp && i.kind == "oidc") else { return Ok(None) };
        if i.cfg["endSession"] == false { return Ok(None) }
        let Some(end) = discover(&i).ok().and_then(|d| d["end_session_endpoint"].as_str().map(String::from)) else { return Ok(None) };
        Ok(Some(format!("{end}{}client_id={}&post_logout_redirect_uri={}{}", if end.contains('?') { "&" } else { "?" }, enc(&i.s("clientId")), enc(&format!("{}/suite/", r.base(app))), idt.map(|t| format!("&id_token_hint={t}")).unwrap_or_default())))
    }

    pub mod ldap {
        use super::*;
        use ldap3::{LdapConn, LdapConnSettings, Scope, SearchEntry};
        pub struct Found { pub dn: String, pub person: Person }
        fn connect(i: &Idp) -> Result<LdapConn> {
            let url = i.s("url");
            let tls = i.on("startTls");
            if !tls { secure(&url, &["ldaps://"], "ldap://")?; } else if !url.starts_with("ldap://") { bail!("StartTLS needs an ldap:// address") }
            let mut settings = LdapConnSettings::new().set_conn_timeout(Duration::from_secs(10)).set_starttls(tls);
            if let Some(c) = crate::tls::LDAP.get() { settings = settings.set_config(c.clone()); }
            LdapConn::with_settings(settings, &url).with_context(|| format!("Can't reach the directory {}", i.name))
        }
        fn attr(e: &SearchEntry, k: &str) -> String { e.attrs.iter().find(|(n, _)| n.eq_ignore_ascii_case(k)).and_then(|(_, v)| v.first().cloned()).unwrap_or_default() }
        /// Looks someone up with the provider's own account.
        pub fn find(i: &Idp, username: &str) -> Result<Option<Found>> {
            if username.trim().is_empty() { return Ok(None) }
            let mut l = connect(i)?;
            let bind = i.s("bindDn");
            if !bind.is_empty() { l.simple_bind(&bind, i.secret.as_deref().unwrap_or(""))?.success().with_context(|| format!("{} refused Papillon's own account ({bind})", i.name))?; }
            let filter = { let f = i.s("filter"); if f.is_empty() { "(uid={username})".to_string() } else { f } }.replace("{username}", &ldap3::ldap_escape(username));
            let k = |n: &str, d: &str| { let v = i.s(n); if v.is_empty() { d.to_string() } else { v } };
            let (un, fi, la, em, gr) = (k("usernameAttribute", "uid"), k("firstNameAttribute", "givenName"), k("lastNameAttribute", "sn"), k("emailAttribute", "mail"), i.s("groupsAttribute"));
            let (rs, _) = l.search(&i.s("baseDn"), Scope::Subtree, &filter, vec![un.as_str(), fi.as_str(), la.as_str(), em.as_str(), gr.as_str()])?.success()?;
            let _ = l.unbind();
            if rs.len() > 1 { bail!("{} has several entries for {username}. Make the filter stricter", i.name) }
            let Some(e) = rs.into_iter().next().map(SearchEntry::construct) else { return Ok(None) };
            // Groups are given by name, like cn=EQ Approvers,ou=groups,... ; the first part is matched to Papillon groups
            let groups = (!gr.is_empty()).then(|| e.attrs.iter().filter(|(n, _)| n.eq_ignore_ascii_case(&gr)).flat_map(|(_, v)| v.iter()).flat_map(|v| { let cn = v.split(',').next().and_then(|p| p.split_once('=')).map(|x| x.1.to_string()); [Some(v.clone()), cn] }).flatten().collect());
            let person = Person { username: { let u = attr(&e, &un); if u.is_empty() { username.into() } else { u } }, first: attr(&e, &fi), last: attr(&e, &la), email: attr(&e, &em), groups, subject: None };
            Ok(Some(Found { dn: e.dn, person }))
        }
        /// Checks a password by signing in to the directory as that person.
        pub fn check(i: &Idp, dn: &str, pw: &str) -> Result<bool> {
            // An empty password is an anonymous sign-in, which many directories allow
            if pw.is_empty() { return Ok(false) }
            let mut l = connect(i)?;
            let r = l.simple_bind(dn, pw)?;
            let _ = l.unbind();
            match r.rc { 0 => Ok(true), 49 => Ok(false), n => bail!("{} answered {n}: {}", i.name, r.text) }
        }
    }

    /// For the admin console: checks the settings, and for a directory, looks someone up.
    pub fn test(i: &Idp, username: &str, pw: &str) -> Result<String> {
        match i.kind.as_str() {
            "saml" => saml::test(i),
            "oidc" => { let d = discover(i)?; Ok(format!("Found {}. It signs ID tokens with {}.", d["issuer"].as_str().unwrap_or(""), d["id_token_signing_alg_values_supported"].as_array().map(|a| a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(", ")).unwrap_or_default())) }
            _ => match ldap::find(i, username)? {
                None => Ok(format!("Connected, but there's no one called {username} under {}", i.s("baseDn"))),
                Some(f) => Ok(format!("Found {} ({} {}, {}).{}{}", f.dn, f.person.first, f.person.last, f.person.email, f.person.groups.map(|g| format!(" Groups: {}.", g.join("; "))).unwrap_or_default(), if pw.is_empty() { String::new() } else if ldap::check(i, &f.dn, pw)? { " The password is right.".into() } else { " The password is wrong.".into() })),
            },
        }
    }
}

/// What the sign-in page offers.
pub fn options(c: &mut Conn, passwords: bool) -> Result<J> {
    let l: Vec<J> = c.query("select id,name,kind from pp_idp where enabled order by position, name", &[])?.iter().map(|r| json!({ "id": r.get::<_, String>(0), "name": r.get::<_, String>(1), "kind": r.get::<_, String>(2) })).collect();
    Ok(json!({ "providers": l.iter().filter(|x| x["kind"] != "ldap").collect::<Vec<_>>(), "passwords": passwords || l.iter().all(|x| x["kind"] == "ldap"), "directory": l.iter().any(|x| x["kind"] == "ldap") }))
}
