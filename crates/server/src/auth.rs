//! Passwords, sessions, API keys, secrets and object permissions.
use crate::db::Conn;
use crate::store::{Obj, Registry};
use anyhow::{bail, Result};
use argon2::password_hash::{rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use chacha20poly1305::{aead::{Aead, AeadCore, KeyInit}, ChaCha20Poly1305};
use serde_json::Value as J;
use sha2::{Digest, Sha256};
use std::collections::HashSet;

pub fn token() -> String { format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple()) }
pub fn sha(s: &str) -> String { Sha256::digest(s).iter().map(|b| format!("{b:02x}")).collect() }

/// The sign-in rules from the configuration. `configure` sets them when a node starts.
#[derive(Clone, Debug)]
pub struct Policy { pub classes: usize, pub history: i64, pub min_age: i32, pub max_age: i32, pub sessions: i64, pub min_password: usize, pub max_failures: i64, pub lockout_minutes: i32, pub hours: i32, pub idle: i32, pub admin_idle: i32 }
impl Default for Policy { fn default() -> Self { Policy { classes: 0, history: 0, min_age: 0, max_age: 0, sessions: 0, min_password: 10, max_failures: 5, lockout_minutes: 15, hours: 8, idle: 65, admin_idle: 65 } } }
static POLICY: std::sync::OnceLock<Policy> = std::sync::OnceLock::new();
pub fn configure(c: &crate::config::Config) {
    let n = |k: &str| c.int(k) as i32;
    #[cfg(not(target_arch = "wasm32"))]
    papillon_expr::encrypted::configure(c.get("secret.key"));
    crate::sso::set_key(c.get("secret.key"));
    let _ = POLICY.set(Policy { classes: n("password.require-classes") as usize, history: c.int("password.history") as i64,
        min_age: n("password.min-age-days"), max_age: n("password.max-age-days"), sessions: c.int("session.max-concurrent") as i64, min_password: c.int("password.min-length") as usize, max_failures: c.int("login.max-failures") as i64, lockout_minutes: n("login.lockout-minutes"), hours: n("session.hours"), idle: n("session.idle-minutes"), admin_idle: n("session.admin-idle-minutes") });
}
pub fn policy() -> Policy { POLICY.get().cloned().unwrap_or_default() }

fn classes(p: &str) -> usize {
    [p.chars().any(char::is_uppercase), p.chars().any(char::is_lowercase),
     p.chars().any(|x| x.is_ascii_digit()), p.chars().any(|x| !x.is_alphanumeric() && !x.is_whitespace() && !x.is_control())]
        .into_iter().filter(|x| *x).count()
}

pub fn hash_password(username: &str, p: &str) -> Result<String> {
    let min = policy().min_password;
    if p.chars().count() < min { bail!("Use a password with at least {min} characters") }
    let required = policy().classes;
    if classes(p) < required { bail!("Use at least {required} of uppercase, lowercase, digit and special character") }
    let folded = p.to_lowercase();
    // A one- or two-letter username would rule out too many passwords
    if username.chars().count() >= 3 && folded.contains(&username.to_lowercase()) || folded.trim() == username.to_lowercase() { bail!("Choose a password that doesn't contain your username") }
    if include_str!("common-passwords.txt").split_whitespace().any(|word| word == folded.trim()) { bail!("That password is too common. Choose another one") }
    Ok(argon2::Argon2::default().hash_password(p.as_bytes(), &SaltString::generate(&mut OsRng)).map_err(|e| anyhow::anyhow!("{e}"))?.to_string())
}
fn verify(p: &str, h: Option<&str>) -> bool {
    // Do the same work for unknown users, so timing doesn't reveal who exists
    static DUMMY: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    let d = DUMMY.get_or_init(|| argon2::Argon2::default().hash_password(b"no such person here", &SaltString::generate(&mut OsRng)).unwrap().to_string());
    PasswordHash::new(h.unwrap_or(d)).is_ok_and(|x| argon2::Argon2::default().verify_password(p.as_bytes(), &x).is_ok()) && h.is_some()
}

