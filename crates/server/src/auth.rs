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
pub fn hash_password(p: &str) -> Result<String> {
    if p.chars().count() < 10 { bail!("Use a password with at least 10 characters") }
    Ok(argon2::Argon2::default().hash_password(p.as_bytes(), &SaltString::generate(&mut OsRng)).map_err(|e| anyhow::anyhow!("{e}"))?.to_string())
}
fn verify(p: &str, h: Option<&str>) -> bool {
    // Do the same work for unknown users, so timing doesn't reveal who exists
    static DUMMY: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    let d = DUMMY.get_or_init(|| hash_password("no such person here").unwrap());
    PasswordHash::new(h.unwrap_or(d)).is_ok_and(|x| argon2::Argon2::default().verify_password(p.as_bytes(), &x).is_ok()) && h.is_some()
}

fn cipher(key: &str) -> Result<ChaCha20Poly1305> { if key.len() < 16 { bail!("secret.key is missing or too short. Run `papillon configure`") } Ok(ChaCha20Poly1305::new(&Sha256::digest(key))) }
pub fn encrypt(key: &str, text: &str) -> Result<Vec<u8>> { let n = ChaCha20Poly1305::generate_nonce(&mut OsRng); let mut v = n.to_vec(); v.extend(cipher(key)?.encrypt(&n, text.as_bytes()).map_err(|_| anyhow::anyhow!("Couldn't encrypt"))?); Ok(v) }
pub fn decrypt(key: &str, b: &[u8]) -> Result<String> { if b.len() < 13 { bail!("Damaged secret") } Ok(String::from_utf8(cipher(key)?.decrypt(b[..12].into(), &b[12..]).map_err(|_| anyhow::anyhow!("Can't decrypt a stored credential. Is secret.key the same as before?"))?)?) }

#[derive(Clone, Debug, serde::Serialize)]
pub struct User { pub username: String, pub name: String, pub role: String, pub must_change: bool, #[serde(skip)] pub groups: HashSet<String> }
impl User {
    pub fn admin(&self) -> bool { self.role == "admin" }
    pub fn designer(&self) -> bool { self.role != "user" }
}
pub fn load(c: &mut Conn, name: &str) -> Result<Option<User>> {
    let Some(r) = c.query_opt("select username, first_name, last_name, role, must_change from pp_user where lower(username)=lower($1) and active", &[&name])? else { return Ok(None) };
    let username: String = r.get(0);
    // Every group the person is in, directly or through nested groups
    let groups = c.query("with recursive g(id) as (select grp from pp_group_member where not is_group and lower(member)=lower($1) union select m.grp from pp_group_member m join g on m.is_group and m.member=g.id) select id from g", &[&username])?.iter().map(|r| r.get(0)).collect();
    let full = format!("{} {}", r.get::<_, String>(1), r.get::<_, String>(2)).trim().to_string();
    Ok(Some(User { name: if full.is_empty() { username.clone() } else { full }, username, role: r.get(3), must_change: r.get(4), groups }))
}

pub enum Login { Ok { token: String, csrf: String, user: User }, Wrong, Locked }
pub fn login(c: &mut Conn, name: &str, pw: &str, ip: &str, hours: u64) -> Result<Login> {
    let fails: i64 = c.query_one("select count(*) from pp_login where not ok and at > now() - interval '15 minutes' and (lower(username)=lower($1) or (ip=$2 and $2 <> ''))", &[&name, &ip])?.get(0);
    let mine: i64 = c.query_one("select count(*) from pp_login where not ok and at > now() - interval '15 minutes' and lower(username)=lower($1)", &[&name])?.get(0);
    if mine >= 5 || fails >= 50 { return Ok(Login::Locked) }
    let row = c.query_opt("select password from pp_user where lower(username)=lower($1) and active", &[&name])?;
    let ok = verify(pw, row.as_ref().and_then(|r| r.get::<_, Option<String>>(0)).as_deref());
    c.execute("insert into pp_login(username,ip,ok) values ($1,$2,$3)", &[&name, &ip, &ok])?;
    if !ok { return Ok(Login::Wrong) }
    c.execute("delete from pp_login where lower(username)=lower($1) and not ok", &[&name])?;
    let user = load(c, name)?.expect("just checked");
    let (token, csrf) = (token(), token());
    c.execute("insert into pp_session values ($1,$2,$3, now() + make_interval(hours => $4))", &[&sha(&token), &user.username, &csrf, &(hours as i32)])?;
    Ok(Login::Ok { token, csrf, user })
}
pub fn session(c: &mut Conn, token: &str) -> Result<Option<(User, String)>> {
    let Some(r) = c.query_opt("select username, csrf from pp_session where hash=$1 and expires > now()", &[&sha(token)])? else { return Ok(None) };
    let csrf: String = r.get(1);
    Ok(load(c, r.get(0))?.map(|u| (u, csrf)))
}
pub fn api_key(c: &mut Conn, key: &str) -> Result<Option<User>> {
    let Some(r) = c.query_opt("update pp_api_key set last_used=now() where hash=$1 returning username", &[&sha(key)])? else { return Ok(None) };
    load(c, r.get(0))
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
    #[test] fn passwords() { let h = hash_password("long enough pw").unwrap(); assert!(verify("long enough pw", Some(&h))); assert!(!verify("wrong", Some(&h))); assert!(!verify("no such person here", None)); assert!(hash_password("short").is_err()); }
    #[test] fn roles_inherit_and_deny_wins() {
        let o = |u: &str, p: Option<&str>, r: J| crate::store::ObjInner::test(u, "rule", p, serde_json::json!({ "roles": r }));
        let reg = Registry::test(vec![o("f", None, serde_json::json!({ "authors": { "groups": ["g"] } })), o("a", Some("f"), serde_json::json!({ "readers": { "inherit": true } })), o("b", Some("f"), serde_json::json!({ "readers": { "inherit": true }, "denyReaders": { "users": ["ana"] } })), o("c", Some("f"), serde_json::json!({ "site_viewer": { "users": ["Ana"] } })), o("d", Some("f"), serde_json::json!({ "readers": {} }))]);
        let u = User { username: "ana".into(), name: String::new(), role: "user".into(), must_change: false, groups: ["g".to_string()].into() };
        let l = |x: &str| level(&reg, &u, &reg.get(x).unwrap());
        assert_eq!((l("a"), l("b"), l("c"), l("d")), (Level::Editor, Level::None, Level::Viewer, Level::None));
    }
}
