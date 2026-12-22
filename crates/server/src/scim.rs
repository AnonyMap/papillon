//! SCIM 2.0 provisioning (RFC 7643, 7644), so an identity provider such as Entra ID or Okta can
//! create, update and turn off accounts, and keep group membership in step.
//!
//! It answers at `/suite/scim/v2`, to a bearer token made in the admin console. A token can only
//! provision: it can't sign in, build or administer. Accounts it makes are users; roles come from
//! single sign-on or the admin console. Accounts are turned off, never deleted, so the audit trail
//! stays. The last active administrator can't be turned off this way.
use crate::db::Conn;
use crate::http::{Req, Resp};
use crate::App;
use anyhow::Result;
use serde_json::{json, Value as J};

const USER: &str = "urn:ietf:params:scim:schemas:core:2.0:User";
const GROUP: &str = "urn:ietf:params:scim:schemas:core:2.0:Group";
const LIST: &str = "urn:ietf:params:scim:api:messages:2.0:ListResponse";
const ERROR: &str = "urn:ietf:params:scim:api:messages:2.0:Error";
/// Department and manager, which group membership rules can use.
const ENT: &str = "urn:ietf:params:scim:schemas:extension:enterprise:2.0:User";
const PATCH: &str = "urn:ietf:params:scim:api:messages:2.0:PatchOp";