fn cipher(key: &str) -> Result<ChaCha20Poly1305> { if key.len() < 16 { bail!("secret.key is missing or too short. Run `papillon configure`") } Ok(ChaCha20Poly1305::new(&Sha256::digest(key))) }
pub fn encrypt(key: &str, text: &str) -> Result<Vec<u8>> { let n = ChaCha20Poly1305::generate_nonce(&mut OsRng); let mut v = n.to_vec(); v.extend(cipher(key)?.encrypt(&n, text.as_bytes()).map_err(|_| anyhow::anyhow!("Couldn't encrypt"))?); Ok(v) }
pub fn decrypt(key: &str, b: &[u8]) -> Result<String> { if b.len() < 13 { bail!("Damaged secret") } Ok(String::from_utf8(cipher(key)?.decrypt(b[..12].into(), &b[12..]).map_err(|_| anyhow::anyhow!("Can't decrypt a stored credential. Is secret.key the same as before?"))?)?) }

#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct User { pub username: String, pub name: String, pub role: String, pub must_change: bool, pub locale: String, pub zone: String, pub zone_override: String, #[serde(skip)] pub groups: HashSet<String> }
impl User {
    pub fn admin(&self) -> bool { self.role == "admin" }
    pub fn designer(&self) -> bool { self.role != "user" }
}
pub fn load(c: &mut Conn, name: &str) -> Result<Option<User>> { load_user(&mut **c, name) }
pub fn load_user(c: &mut impl postgres::GenericClient, name: &str) -> Result<Option<User>> {
    let Some(r) = c.query_opt("select username, first_name, last_name, role, must_change or (password is not null and $2::int>0 and pp_local_password(username,idp) and password_at<=now()-make_interval(days=>$2)), locale, department, supervisor, zone, coalesce(nullif(zone,''), (select value #>> '{}' from pp_setting where key='time.zone'), 'GMT') from pp_user where lower(username)=lower($1) and active and (expires_on is null or expires_on>(now() at time zone 'UTC')::date)", &[&name,&policy().max_age])? else { return Ok(None) };
    let username: String = r.get(0);
    // Every group the person is in, directly or through nested groups
    let groups = c.query("with recursive g(id) as (
        select grp from pp_group_member where not is_group and lower(member)=lower($1)
        union select pp_rule_groups($1,$2,$3)
        union select m.grp from pp_group_member m join g on m.is_group and m.member=g.id
    ) select id from g", &[&username, &r.get::<_, String>(6), &r.get::<_, Option<String>>(7)])?.iter().map(|r| r.get(0)).collect();
    let full = format!("{} {}", r.get::<_, String>(1), r.get::<_, String>(2)).trim().to_string();
    Ok(Some(User { name: if full.is_empty() { username.clone() } else { full }, username, role: r.get(3), must_change: r.get(4), locale: r.get(5), zone: r.get(9), zone_override: r.get(8), groups }))
}

pub enum Login { Ok { token: String, csrf: String, user: User, recovery: Vec<String>, info: J }, Challenge(J), Verified, Wrong, Locked, Elsewhere(String) }
/// Checks a username and password: against Papillon's own passwords, or against the directory
/// that this person signs in with. A successful check starts a session.
#[derive(Clone, Copy)]
pub enum Purpose<'a> { Browser(&'a J), Basic, ChangePassword }
pub fn login(c: &mut Conn, name: &str, pw: &str, ip: &str, purpose: Purpose) -> Result<Login> {
    let p = policy();
    // Check the locks and count this attempt as a failure in one step, one attempt per name at a time, so
    // guesses sent in parallel can't all pass the check before any of them is recorded
    let mut t = c.transaction()?;
    t.execute("select pg_advisory_xact_lock(hashtext('papillon login ' || lower($1)))", &[&name])?;
    let locks = t.query_one("select account,address from pp_login_locks($1,$2,$3,$4)", &[&name, &ip, &p.lockout_minutes, &p.max_failures])?;
    let attempt: Option<i64> = if locks.get(0) || locks.get(1) { None } else { Some(t.query_one("insert into pp_login(username,ip,ok) values ($1,$2,false) returning id", &[&name, &ip])?.get(0)) };
    t.commit()?;
    // An attempt that ends without the password being judged wrong isn't a failure
    let forget = |c: &mut Conn| -> Result<()> { if let Some(id) = attempt { c.execute("delete from pp_login where id=$1", &[&id])?; } Ok(()) };
    if locks.get(1) {
        // Remember a blocked user's address even if they never mistyped a password there.
        // Blocked requests must not count as failures or extend the lockout.
        c.execute("insert into pp_login(username,ip,ok,blocked)
            select username,$2,false,true from pp_user where lower(username)=lower($1)
            and not exists (select 1 from pp_login where lower(username)=lower($1) and ip=$2 and blocked
                and at > now() - make_interval(mins => $3))", &[&name, &ip, &p.lockout_minutes])?;
        return Ok(Login::Locked)
    }
    if locks.get(0) { return Ok(Login::Locked) }
    #[allow(unused_mut)]
    let mut recovery = Vec::new();
    let mut local_hash = None;
    // A directory that can't answer hasn't judged the password
    let checked = match crate::sso::password(c, name, pw) { Ok(p) => p, Err(e) => { forget(c)?; return Err(e) } };
    let ok = match checked {
        crate::sso::Pass::Local => {
            let hash = c.query_opt("select password from pp_user where lower(username)=lower($1) and active and (expires_on is null or expires_on>(now() at time zone 'UTC')::date)", &[&name])?.and_then(|r| r.get::<_, Option<String>>(0));
            #[allow(unused_mut)]
            let mut valid = verify(pw, hash.as_deref());
            local_hash = hash.clone();
            #[cfg(not(target_arch = "wasm32"))]
            if valid && !matches!(purpose, Purpose::ChangePassword) {
                match crate::totp::check(c, name, hash.unwrap(), purpose, &mut recovery)? {
                    Some(Login::Wrong) => valid = false,
                    Some(challenge) => { forget(c)?; return Ok(challenge) }
                    None => (),
                }
            }
            valid
        }
        crate::sso::Pass::Checked(true) if matches!(purpose, Purpose::Browser(j) if j["enroll"] == true) =>
            { forget(c)?; return Ok(Login::Elsewhere("your directory and manage verification there".into())) }
        crate::sso::Pass::Checked(ok) => ok,
        // Not a failed attempt: the password was never checked
        crate::sso::Pass::Elsewhere(idp) => { forget(c)?; return Ok(Login::Elsewhere(idp)) }
    };
    if !ok {
        let mut t = c.transaction()?;
        t.execute("update pp_user set failed_since=failed_since+1 where lower(username)=lower($1) and active", &[&name])?;
        crate::store::audit(&mut t, name, "sign-in-failed", ip, "")?;
        t.commit()?;
        return Ok(Login::Wrong)
    }
    if matches!(purpose, Purpose::ChangePassword) {
        forget(c)?;
        return Ok(Login::Verified)
    }
    let Some(user) = load(c, name)? else { return Ok(Login::Wrong) };
    // Basic authentication never owns or evicts a browser session.
    let browser = matches!(purpose, Purpose::Browser(_));
    let (token, csrf, info) = record_login(c, &user, None, browser, local_hash.as_deref(), attempt)?;
    Ok(Login::Ok { token, csrf, user, recovery, info })
}
/// Starts a session for an identity provider, retaining its ID token for logout.
#[cfg(not(target_arch = "wasm32"))]
pub fn start(c: &mut Conn, user: &User, idp: Option<(&str, &str)>) -> Result<(String, String)> {
    let (token, csrf, _) = record_login(c, user, idp, true, None, None)?;
    Ok((token, csrf))
}
fn record_login(c: &mut Conn, user: &User, idp: Option<(&str, &str)>, browser: bool,
                checked_hash: Option<&str>, attempt: Option<i64>) -> Result<(String, String, J)> {
    let (token, csrf) = (token(), token());
    let mut t = c.transaction()?;
    // Basic callers sign in with every request: they don't wait for each other
    let row = t.query_one(&format!("select jsonb_build_object('at',last_sign_in,'failed',failed_since) from pp_user
        where username=$1 and active and (expires_on is null or expires_on>(now() at time zone 'UTC')::date)
        and ($2::text is null or password=$2) for {}", if browser { "update" } else { "key share" }), &[&user.username,&checked_hash])?;
    if let Some(id) = attempt {
        t.execute("update pp_login set ok=true where id=$1", &[&id])?;
        t.execute("delete from pp_login where lower(username)=lower($1) and not ok and id<$2", &[&user.username,&id])?;
    }
    if !browser {
        // One record an hour says the account is in use. Failed attempts stay counted for the notice the person sees in the browser
        if !t.query_one("select exists(select from pp_audit where username=$1 and action='sign-in' and target='basic' and at>now()-interval '1 hour')", &[&user.username])?.get::<_,bool>(0) {
            t.execute("update pp_user set last_sign_in=clock_timestamp() where username=$1", &[&user.username])?;
            crate::store::audit(&mut t, &user.username, "sign-in", "basic", "")?;
        }
    } else {
        t.execute("update pp_user set last_sign_in=clock_timestamp(), failed_since=0 where username=$1", &[&user.username])?;
        let p = policy();
        if p.sessions > 0 {
            t.execute("delete from pp_session where username=$1 and (expires<=now() or seen<=now()-make_interval(mins=>$2))", &[&user.username, &if user.admin() { p.admin_idle } else { p.idle }])?;
            t.execute("delete from pp_session where hash in (select hash from pp_session where username=$1 order by issued desc,hash offset $2)", &[&user.username,&(p.sessions-1)])?;
        }
        t.execute("insert into pp_session(hash,username,csrf,expires,idp,id_token,sign_in_info) values ($1,$2,$3, now() + make_interval(hours => $4),$5,$6,$7)", &[&sha(&token), &user.username, &csrf, &p.hours, &idp.map(|x| x.0), &idp.map(|x| x.1), &row.get::<_,J>(0)])?;
        crate::store::audit(&mut t, &user.username, "sign-in", "browser", "")?;
    }
    t.commit()?;
    Ok((token, csrf, row.get(0)))
}
/// Seconds until a session ends without use, and until it ends in any case.
pub fn left(c: &mut Conn, token: &str, admin: bool) -> Result<Option<(f64, f64)>> {
    let p = policy();
    Ok(c.query_opt("select extract(epoch from seen + make_interval(mins=>$2) - now())::float8, extract(epoch from expires - now())::float8 from pp_session where hash=$1", &[&sha(token), &if admin { p.admin_idle } else { p.idle }])?.map(|r| (r.get(0), r.get(1))))
}
/// The person a session belongs to, unless it has expired or sat unused too long. An `idle` request comes from the page, not from the person, and doesn't count as use.
pub fn session(c: &mut Conn, token: &str, idle: bool) -> Result<Option<(User, String)>> {
    let p = policy();
    let Some(r) = c.query_opt("select s.username, s.csrf, s.seen < now() - interval '30 seconds' from pp_session s join pp_user u on lower(u.username)=lower(s.username) where s.hash=$1 and s.expires > now() and not (u.otp is null and u.password is not null and exists (select from pp_setting where key='two-step' and value ? u.role)) and s.seen > now() - make_interval(mins => case when u.role='admin' then $2::int else $3::int end)", &[&sha(token), &p.admin_idle, &p.idle])? else { return Ok(None) };
    if !idle && r.get(2) { c.execute("update pp_session set seen=now() where hash=$1", &[&sha(token)])?; }
    let csrf: String = r.get(1);
    Ok(load(c, r.get(0))?.map(|u| (u, csrf)))
}
pub fn api_key(c: &mut Conn, key: &str) -> Result<Option<User>> {
    let Some(r) = c.query_opt("update pp_api_key set last_used=now() where hash=$1 and (expires is null or expires > now()) returning username", &[&sha(key)])? else { return Ok(None) };
    let name: String = r.get(0);
    // Using a key is activity, so account.inactive-days doesn't turn off service accounts. At most one write a day
    c.execute("update pp_user set last_sign_in=now() where username=$1 and (last_sign_in is null or last_sign_in < now()-interval '1 day')", &[&name])?;
    // A key isn't a password: an expired password the service never uses mustn't stop its key. A change an administrator demanded still does
    Ok(load(c, &name)?.map(|mut u| { if u.must_change { u.must_change = c.query_one("select must_change from pp_user where username=$1", &[&u.username]).map(|r| r.get(0)).unwrap_or(true) } u }))
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Level { None, Viewer, Editor, Admin }

/// What a person may do with an object. Being denied always wins; otherwise the
/// highest role counts, and inherited roles come from the parent folder.
pub fn level(reg: &Registry, u: &User, o: &Obj) -> Level {
    if u.admin() { return Level::Admin }
    let mut best = Level::None;
    let mut cur = Some(o.clone());
    for _ in 0..50 {
        let Some(x) = cur else { break };
        let roles = &x.data["roles"];
        let Some(m) = roles.as_object().filter(|m| !m.is_empty()) else { break };
        let mut inherit = false;
        for (name, r) in m {
            let has = |k: &str, f: &dyn Fn(&str) -> bool| r[k].as_array().is_some_and(|a| a.iter().filter_map(|v| v.as_str()).any(f));
            let hit = r["all"] == J::Bool(true) || has("users", &|x| x.eq_ignore_ascii_case(&u.username)) || has("groups", &|x| u.groups.contains(x));
            let n = name.to_lowercase();
            inherit |= r["inherit"] == J::Bool(true);
            if !hit { continue }
            if n.starts_with("deny") || n == "explicit_nonmember" { return Level::None }
            best = best.max(if n.contains("admin") { Level::Admin } else if n.contains("editor") || n.contains("author") { Level::Editor } else { Level::Viewer });
        }
        if !inherit { break }
        cur = x.parent.as_ref().and_then(|p| reg.get(p));
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn secrets_round_trip_and_need_the_same_key() { let b = encrypt("a key that is long", "hunter2").unwrap(); assert_eq!(decrypt("a key that is long", &b).unwrap(), "hunter2"); assert!(decrypt("another key entirely", &b).is_err()); assert!(encrypt("short", "x").is_err()); }
    #[test] fn character_classes() {
        assert_eq!(classes("Ab1!"),4);
        assert_eq!(classes("aaa   "),1);
        assert_eq!(classes("Éé0"),3);
    }
    #[test] fn passwords() { let h = hash_password("lee", "long enough pw").unwrap(); assert!(verify("long enough pw", Some(&h))); assert!(!verify("wrong", Some(&h))); assert!(!verify("no such person here", None)); assert!(hash_password("lee", "short").is_err()); }
    #[test] fn weak_passwords() {
        assert!(hash_password("Nora", "hi-NORA-2026!!").unwrap_err().to_string().contains("username"));
        for p in ["Password123!", "1234567890", "  QWERTYuiop "] {
            assert!(hash_password("lee", p).unwrap_err().to_string().contains("common"));
        }
    }
    #[test] fn roles_inherit_and_deny_wins() {
        let o = |u: &str, p: Option<&str>, r: J| crate::store::ObjInner::test(u, "rule", p, serde_json::json!({ "roles": r }));
        let reg = Registry::test(vec![o("f", None, serde_json::json!({ "authors": { "groups": ["g"] } })), o("a", Some("f"), serde_json::json!({ "readers": { "inherit": true } })), o("b", Some("f"), serde_json::json!({ "readers": { "inherit": true }, "denyReaders": { "users": ["ana"] } })), o("c", Some("f"), serde_json::json!({ "site_viewer": { "users": ["Ana"] } })), o("d", Some("f"), serde_json::json!({ "readers": {} }))]);
        let u = User { username: "ana".into(), name: String::new(), role: "user".into(), must_change: false, locale: String::new(), zone: "GMT".into(), zone_override: String::new(), groups: ["g".to_string()].into() };
        let l = |x: &str| level(&reg, &u, &reg.get(x).unwrap());
        assert_eq!((l("a"), l("b"), l("c"), l("d")), (Level::Editor, Level::None, Level::Viewer, Level::None));
    }
}

/// The current password and the ones before it, newest first.
fn old_hashes(t: &mut impl postgres::GenericClient, name: &str, history: i64) -> Result<Vec<String>> {
    if history<=0 { return Ok(vec![]) }
    Ok(t.query("select hash from (select password as hash,9223372036854775807 as id from pp_user where lower(username)=lower($1) and password is not null
        union all (select h.hash,h.id from pp_password_history h join pp_user u using(username) where lower(u.username)=lower($1) order by h.id desc limit $2)) x
        order by id desc", &[&name,&(history-1)])?.iter().map(|r| r.get(0)).collect())
}
fn reused(t: &mut impl postgres::GenericClient, name: &str, new: &str, history: i64) -> Result<(bool,Vec<String>)> {
    let hashes = old_hashes(t,name,history)?;
    Ok((hashes.iter().any(|h| verify(new,Some(h))),hashes))
}

/// Serialize reuse checks with resets. The current password counts as one entry.
pub fn replace_password(t: &mut impl postgres::GenericClient, name: &str, new: &str, old: Option<&str>, temporary: bool) -> Result<()> {
    let p = policy();
    // Each comparison takes tens of milliseconds, and signing in needs this person's row. So compare with the
    // old passwords before locking it, and again only if one was added meanwhile.
    let checked = reused(t,name,new,p.history)?;
    let Some(r) = t.query_opt("select username,password,must_change,password_at>now()-make_interval(days=>$2)
        from pp_user where lower(username)=lower($1) for update", &[&name,&p.min_age])? else { bail!("There is no user named {name}") };
    let user: String = r.get(0);
    let current: Option<String> = r.get(1);
    if let Some(old) = old {
        if !verify(old,current.as_deref()) { bail!("The current password isn't right") }
        if p.min_age>0 && !r.get::<_,bool>(2) && r.get::<_,bool>(3) { bail!("Wait at least {} days between password changes",p.min_age) }
    }
    let hash = hash_password(&user,new)?;
    if p.history>0 {
        let again = if checked.1==old_hashes(t,&user,p.history)? { checked.0 } else { reused(t,&user,new,p.history)?.0 };
        if again { bail!("Choose a password outside your last {} passwords",p.history) }
        if let Some(h) = current {
            t.execute("insert into pp_password_history(username,hash) values ($1,$2)", &[&user,&h])?;
        }
    }
    t.execute("delete from pp_password_history where id in (select id from pp_password_history where username=$1 order by id desc offset $2)", &[&user,&(p.history-1).max(0)])?;
    t.execute("update pp_user set password=$2,password_at=clock_timestamp(),must_change=$3 where username=$1", &[&user,&hash,&temporary])?;
    Ok(())
}