struct Fail(u16, String, Option<&'static str>);
type R<T> = std::result::Result<T, Fail>;
fn fail<T>(code: u16, m: impl Into<String>) -> R<T> { Err(Fail(code, m.into(), None)) }
fn bad<T>(kind: &'static str, m: impl Into<String>) -> R<T> { Err(Fail(400, m.into(), Some(kind))) }
impl From<anyhow::Error> for Fail { fn from(e: anyhow::Error) -> Self { Fail(500, format!("{e:#}"), None) } }
impl From<postgres::Error> for Fail { fn from(e: postgres::Error) -> Self { Fail(500, e.to_string(), None) } }

fn out(code: u16, j: J) -> Resp { Resp::bytes("application/scim+json", j.to_string().into_bytes()).code(code) }

pub fn route(app: &App, r: &Req, seg: &[&str]) -> Result<Resp> {
    Ok(match serve(app, r, seg) {
        Ok(x) => x,
        Err(Fail(code, m, kind)) => {
            if code >= 500 { app.log.error(&format!("SCIM: {m}")) }
            let detail = if code >= 500 { "Papillon couldn't do that. The server log has the details".to_string() } else { m };
            let mut j = json!({ "schemas": [ERROR], "status": code.to_string(), "detail": detail });
            if let Some(k) = kind { j["scimType"] = json!(k) }
            out(code, j)
        }
    })
}

/// The token's name, for the audit log.
fn who(c: &mut Conn, r: &Req) -> R<String> {
    let t = r.header("authorization");
    let Some(t) = t.strip_prefix("Bearer ").or_else(|| t.strip_prefix("bearer ")).map(str::trim).filter(|t| !t.is_empty()) else { return fail(401, "Send the SCIM token as a bearer token") };
    match c.query_opt("update pp_scim_token set used_at=now() where hash=$1 returning name", &[&crate::auth::sha(t)])? {
        Some(x) => Ok(format!("scim:{}", x.get::<_, String>(0))),
        None => fail(401, "This SCIM token isn't valid. Make a new one in the admin console, under Sign-in"),
    }
}

/// Whether the request has a token that is good now.
pub(crate) fn signed(app: &App, r: &Req) -> anyhow::Result<bool> {
    match who(&mut app.pool.get()?, r) { Ok(_) => Ok(true), Err(Fail(401, ..)) => Ok(false), Err(e) => anyhow::bail!("{}", e.1) }
}
fn serve(app: &App, r: &Req, seg: &[&str]) -> R<Resp> {
    let mut c = app.pool.get().map_err(|e| Fail(503, e.to_string(), None))?;
    let by = who(&mut c, r)?;
    let base = format!("{}/suite/scim/v2", r.base(app));
    let body = || -> R<J> { if r.body.len() > 1 << 20 { return fail(413, "This request is too large") } serde_json::from_slice(&r.body).or_else(|_| bad("invalidSyntax", "The body isn't JSON")) };
    use ::http::Method as M;
    match (&r.method, seg) {
        (&M::GET, ["ServiceProviderConfig"]) => Ok(out(200, json!({ "schemas": ["urn:ietf:params:scim:schemas:core:2.0:ServiceProviderConfig"],
            "patch": { "supported": true }, "bulk": { "supported": false, "maxOperations": 0, "maxPayloadSize": 0 }, "filter": { "supported": true, "maxResults": 200 },
            "changePassword": { "supported": false }, "sort": { "supported": false }, "etag": { "supported": false },
            "authenticationSchemes": [{ "type": "oauthbearertoken", "name": "Bearer token", "description": "A token made in Papillon's admin console", "primary": true }] }))),
        (&M::GET, ["ResourceTypes"]) => Ok(out(200, json!({ "schemas": [LIST], "totalResults": 2, "Resources": [
            { "schemas": ["urn:ietf:params:scim:schemas:core:2.0:ResourceType"], "id": "User", "name": "User", "endpoint": "/Users", "schema": USER, "schemaExtensions": [{ "schema": ENT, "required": false }] },
            { "schemas": ["urn:ietf:params:scim:schemas:core:2.0:ResourceType"], "id": "Group", "name": "Group", "endpoint": "/Groups", "schema": GROUP }] }))),
        (&M::GET, ["Schemas"]) => Ok(out(200, json!({ "schemas": [LIST], "totalResults": 3, "Resources": [{ "id": USER, "name": "User" }, { "id": GROUP, "name": "Group" }, { "id": ENT, "name": "EnterpriseUser" }] }))),

        (&M::GET, ["Users"]) => {
            let (start, count) = paging(r);
            let f = filter(r, &["username", "id", "emails.value", "externalid"])?;
            let rows = match &f {
                Some((k, v)) if k == "externalid" => { let _ = v; vec![] }
                Some((k, v)) if k == "emails.value" => c.query("select username from pp_user where lower(email)=lower($1) order by username", &[v])?,
                Some((_, v)) => c.query("select username from pp_user where lower(username)=lower($1)", &[v])?,
                None => c.query("select username from pp_user order by username", &[])?,
            };
            let names: Vec<String> = rows.iter().map(|x| x.get(0)).collect();
            let mut res = vec![];
            for n in names.iter().skip(start - 1).take(count) { if let Some(u) = user(&mut c, n, &base)? { res.push(u) } }
            Ok(list(names.len(), start, res))
        }
        (&M::GET, ["Users", id]) => user(&mut c, id, &base)?.map(|u| out(200, u)).ok_or(Fail(404, format!("There's no user {id}"), None)),
        (&M::POST, ["Users"]) => {
            let j = body()?;
            let name = j["userName"].as_str().unwrap_or("").trim().to_string();
            if name.is_empty() || name.len() > 100 || !name.chars().all(|ch| ch.is_alphanumeric() || "._-@+".contains(ch)) { return bad("invalidValue", "userName must be up to 100 letters, numbers and . _ - @ +") }
            if c.query_opt("select 1 from pp_user where lower(username)=lower($1)", &[&name])?.is_some() { return Err(Fail(409, format!("There's already a user {name}"), Some("uniqueness"))) }
            let (first, last, email) = (s(&j["name"]["givenName"]), s(&j["name"]["familyName"]), email_of(&j));
            let mut t = c.transaction()?;
            // No password: they sign in through the identity provider
            t.execute("insert into pp_user(username,first_name,last_name,email,role,active) values ($1,$2,$3,$4,'user',$5)", &[&name, &first, &last, &email, &(j["active"].is_null() || truthy(&j["active"]))])?;
            t.execute("insert into pp_group_member values ('SYSTEM_GROUP_ROLE_APPLICATION_USERS',$1,false) on conflict do nothing", &[&name])?;
            enterprise(&mut t, &name, &j[ENT])?;
            crate::store::audit(&mut t, &by, "user-create", &name, "provisioned")?;
            t.commit()?;
            Ok(out(201, user(&mut c, &name, &base)?.unwrap_or_default()))
        }
        (&M::PUT, ["Users", id]) => {
            let j = body()?;
            let name = exists(&mut c, id)?;
            if j["userName"].as_str().is_some_and(|u| !u.eq_ignore_ascii_case(&name)) { return bad("mutability", "Papillon usernames can't change") }
            let mut t = c.transaction()?;
            let before = details(&mut t, &name)?;
            if plain(&mut t, &name)? {
                t.execute("update pp_user set first_name=$2, last_name=$3, email=$4 where username=$1", &[&name, &s(&j["name"]["givenName"]), &s(&j["name"]["familyName"]), &email_of(&j)])?;
                // Providers that don't map the extension leave it out: what an administrator set stays
                if j[ENT].is_object() { enterprise(&mut t, &name, &j[ENT])?; }
            }
            // A change that doesn't mention the status leaves it: it must not turn a disabled account back on
            let on = if j["active"].is_null() { t.query_one("select active from pp_user where username=$1", &[&name])?.get(0) } else { truthy(&j["active"]) };
            if !j["active"].is_null() { set_active(&mut t, &name, on, &by)?; }
            changed(&mut t, &by, &name, on, &before)?;
            t.commit()?;
            Ok(out(200, user(&mut c, &name, &base)?.unwrap_or_default()))
        }
        (&M::PATCH, ["Users", id]) => {
            let j = body()?;
            let name = exists(&mut c, id)?;
            let mut t = c.transaction()?;
            let before = details(&mut t, &name)?;
            let mut on = true;
            for op in ops(&j)? {
                let (kind, path, v) = op;
                if kind == "remove" {
                    // Only the department and manager can be removed: the other attributes are required
                    let p = path.as_deref().unwrap_or("").to_lowercase();
                    if !plain(&mut t, &name)? { continue }
                    let ent = ENT.to_lowercase();
                    if p == format!("{ent}:department") { t.execute("update pp_user set department='' where username=$1", &[&name])?; }
                    if p == format!("{ent}:manager") || p == format!("{ent}:manager.value") { t.execute("update pp_user set supervisor=null where username=$1", &[&name])?; }
                    continue
                }
                // With no path, the value holds the attributes to change
                let pairs: Vec<(String, J)> = match path { Some(p) => vec![(p, v)], None => v.as_object().map(|m| m.iter().map(|(k, v)| (k.clone(), v.clone())).collect()).unwrap_or_default() };
                let ok = plain(&mut t, &name)?;
                for (p, v) in pairs {
                    let p = p.to_lowercase();
                    // Designers' and administrators' details are kept in Papillon; provisioning can only turn them off
                    if !ok && p != "active" { continue }
                    match p.as_str() {
                        "active" => { on = truthy(&v); set_active(&mut t, &name, on, &by)? }
                        "name.givenname" => { t.execute("update pp_user set first_name=$2 where username=$1", &[&name, &s(&v)])?; }
                        "name.familyname" => { t.execute("update pp_user set last_name=$2 where username=$1", &[&name, &s(&v)])?; }
                        "name" => { t.execute("update pp_user set first_name=coalesce(nullif($2,''),first_name), last_name=coalesce(nullif($3,''),last_name) where username=$1", &[&name, &s(&v["givenName"]), &s(&v["familyName"])])?; }
                        p if p.starts_with("emails") => { let e = if v.is_array() { email_of(&json!({ "emails": v })) } else { s(&v) }; if !e.is_empty() { t.execute("update pp_user set email=$2 where username=$1", &[&name, &e])?; } }
                        "username" => if !s(&v).eq_ignore_ascii_case(&name) { return bad("mutability", "Papillon usernames can't change") },
                        p if p == ENT.to_lowercase() => enterprise(&mut t, &name, &v)?,
                        p if p.strip_prefix(&ENT.to_lowercase()).is_some_and(|x| x == ":department") => enterprise(&mut t, &name, &json!({ "department": v }))?,
                        p if p.strip_prefix(&ENT.to_lowercase()).is_some_and(|x| x == ":manager" || x == ":manager.value") => enterprise(&mut t, &name, &json!({ "manager": v }))?,
                        // Display names, titles and the like aren't kept
                        _ => {}
                    }
                }
            }
            changed(&mut t, &by, &name, on, &before)?;
            t.commit()?;
            Ok(out(200, user(&mut c, &name, &base)?.unwrap_or_default()))
        }
        (&M::DELETE, ["Users", id]) => {
            // Turned off, not deleted: their work and the audit trail keep their name
            let name = exists(&mut c, id)?;
            let mut t = c.transaction()?;
            set_active(&mut t, &name, false, &by)?;
            t.commit()?;
            Ok(Resp::text("").code(204))
        }

        (&M::GET, ["Groups"]) => {
            let (start, count) = paging(r);
            let f = filter(r, &["displayname", "id", "externalid"])?;
            let all = groups(&mut c)?;
            let l: Vec<&(String, String)> = all.iter().filter(|(u, n)| match &f { Some((k, v)) if k == "displayname" => n.eq_ignore_ascii_case(v), Some((k, v)) if k == "id" => u == v, Some(_) => false, None => true }).collect();
            let wants_members = !r.q("excludedAttributes").unwrap_or_default().to_lowercase().contains("members");
            let mut res = vec![];
            for (u, n) in l.iter().skip(start - 1).take(count) { res.push(group(&mut c, u, n, &base, wants_members)?) }
            Ok(list(l.len(), start, res))
        }
        (&M::GET, ["Groups", id]) => { let (u, n) = find_group(&mut c, id)?; Ok(out(200, group(&mut c, &u, &n, &base, true)?)) }
        (&M::POST, ["Groups"]) => {
            let j = body()?;
            let n = s(&j["displayName"]);
            if n.is_empty() { return bad("invalidValue", "A group needs a displayName") }
            if groups(&mut c)?.iter().any(|(_, x)| x.eq_ignore_ascii_case(&n)) { return Err(Fail(409, format!("There's already a group {n}"), Some("uniqueness"))) }
            // A member who isn't here yet refuses the request before there is a group
            known(&mut *c, &j["members"])?;
            drop(c);
            // Groups are design objects, so they're made the way Designer makes them
            let system = crate::auth::User { username: by.clone(), name: "Provisioning".into(), role: "admin".into(), must_change: false, locale: String::new(), zone: "GMT".into(), zone_override: String::new(), groups: Default::default() };
            let u = crate::http::tx(app, &system, |h| crate::studio::create(h, &json!({ "kind": "group", "name": n, "description": "Made by provisioning" })))?;
            let mut c = app.pool.get().map_err(|e| Fail(503, e.to_string(), None))?;
            let mut t = c.transaction()?;
            members(&mut t, &u, &j["members"], Change::Add)?;
            crate::store::audit(&mut t, &by, "group-create", &u, &n)?;
            t.commit()?;
            Ok(out(201, group(&mut c, &u, &n, &base, true)?))
        }
        (&M::PUT, ["Groups", id]) => {
            let j = body()?;
            let (u, n) = find_group(&mut c, id)?;
            if j["displayName"].as_str().is_some_and(|x| !x.eq_ignore_ascii_case(&n)) { return bad("mutability", "Rename groups in Papillon's group editor, where applications use them") }
            let mut t = c.transaction()?;
            members(&mut t, &u, &j["members"], Change::Replace)?;
            crate::store::audit(&mut t, &by, "group-members", &u, &n)?;
            t.commit()?;
            Ok(out(200, group(&mut c, &u, &n, &base, true)?))
        }
        (&M::PATCH, ["Groups", id]) => {
            let j = body()?;
            let (u, n) = find_group(&mut c, id)?;
            let mut t = c.transaction()?;
            for (kind, path, v) in ops(&j)? {
                let p = path.clone().unwrap_or_default().to_lowercase();
                // members[value eq "kim"] names one member in the path
                let one = p.strip_prefix("members[value eq ").map(|x| x.trim_end_matches(']').trim().trim_matches('"').to_string());
                match (kind.as_str(), p.as_str()) {
                    ("remove", _) if one.is_some() => { let m = one.unwrap(); t.execute("delete from pp_group_member where grp=$1 and lower(member)=lower($2) and not is_group", &[&u, &m])?; }
                    ("add", "members") => members(&mut t, &u, &v, Change::Add)?,
                    ("remove", "members") => if v.is_null() { members(&mut t, &u, &json!([]), Change::Replace)? } else { members(&mut t, &u, &v, Change::Remove)? },
                    ("replace", "members") => members(&mut t, &u, &v, Change::Replace)?,
                    ("replace", "displayname") => if !s(&v).eq_ignore_ascii_case(&n) { return bad("mutability", "Rename groups in Papillon's group editor, where applications use them") },
                    ("add" | "replace", "") => {
                        if let Some(m) = v.get("members") { members(&mut t, &u, m, if kind == "add" { Change::Add } else { Change::Replace })? }
                        if v.get("displayName").is_some_and(|d| !s(d).eq_ignore_ascii_case(&n)) { return bad("mutability", "Rename groups in Papillon's group editor, where applications use them") }
                    }
                    _ => {}
                }
            }
            crate::store::audit(&mut t, &by, "group-members", &u, &n)?;
            t.commit()?;
            Ok(out(200, group(&mut c, &u, &n, &base, true)?))
        }
        (&M::DELETE, ["Groups", _]) => fail(405, "Groups belong to applications, so Papillon doesn't delete them through provisioning. Remove their members instead"),
        _ => fail(404, "Papillon doesn't offer this SCIM endpoint"),
    }
}

fn s(v: &J) -> String { v.as_str().unwrap_or("").trim().to_string() }
fn truthy(v: &J) -> bool { match v { J::Bool(b) => *b, J::String(x) => x.eq_ignore_ascii_case("true"), _ => false } }
fn email_of(j: &J) -> String {
    let l = j["emails"].as_array().cloned().unwrap_or_default();
    l.iter().find(|e| e["primary"] == true).or_else(|| l.first()).map(|e| s(&e["value"])).unwrap_or_default()
}
fn paging(r: &Req) -> (usize, usize) {
    let n = |k: &str, d: usize| r.q(k).and_then(|x| x.parse::<usize>().ok()).unwrap_or(d);
    (n("startIndex", 1).max(1), n("count", 100).min(200))
}
/// The one kind of filter identity providers send: `attribute eq "value"`.
fn filter(r: &Req, allowed: &[&str]) -> R<Option<(String, String)>> {
    let Some(f) = r.q("filter").filter(|f| !f.trim().is_empty()) else { return Ok(None) };
    let mut it = f.trim().splitn(3, ' ');
    let (a, op, v) = (it.next().unwrap_or("").to_lowercase(), it.next().unwrap_or("").to_lowercase(), it.next().unwrap_or("").trim());
    if op != "eq" || !allowed.contains(&a.as_str()) || !(v.starts_with('"') && v.ends_with('"') && v.len() >= 2) { return bad("invalidFilter", format!("Papillon understands filters like {} eq \"value\"", allowed[0])) }
    Ok(Some((a, v[1..v.len() - 1].replace("\\\"", "\""))))
}
fn ops(j: &J) -> R<Vec<(String, Option<String>, J)>> {
    if !j["schemas"].as_array().is_some_and(|a| a.iter().any(|x| x == PATCH)) { return bad("invalidSyntax", "A PATCH needs the PatchOp schema") }
    let l = j["Operations"].as_array().ok_or(Fail(400, "A PATCH needs Operations".into(), Some("invalidSyntax")))?;
    if l.len() > 5000 { return Err(Fail(413, "A PATCH can have at most 5,000 operations. Send the rest in another one".into(), Some("tooMany"))) }
    l.iter().map(|o| {
        let k = s(&o["op"]).to_lowercase();
        if !matches!(k.as_str(), "add" | "replace" | "remove") { return bad("invalidSyntax", format!("Unknown operation {k}")) }
        Ok((k, o["path"].as_str().map(|p| p.trim().to_string()).filter(|p| !p.is_empty()), o["value"].clone()))
    }).collect()
}
fn list(total: usize, start: usize, res: Vec<J>) -> Resp { out(200, json!({ "schemas": [LIST], "totalResults": total, "startIndex": start, "itemsPerPage": res.len(), "Resources": res })) }

/// Sets the enterprise extension's department and manager when they are in `e`. The manager becomes the
/// supervisor; one who isn't provisioned yet or is turned off, the person themselves, or one that would make a
/// loop leaves it empty.
fn enterprise(t: &mut postgres::Transaction, name: &str, e: &J) -> R<()> {
    if let Some(d) = e.get("department") {
        let d = s(d);
        if d.chars().count() > 200 { return bad("invalidValue", "department must be up to 200 characters") }
        t.execute("update pp_user set department=$2 where username=$1", &[&name, &d.trim()])?;
    }
    if let Some(m) = e.get("manager") {
        let m = if m.is_object() { s(&m["value"]) } else { s(m) };
        // As in the admin console: an active account, and no loop in the organisation chart
        let sup: Option<String> = if m.is_empty() || m.eq_ignore_ascii_case(name) { None } else {
            t.query_opt("select username from pp_user u where lower(username)=lower($1) and active and not exists (
                with recursive chain as (select username, supervisor from pp_user where username=u.username union select p.username, p.supervisor from pp_user p join chain c on p.username=c.supervisor)
                select 1 from chain where username=$2)", &[&m, &name])?.map(|r| r.get(0)) };
        t.execute("update pp_user set supervisor=$2 where username=$1", &[&name, &sup])?;
    }
    Ok(())
}
fn exists(c: &mut Conn, id: &str) -> R<String> {
    c.query_opt("select username from pp_user where lower(username)=lower($1)", &[&id])?.map(|r| r.get(0)).ok_or(Fail(404, format!("There's no user {id}"), None))
}
/// Whether provisioning may change this account's details: users only.
fn plain(t: &mut postgres::Transaction, name: &str) -> R<bool> { Ok(t.query_one("select role from pp_user where username=$1", &[&name])?.get::<_, String>(0) == "user") }
/// Turning someone off goes ahead even when audit records can't be written, with edits sent along with it:
/// providers often send the whole user when they turn it off.
const DETAILS: [&str; 6] = ["first name", "last name", "email", "department", "manager", "active"];
fn details(t: &mut postgres::Transaction, name: &str) -> R<Vec<String>> {
    let r = t.query_one("select first_name,last_name,email,department,coalesce(supervisor,''),active::text from pp_user where username=$1", &[&name])?;
    Ok((0..DETAILS.len()).map(|i| r.get(i)).collect())
}
/// Personal details are named, not copied, like an administrator's edit.
fn changed(t: &mut postgres::Transaction, by: &str, name: &str, on: bool, before: &[String]) -> R<()> {
    let after = details(t, name)?;
    let names: Vec<&str> = DETAILS.iter().zip(before.iter().zip(&after)).filter(|(_, (a, b))| a != b).map(|(n, _)| *n).collect();
    let detail = if names.is_empty() { "provisioned, no changes".to_string() } else { format!("provisioned: {}", names.join(", ")) };
    if on { crate::store::audit(t, by, "user-change", name, &detail)? }
    else { crate::store::audit_or_alarm(t, by, "user-change", name, &detail)? }
    Ok(())
}
fn set_active(t: &mut postgres::Transaction, name: &str, on: bool, by: &str) -> R<()> {
    let admin: bool = t.query_one("select role='admin' from pp_user where username=$1", &[&name])?.get(0);
    // Administrator changes take turns, then read the account again under that lock
    if admin { t.execute("select pg_advisory_xact_lock(7271003)", &[])?; }
    let r = t.query_one("select active, role from pp_user where username=$1 for update", &[&name])?;
    let (was, role): (bool, String) = (r.get(0), r.get(1));
    if was == on { return Ok(()) }
    if on && role != "user" { return fail(403, format!("{name} is a {role}, so only an administrator can turn the account back on")) }
    if !on && role == "admin" {
        let others: i64 = t.query_one("select count(*) from pp_user where role='admin' and active and expires_on is null and username<>$1", &[&name])?.get(0);
        if others == 0 { return fail(409, format!("{name} may be the last active administrator without an expiry date, so provisioning can't turn them off")) }
    }
    t.execute("update pp_user set active=$2 where username=$1", &[&name, &on])?;
    // Turning someone off signs them out everywhere
    if !on { t.execute("delete from pp_session where lower(username)=lower($1)", &[&name])?; }
    if on { crate::store::audit(t, by, "user-activate", name, "provisioned")? }
    else { crate::store::audit_or_alarm(t, by, "user-deactivate", name, "provisioned")? }
    Ok(())
}
fn user(c: &mut Conn, name: &str, base: &str) -> R<Option<J>> {
    let Some(r) = c.query_opt("select username,first_name,last_name,email,active,created_at,department,supervisor from pp_user where lower(username)=lower($1)", &[&name])? else { return Ok(None) };
    let (dept, sup): (String, Option<String>) = (r.get(6), r.get(7));
    let (u, f, l, e, a): (String, String, String, String, bool) = (r.get(0), r.get(1), r.get(2), r.get(3), r.get(4));
    let at: chrono::DateTime<chrono::Utc> = r.get(5);
    let gs: Vec<J> = c.query("select m.grp, o.name from pp_group_member m join pp_object o on o.uuid=m.grp and not o.deleted where lower(m.member)=lower($1) and not m.is_group order by o.name", &[&u])?.iter()
        .map(|g| json!({ "value": g.get::<_, String>(0), "display": g.get::<_, String>(1), "$ref": format!("{base}/Groups/{}", g.get::<_, String>(0)) })).collect();
    let mut ent = json!({});
    if !dept.is_empty() { ent["department"] = json!(dept); }
    if let Some(m) = &sup { ent["manager"] = json!({ "value": m, "$ref": format!("{base}/Users/{m}") }); }
    Ok(Some(json!({ "schemas": [USER, ENT], (ENT): ent, "id": u, "userName": u, "name": { "givenName": f, "familyName": l, "formatted": format!("{f} {l}").trim() }, "displayName": format!("{f} {l}").trim(),
        "emails": if e.is_empty() { json!([]) } else { json!([{ "value": e, "type": "work", "primary": true }]) }, "active": a, "groups": gs,
        "meta": { "resourceType": "User", "created": at, "location": format!("{base}/Users/{u}") } })))
}
/// Groups provisioning may change: not Papillon's own role groups.
fn groups(c: &mut Conn) -> R<Vec<(String, String)>> {
    Ok(c.query("select uuid, name from pp_object where kind='group' and not deleted and uuid not like 'SYSTEM_%' order by name", &[])?.iter().map(|r| (r.get(0), r.get(1))).collect())
}
fn find_group(c: &mut Conn, id: &str) -> R<(String, String)> { groups(c)?.into_iter().find(|(u, _)| u == id).ok_or(Fail(404, format!("There's no group {id} that provisioning can change"), None)) }
fn group(c: &mut Conn, u: &str, n: &str, base: &str, with_members: bool) -> R<J> {
    let mut j = json!({ "schemas": [GROUP], "id": u, "displayName": n, "meta": { "resourceType": "Group", "location": format!("{base}/Groups/{u}") } });
    if with_members {
        j["members"] = c.query("select member from pp_group_member where grp=$1 and not is_group order by member", &[&u])?.iter().map(|r| { let m: String = r.get(0); json!({ "value": m, "display": m, "$ref": format!("{base}/Users/{m}") }) }).collect();
    }
    Ok(j)
}
#[derive(PartialEq)]
enum Change { Add, Remove, Replace }
fn members(t: &mut postgres::Transaction, g: &str, v: &J, how: Change) -> R<()> {
    let names = known(t, v)?;
    if how == Change::Replace { t.execute("delete from pp_group_member where grp=$1 and not is_group", &[&g])?; }
    for m in &names {
        if how == Change::Remove { t.execute("delete from pp_group_member where grp=$1 and lower(member)=lower($2) and not is_group", &[&g, m])?; }
        else { t.execute("insert into pp_group_member values ($1,$2,false) on conflict do nothing", &[&g, m])?; }
    }
    Ok(())
}
/// The accounts a list of members names, or a single member.
fn known(t: &mut impl postgres::GenericClient, v: &J) -> R<Vec<String>> {
    let one = v.is_object().then(|| std::slice::from_ref(v));
    let want: Vec<String> = one.or(v.as_array().map(Vec::as_slice)).into_iter().flatten().map(|m| s(&m["value"])).filter(|m| !m.is_empty()).collect();
    if want.len() > 10000 { return bad("tooMany", "At most 10,000 members at once") }
    let mut names = vec![];
    for m in &want {
        let Some(r) = t.query_opt("select username from pp_user where lower(username)=lower($1)", &[m])? else { return bad("invalidValue", format!("There's no user {m}. Provision them before adding them to a group")) };
        names.push(r.get::<_, String>(0));
    }
    Ok(names)
}
