//! Admin console API.
use crate::auth::{self, User};
use crate::config;
use crate::http::{deny, tx, Req, Resp};
use crate::{proc, store, App};
use anyhow::{bail, Context, Result};
use serde_json::{json, Value as J};

/// Only this setting is public. Logos are standalone copies, never document IDs.
pub fn branding(c: &mut crate::db::Conn) -> Result<J> {
    Ok(c.query_opt("select value from pp_setting where key='branding'", &[])?
        .map_or_else(|| json!({}), |r| r.get(0)))
}

pub(crate) fn image_type(bytes: &[u8]) -> Result<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") { Ok("image/png") }
    else if bytes.starts_with(b"\xff\xd8\xff") { Ok("image/jpeg") }
    else { bail!("Upload a PNG or JPEG logo") }
}

pub fn logo(c: &mut crate::db::Conn, hash: &str) -> Result<Resp> {
    if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) { return deny(404, "No such logo") }
    let Some(row) = c.query_opt("select image from pp_logo where hash=$1", &[&hash])? else { return deny(404, "No such logo") };
    let bytes: Vec<u8> = row.get(0);
    Ok(Resp::bytes(image_type(&bytes)?, bytes).with("x-content-type-options", "nosniff")
        .with("cache-control", "public, max-age=31536000, immutable"))
}

pub(crate) fn check_branding(j: &J) -> Result<(J, Option<Vec<u8>>)> {
    use sha2::{Digest, Sha256};
    use base64::Engine;
    let get = |k: &str| j[k].as_str().unwrap_or("").trim();
    let name = get("name");
    if name.chars().count() > 100 { bail!("Use at most 100 characters for the environment name") }
    let mut out = json!({ "name": name });
    for key in ["accentColor", "headerBackgroundColor", "backgroundColor"] {
        let v = get(key);
        if !v.is_empty() && !(v.len() == 7 && v.starts_with('#') && v[1..].bytes().all(|b| b.is_ascii_hexdigit())) {
            bail!("Use six-digit colours such as #46708C")
        }
        out[key] = json!(v);
    }
    let logo = get("logo");
    if !logo.is_empty() {
        let (kind, data) = logo.split_once(',').context("Upload a PNG or JPEG logo")?;
        if data.len() > 350_000 { bail!("Use a logo up to 256 KiB") }
        let bytes = base64::engine::general_purpose::STANDARD.decode(data).context("Invalid image data")?;
        if bytes.len() > 256 * 1024 { bail!("Use a logo up to 256 KiB") }
        if kind != format!("data:{};base64", image_type(&bytes)?) { bail!("The logo has the wrong image type") }
        let hash = format!("{:x}", Sha256::digest(&bytes));
        out["logoHash"] = json!(hash);
        return Ok((out, Some(bytes)))
    }
    if !get("logoHash").is_empty() { out["logoHash"] = json!(get("logoHash")); }
    Ok((out, None))
}

pub(crate) fn write_branding(t: &mut impl postgres::GenericClient, out: &J, image: Option<&[u8]>, by: &str) -> Result<()> {
    t.execute("select pg_advisory_xact_lock(7271004)", &[])?;
    if let Some(bytes) = image {
        t.execute("delete from pp_logo", &[])?;
        t.execute("insert into pp_logo values ($1,$2)", &[&out["logoHash"].as_str().unwrap(), &bytes])?;
    } else if let Some(hash) = out["logoHash"].as_str() {
        if t.query_opt("select hash from pp_logo where hash=$1", &[&hash])?.is_none() { return deny(409, "The logo changed. Reload before saving") }
    } else {
        t.execute("delete from pp_logo", &[])?;
    }
    t.execute("insert into pp_setting(key,value) values ('branding',$1) on conflict (key) do update set value=excluded.value", &[&out])?;
    store::audit(t,by,"branding-change","environment","")
}

fn save_branding(c: &mut crate::db::Conn, j: &J, by: &str) -> Result<()> {
    let (out, image) = check_branding(j)?;
    let mut t = c.transaction()?;
    write_branding(&mut t, &out, image.as_deref(), by)?;
    t.commit()?;
    Ok(())
}

// The revision belongs to this environment. Sites and portals refer to profiles by name.
pub fn profiles(c: &mut crate::db::Conn) -> Result<J> {
    Ok(c.query_opt("select value from pp_setting where key='css-profiles'", &[])?
        .map_or_else(|| json!({"revision":0, "default":"", "profiles":[]}), |r| r.get(0)))
}

pub fn profile(c: &mut crate::db::Conn, name: &str) -> Result<J> {
    let all = profiles(c)?;
    let selected = if name.is_empty() { all["default"].as_str().unwrap_or("") } else { name };
    let mut profile = all["profiles"].as_array().into_iter().flatten().find(|p| p["name"] == selected).cloned().unwrap_or_default();
    // The public portal only needs the resolved styles, without any internal names.
    if let Some(fields) = profile.as_object_mut() { fields.remove("name"); }
    Ok(profile)
}

pub(crate) fn check_profiles(j: &J) -> Result<J> {
    let list = j["profiles"].as_array().context("Expected a list of CSS profiles")?;
    if list.len() > 100 { bail!("Use up to 100 CSS profiles") }
    let mut names = std::collections::HashSet::new();
    for p in list {
        let name = p["name"].as_str().context("Give the profile a name")?;
        if name.is_empty() || name.len() > 64 || name.trim() != name || name.chars().any(char::is_control) {
            bail!("Use a short profile name without leading or trailing space")
        }
        if !names.insert(name.to_lowercase()) { bail!("Choose a different name for each profile") }
        for (k, v) in p.as_object().unwrap() {
            let s = v.as_str().context("Use text for profile settings")?;
            let valid = match k.as_str() {
                "name" => true,
                "font" => matches!(s, "" | "system-ui" | "serif" | "sans-serif" | "monospace" | "Georgia" | "Verdana" | "Arial"),
                "size" => matches!(s, "" | "14px" | "15px" | "16px" | "18px" | "20px"),
                "headingWeight" | "labelWeight" => matches!(s, "" | "400" | "500" | "600" | "700" | "800"),
                "headingColor" | "labelColor" | "helpColor" | "linkColor" => s.is_empty()
                    || s.len() == 7 && s.starts_with('#') && s[1..].bytes().all(|b| b.is_ascii_hexdigit()),
                _ => false,
            };
            if !valid { bail!("Unsupported CSS profile setting or value for {k}") }
        }
    }
    let default = j["default"].as_str().context("Select a default CSS profile or leave it blank")?;
    if !default.is_empty() && !list.iter().any(|p| p["name"] == default) { bail!("The default profile is missing") }
    Ok(json!({"default":default, "profiles":list}))
}

pub(crate) fn write_profiles(t: &mut impl postgres::GenericClient, mut value: J, revision: u64, by: &str) -> Result<()> {
    // Initialize once and compare revisions under the row lock.
    t.execute("insert into pp_setting(key,value) values ('css-profiles',$1) on conflict do nothing", &[&json!({"revision":0})])?;
    let current: J = t.query_one("select value from pp_setting where key='css-profiles' for update", &[])?.get(0);
    if current["revision"] != revision { return deny(409, "CSS profiles changed. Reload before saving") }
    value["revision"] = json!(revision+1);
    t.execute("update pp_setting set value=$1 where key='css-profiles'", &[&value])?;
    store::audit(t,by,"css-profiles","environment","")
}

fn save_profiles(c: &mut crate::db::Conn, j: &J, by: &str) -> Result<()> {
    let value = check_profiles(j)?;
    let revision = j["revision"].as_u64().context("Reload CSS profiles before saving")?;
    let mut t = c.transaction()?;
    write_profiles(&mut t, value, revision, by)?;
    t.commit()?;
    Ok(())
}

/// A new message for the same step can arrive while an old one is released.
fn overtaken(e: postgres::Error) -> Result<u64> {
    #[cfg(not(target_arch = "wasm32"))]
    let twice = e.as_db_error().is_some_and(|d| d.code().code() == "23505");
    #[cfg(target_arch = "wasm32")]
    let twice = e.as_db_error().is_some_and(|d| d.code() == "23505");
    if twice { return deny(409, "Another message just arrived for the same step. Try again") }
    Err(e.into())
}

type Time = chrono::DateTime<chrono::Utc>;
pub fn calendar_key(name: &str) -> Result<String> {
    let name = name.trim();
    if name.is_empty() || name.eq_ignore_ascii_case("default") { return Ok("calendar".into()) }
    if name.len() > 100 || name.chars().any(char::is_control) { bail!("Use a short calendar name on one line") }
    Ok(format!("calendar.{}", name.to_lowercase()))
}

pub fn calendar(c: &mut crate::db::Conn, key: &str) -> Result<papillon_expr::calendar::Calendar> {
    load_calendar(&mut **c, key)
}
pub fn load_calendar(c: &mut impl postgres::GenericClient, key: &str) -> Result<papillon_expr::calendar::Calendar> {
    let Some(row) = c.query_opt("select value from pp_setting where key=$1", &[&key])? else {
        if key == "calendar" { return Ok(Default::default()) }
        bail!("Unknown business calendar {}", key.trim_start_matches("calendar."))
    };
    let cal: papillon_expr::calendar::Calendar = serde_json::from_value(row.get(0))?;
    cal.validate()?;
    Ok(cal)
}
pub(crate) fn check_calendar(key: &str, name: &str, input: J) -> Result<J> {
    let cal: papillon_expr::calendar::Calendar = serde_json::from_value(input).context("Check weekdays, hours and holiday dates")?;
    cal.validate()?;
    let mut value = json!(cal);
    if key != "calendar" { value["name"] = json!(name) }
    Ok(value)
}

pub(crate) fn check_setting(t: &mut impl postgres::GenericClient, key: &str, value: &str, coming: &[String]) -> Result<()> {
    config::validate_default(key, value)?;
    if key == "process.alerts" && !value.trim().starts_with('=') {
        let names: Vec<_> = value.split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
        let missing = t.query_opt("select recipient from unnest($1::text[]) as names(recipient)
            where not exists (select from pp_object where kind='group' and not deleted
                and (uuid=recipient or 'group:'||uuid=recipient))
            and not (recipient=any($2) or (starts_with(recipient,'group:') and substr(recipient,7)=any($2)))
            and (starts_with(recipient,'group:') or not exists (select from pp_user where lower(username)=lower(recipient)
                and active and (expires_on is null or expires_on>(now() at time zone 'UTC')::date))) limit 1", &[&names, &coming])?;
        if let Some(row) = missing {
            bail!("Unknown process alert recipient '{}'. Use an active username or group:UUID", row.get::<_, String>(0))
        }
    }
    Ok(())
}
const SMTP_SETUP: &str = "Set smtp.host in PAPILLON_HOME/conf/custom.properties or set PAPILLON_SMTP_HOST, then restart Papillon.";

// Older API callers expect a bare array. The console asks for one extra row
// so it can offer another page without counting (or fetching) every match.
fn history(app: &App, c: &mut crate::db::Conn, r: &Req, list: &str) -> Result<Resp> {
    let paged = r.q("page").as_deref() == Some("1");
    let limit: i64 = if paged { 51 } else if matches!(list, "logins" | "deployments" | "outbox") { 100 } else { 200 };
    let q = r.q("q").unwrap_or_default();
    let q = q.trim();
    let status = r.q("status").unwrap_or_default();
    let before = r.q("before");
    let mut rows: Vec<J> = if list == "deployments" {
        // Deployment IDs are UUIDs. Keep the timestamp and the tie breaker,
        // even if the last deployment is reviewed between requests.
        let (at, id) = match before.as_deref() {
            None => (None, ""),
            Some(v) => match v.split_once('|') {
                Some((at, id)) if !id.is_empty() => (Some(at.parse::<Time>().map_err(|_| crate::http::Http(400, "Invalid deployment cursor".into()))?), id),
                _ => return deny(400, "Invalid deployment cursor"),
            },
        };
        c.query("select id,kind,name,status,by,at,summary-'settingChanges' from pp_deployment
            where ($1::timestamptz is null or (at,id)<($1,$2)) and ($3='' or status=$3)
            and ($4='' or strpos(lower(concat_ws(' ',name,kind,by,id)),lower($4))>0)
            order by at desc,id desc limit $5", &[&at,&id,&status,&q,&limit])?.iter().map(|x| json!({
                "id": x.get::<_, String>(0), "kind": x.get::<_, String>(1), "name": x.get::<_, String>(2),
                "status": x.get::<_, String>(3), "by": x.get::<_, String>(4), "at": x.get::<_, Time>(5), "summary": x.get::<_, J>(6)
            })).collect()
    } else {
        let before = before.map(|v| v.parse::<i64>()).transpose().map_err(|_| crate::http::Http(400, "Invalid history ID".into()))?;
        let args: &[&(dyn postgres::types::ToSql + Sync)] = &[&before,&status,&q,&limit];
        match list {
            "logins" => c.query("select * from (select id,case when ok or exists (select 1 from pp_user u where lower(u.username)=lower(l.username))
                then l.username else '(no such account)' end as account,ip,ok,at from pp_login l
                where ($1::bigint is null or id<$1) and ($2='' or case when ok then 'success' else 'failed' end=$2)) masked
                where $3='' or strpos(lower(account || ' ' || ip),lower($3))>0 order by id desc limit $4", args)?.iter().map(|x| json!({
                    "id": x.get::<_, i64>(0), "username": x.get::<_, String>(1), "ip": x.get::<_, String>(2),
                    "ok": x.get::<_, bool>(3), "at": x.get::<_, Time>(4)
                })).collect(),
            "processes" => {
                // Only a phrase can span fields. Avoid building a string with
                // the decimal ID for every row on a single-word miss.
                let mut t = c.transaction()?;
                let rows = proc::list_rows(&mut t, "select p.id,p.name,p.status,p.initiator,p.started_at,p.ended_at,p.state->'tokens',o.name,p.model_version,o.version,p.held_by<>'{}',p.held_by<>array[p.id] and p.held_by<>'{}'
                from pp_process p left join pp_object o on o.uuid=p.model and not o.deleted
                where ($1::bigint is null or p.id<$1) and ($2='' or p.status=$2 and ($2<>'active' or p.held_by='{}') or $2='held' and p.held_by<>'{}')
                and ($3='' or case when strpos($3,' ')>0 then strpos(lower(p.name || ' ' || p.initiator || ' ' || p.id),lower($3))>0
                    else strpos(lower(p.name),lower($3))>0 or strpos(lower(p.initiator),lower($3))>0
                        or ($3 ~ '^[0-9]+$' and strpos(p.id::text,$3)>0) end
                    or p.model in (select uuid from pp_object where not deleted and strpos(lower(name),lower($3))>0))
                order by p.id desc limit $4", args)?;
                t.commit()?;
                rows.iter().map(|x| {
                    let mut tokens = papillon_expr::encrypted::masked(x.get::<_, Option<J>>(6).unwrap_or_default());
                    for t in tokens.as_array_mut().into_iter().flatten().filter_map(J::as_object_mut) { t.remove("results"); }
                    json!({ "id": x.get::<_, i64>(0), "name": x.get::<_, String>(1), "held": x.get::<_,bool>(10), "parentPaused": x.get::<_,bool>(11), "status": x.get::<_, String>(2),
                        "initiator": x.get::<_, String>(3), "startedAt": x.get::<_, Time>(4), "endedAt": x.get::<_, Option<Time>>(5),
                        "model": x.get::<_, Option<String>>(7), "tokens": tokens, "version": x.get::<_, i32>(8), "latest": x.get::<_, Option<i32>>(9) })
                }).collect()
            }
            "jobs" => {
                let order = if paged { "id desc" } else { "run_at,id" };
                c.query(&format!("select id,kind,attempts,error,case when run_at='infinity' then null else run_at end from pp_job
                    where ($1::bigint is null or id<$1) and ($2='' or case when run_at='infinity' then 'failed' else 'waiting' end=$2)
                    and ($3='' or strpos(lower(concat_ws(' ',kind,error,id)),lower($3))>0) order by {order} limit $4"), args)?.iter().map(|x| json!({
                        "id": x.get::<_, i64>(0), "kind": x.get::<_, String>(1), "attempts": x.get::<_, i32>(2),
                        "error": x.get::<_, Option<String>>(3), "runAt": x.get::<_, Option<Time>>(4)
                    })).collect()
            }
            "outbox" => c.query("select o.id,recipients,subject,body,status,at,o.error,j.error,nullif(j.run_at,'infinity')
                from pp_outbox o left join (
                    select distinct on (payload->>'id') payload->>'id' as mail,error,run_at from pp_job
                    where kind in ('email','email-full') and error is not null order by payload->>'id',id desc
                ) j on o.status='queued' and j.mail=o.id::text
                where ($1::bigint is null or id<$1) and ($2='' or status=$2)
                and ($3='' or strpos(lower(concat_ws(' ',recipients,subject,body,o.error,j.error)),lower($3))>0)
                order by id desc limit $4", args)?.iter().map(|x| json!({
                    "id": x.get::<_, i64>(0), "to": x.get::<_, String>(1), "subject": x.get::<_, String>(2), "body": x.get::<_, String>(3),
                    "status": x.get::<_, String>(4), "at": x.get::<_, Time>(5), "error": x.get::<_, Option<String>>(6),
                    "jobError": x.get::<_, Option<String>>(7), "retryAt": x.get::<_, Option<Time>>(8)
                })).collect(),
            "audit" => c.query("select a.id,a.at,a.username,a.action,a.target,a.detail,o.name from pp_audit a
                left join pp_object o on o.uuid=a.target and not o.deleted
                where a.action not like 'sign-in%' and ($1::bigint is null or a.id<$1) and ($2='' or a.action=$2)
                and ($3='' or strpos(lower(a.username || ' ' || a.action || ' ' || a.target || ' ' || a.detail),lower($3))>0
                    or a.target in (select uuid from pp_object where not deleted and strpos(lower(name),lower($3))>0))
                order by a.id desc limit $4", args)?.iter().map(|x| json!({
                    "id": x.get::<_, i64>(0), "at": x.get::<_, Time>(1), "user": x.get::<_, String>(2), "action": x.get::<_, String>(3),
                    "target": x.get::<_, String>(4), "detail": x.get::<_, String>(5), "name": x.get::<_, Option<String>>(6)
                })).collect(),
            _ => unreachable!(),
        }
    };
    if !paged { return Ok(Resp::json(J::Array(rows))) }
    let next = if rows.len() == limit as usize {
        rows.pop();
        let last = rows.last().unwrap();
        Some(if list == "deployments" { format!("{}|{}", last["at"].as_str().unwrap(), last["id"].as_str().unwrap()) }
            else { last["id"].to_string() })
    } else { None };
    let mut page = json!({ "rows": rows, "next": next });
    if list == "outbox" && app.cfg.get("smtp.host").is_empty() { page["setup"] = json!(SMTP_SETUP) }
    Ok(Resp::json(page))
}

pub fn route(app: &'static App, r: &Req, u: &User, seg: &[&str]) -> Result<Resp> {
    let js = |j: J| Ok(Resp::json(j));
    let ok = || Ok(Resp::json(json!({ "ok": true })));
    let mut c = app.pool.get()?;
    let note = |a: &str, t: &str| app.log.audit(&u.username, &r.ip, a, t);
    match (r.method.as_str(), seg) {
        #[cfg(not(target_arch = "wasm32"))]
        (_, ["mailboxes", path @ ..]) => crate::mailbox::route(app, r, u, path, &mut c),
        #[cfg(target_arch = "wasm32")]
        ("GET", ["mailboxes"]) => js(json!({"unavailable":true})),
        ("GET", ["zone"]) => js(c.query_opt("select value from pp_setting where key='time.zone'", &[])?.map_or(json!("GMT"), |r| r.get(0))),
        ("PUT", ["zone"]) => {
            let j = r.json()?;
            let z = j["zone"].as_str().context("Choose a time zone")?;
            papillon_expr::zone::parse(z)?;
            let mut t = c.transaction()?;
            t.execute("insert into pp_setting values ('time.zone',$1) on conflict (key) do update set value=$1", &[&json!(z)])?;
            store::audit(&mut t,&u.username,"setting.change","time.zone",z)?;
            t.commit()?;
            note("time.zone", z);
            ok()
        }
        ("GET", ["calendars"]) => {
            let mut names = vec![String::from("Default")];
            for row in c.query("select value->>'name' from pp_setting where key like 'calendar.%' order by key", &[])? { names.push(row.get(0)); }
            js(json!(names))
        }
        ("GET" | "PUT" | "POST" | "DELETE", ["calendar"]) => {
            let name = r.q("name").unwrap_or_default();
            let name = name.trim();
            let key = calendar_key(name)?;
            if r.method == "GET" { return js(json!(calendar(&mut c, &key)?)) }
            if key == "calendar" && (r.method != "PUT" || r.q("name").is_some() && name.is_empty()) {
                bail!("Choose a name other than Default")
            }
            if r.method == "DELETE" {
                let mut t = c.transaction()?;
                t.execute("delete from pp_setting where key=$1", &[&key])?;
                store::audit(&mut t,&u.username,"calendar-delete",name,"")?;
                t.commit()?;
                note("calendar-delete", name);
                return ok()
            }
            let value = check_calendar(&key, name, r.json()?)?;
            let sql = if r.method == "POST" { "insert into pp_setting values ($1,$2) on conflict do nothing" }
                else { "insert into pp_setting values ($1,$2) on conflict (key) do update set value=$2" };
            let name = if key == "calendar" { "Default" } else { name };
            let mut t = c.transaction()?;
            if t.execute(sql, &[&key, &value])? == 0 { return deny(409, "That calendar already exists") }
            store::audit(&mut t,&u.username,"calendar",name,"")?;
            t.commit()?;
            note("calendar", name);
            ok()
        }
        ("GET", ["css-profiles"]) => js(profiles(&mut c)?),
        ("PUT", ["css-profiles"]) => {
            save_profiles(&mut c, &r.json()?, &u.username)?;
            note("css-profiles", "environment");
            ok()
        }
        ("PUT", ["branding"]) => {
            save_branding(&mut c, &r.json()?, &u.username)?;
            note("branding-change", "environment");
            ok()
        }
        ("GET", ["health"]) => js(crate::health::report(&crate::host::PHost::new(app,c,u.clone())?)?),
        ("GET", ["overview"]) => {
            let n = |c: &mut crate::db::Conn, q: &str| -> Result<i64> { Ok(c.query_one(q, &[])?.get(0)) };
            let nodes = nodes(&mut c, app)?;
            js(json!({
                "nodes": nodes, "users": n(&mut c, "select count(*) from pp_user where active")?, "objects": n(&mut c, "select count(*) from pp_object where not deleted")?,
                "active": n(&mut c, "select count(*) from pp_process where status='active'")?, "paused": n(&mut c, "select count(*) from pp_process where status='paused'")?,
                "late": n(&mut c, "select count(*) from pp_job_queue where not held and run_at < now() - interval '1 minute'")?, "failedJobs": n(&mut c, "select count(*) from pp_job where run_at='infinity'")?,
                "urlWarning": app.cfg.get("server.url").trim().is_empty().then_some(crate::health::URL_SETUP),
                "mailFailures": crate::health::outbox_failures(&mut c)?,
                "held": n(&mut c, "select count(*) from pp_outbox where status='held'")?, "dbBytes": n(&mut c, "select pg_database_size(current_database())")?,
                "postgres": c.query_one("show server_version", &[])?.get::<_, String>(0), "version": env!("CARGO_PKG_VERSION"), "smtp": !app.cfg.get("smtp.host").is_empty(),
            }))
        }
        ("GET", ["two-step"]) => js(c.query_one("select coalesce((select value from pp_setting where key='two-step'), '[]')", &[])?.get(0)),
        ("PUT", ["two-step"]) => {
            let roles: Vec<String> = serde_json::from_value(r.json()?)?;
            if roles.iter().any(|x| !matches!(x.as_str(), "admin" | "user" | "designer")) { bail!("Unknown role") }
            let mut t = c.transaction()?;
            t.execute("insert into pp_setting values ('two-step',$1) on conflict(key) do update set value=excluded.value", &[&json!(roles)])?;
            store::audit(&mut t,&u.username,"two-step-policy","",&roles.join(","))?;
            t.commit()?;
            note("two-step-policy", &roles.join(","));
            ok()
        }
        ("POST", ["users", n, "reset-two-step"]) => {
            let mut t = c.transaction()?;
            if t.execute("update pp_user set otp=null, otp_pending=null, otp_codes='[]', otp_last=0 where lower(username)=lower($1)", &[n])? == 0 { bail!("Unknown user") }
            t.execute("delete from pp_session where lower(username)=lower($1)", &[n])?;
            store::audit(&mut t,&u.username,"two-step-reset",n,"")?;
            t.commit()?;
            note("two-step-reset", n);
            ok()
        }
        ("GET", [list @ ("logins" | "processes" | "jobs" | "deployments" | "outbox" | "audit")]) => history(app, &mut c, r, list),
        ("GET", ["users"]) => js(json!(c.query("select username,first_name,last_name,email,role,active,created_at,last_sign_in, exists(select 1 from pp_user_locks(u.username,$1,$2)), supervisor, department, zone, expires_on::text from pp_user u order by lower(username)", &[&auth::policy().lockout_minutes, &auth::policy().max_failures])?.iter().map(|x| json!({ "username": x.get::<_, String>(0), "firstName": x.get::<_, String>(1), "lastName": x.get::<_, String>(2), "email": x.get::<_, String>(3), "role": x.get::<_, String>(4), "active": x.get::<_, bool>(5), "lastLogin": x.get::<_, Option<Time>>(7), "locked": x.get::<_, bool>(8), "supervisor": x.get::<_, Option<String>>(9), "department": x.get::<_, String>(10), "zone": x.get::<_, String>(11), "expires": x.get::<_,Option<String>>(12) })).collect::<Vec<_>>())),
        ("POST", ["users"]) => {
            let j = r.json()?;
            let s = |k: &str| j[k].as_str().unwrap_or("").trim().to_string();
            mailable(&s("email"))?;
            let pw = create_user(&mut c, &s("username"), &s("firstName"), &s("lastName"), &s("email"), &s("role"), None, &s("department"), &s("zone"), expiry(&j)?.filter(|d| !d.is_empty()).as_deref(), &[], &u.username)?;
            note("user-create", &s("username"));
            js(json!({ "password": pw }))
        }
        ("PUT", ["users", n]) => {
            let j = r.json()?;
            if *n == u.username && (j["active"] == false || j["role"].as_str().is_some_and(|x| x != "admin")) { bail!("You can't remove your own administrator access") }
            if *n == u.username && expiry(&j)?.is_some_and(|d| !d.is_empty()) { bail!("You can't set an expiry date on your own account") }
            if let Some(e) = j["email"].as_str() { mailable(e.trim())? }
            let mut t = c.transaction()?;
            let Some(changes) = edit_user(&mut t, n, &j)? else { return deny(404, "No such person") };
            if j["active"] == false { t.execute("delete from pp_session where username=$1", &[n])?; }
            // Only turning the account off goes ahead unrecorded, not edits sent along with it
            if changes == TURNED_OFF { store::audit_or_alarm(&mut t,&u.username,"user-change",n,&changes)? }
            else { store::audit(&mut t,&u.username,"user-change",n,&changes)? }
            t.commit()?;
            note("user-change", &format!("{n} {j}")); ok()
        }
        ("POST", ["users", n, "unlock"]) => {
            let p = auth::policy();
            let addresses: Vec<String> = c.query("select pp_user_locks($1,$2,$3)", &[&n, &p.lockout_minutes, &p.max_failures])?.iter().filter_map(|r| r.get::<_, Option<String>>(0)).collect();
            let mut t = c.transaction()?;
            unlock(&mut t, n)?;
            store::audit(&mut t,&u.username,"user-unlock",n,&addresses.join(" "))?;
            t.commit()?;
            // Clearing an address lets everyone at it try again, so say which
            note("user-unlock", &if addresses.is_empty() { n.to_string() } else { format!("{n}, clearing addresses {}", addresses.join(" ")) });
            ok()
        }
        // Signing yourself out with a password only this page shows could lock the last administrator out
        ("POST", ["users", n, "reset"]) if n.eq_ignore_ascii_case(&u.username) => deny(400, "Change your own password under your account, at the top right"),
        ("POST", ["users", n, "reset"]) => { let pw = reset(&mut c, n, None, &u.username)?; note("password-reset", n); js(json!({ "password": pw })) }
        ("GET", ["groups"]) => {
            let reg = app.store.fresh(&mut c)?;
            let rules = c.query("select grp,rules from pp_group_rules", &[])?;
            let members = c.query("select m.grp,m.member,m.is_group, a.member is not null, r.member is not null
                from pp_members m left join pp_group_member a using(grp,member,is_group)
                left join pp_rule_member r on not m.is_group and m.grp=r.grp and m.member=r.member order by 2", &[])?;
            js(json!(reg.of("group").iter().map(|g| {
                let rules = rules.iter().find(|x| x.get::<_, String>(0) == g.uuid).map_or(json!([]), |x| x.get::<_, J>(1));
                let people = members.iter().filter(|x| x.get::<_, String>(0) == g.uuid).map(|x| {
                    let id: String = x.get(1);
                    let is: bool = x.get(2);
                    json!({"id": id, "group": is, "direct": x.get::<_, bool>(3), "byRule": x.get::<_, bool>(4),
                        "label": if is { reg.get(&id).map(|o| o.name.clone()).unwrap_or(id.clone()) } else { id.clone() }})
                }).collect::<Vec<_>>();
                json!({"uuid": g.uuid, "name": g.name, "description": g.description, "rules": rules, "members": people})
            }).collect::<Vec<_>>()))
        }
        ("PUT", ["groups", g, "rules"]) => {
            if app.store.fresh(&mut c)?.get(g).is_none_or(|o| o.kind != "group") { return deny(404, "No such group") }
            let j = r.json()?;
            let rules = j["rules"].as_array().context("Send a list of membership rules")?;
            if rules.len() > 50 { bail!("Use at most 50 rules per group") }
            let mut clean = vec![];
            for rule in rules {
                let field = rule["field"].as_str().unwrap_or("");
                let value = rule["value"].as_str().unwrap_or("").trim();
                // Only fields an administrator sets: names and email can come from an identity provider, where people may change their own
                if !matches!(field, "department" | "username" | "supervisor") { bail!("Choose Department, Username or Supervisor") }
                if value.is_empty() || value.len() > 500 { bail!("Enter a short non-empty profile value") }
                clean.push(json!({"field": field, "value": value}));
            }
            let mut t = c.transaction()?;
            store::audit(&mut t,&u.username,"group-rules",g,&format!("{} rules",clean.len()))?;
            t.execute("insert into pp_group_rules values ($1,$2) on conflict (grp) do update set rules=excluded.rules", &[g, &J::Array(clean)])?;
            t.commit()?;
            note("group-rules", g);
            ok()
        }
        ("POST", ["groups", g, "members"]) => {
            let j = r.json()?;
            let reg = app.store.fresh(&mut c)?;
            if reg.get(g).is_none_or(|o| o.kind != "group") { return deny(404, "No such group") }
            let (m, is) = (j["id"].as_str().context("Who?")?, j["group"] == true);
            let detail = format!("{} {} {m}", if j["remove"] == true { "remove" } else { "add" }, if is { "group" } else { "user" });
            let mut t = c.transaction()?;
            if j["remove"] == true {
                t.execute("delete from pp_group_member where grp=$1 and lower(member)=lower($2) and is_group=$3", &[g, &m, &is])?;
            }
            else {
                if is {
                    if reg.get(m).is_none_or(|o| o.kind != "group") || m == *g { bail!("Choose another group") }
                    // Groups inside each other would give everyone in either the access of both
                    store::lock_groups(&mut t)?;
                    if t.query_opt("with recursive sub(id) as (select $1::text union select x.member from pp_group_member x join sub on sub.id=x.grp where x.is_group)
                        select 1 from sub where id=$2", &[&m, g])?.is_some() {
                        let name = |id: &str| reg.get(id).map_or(id.to_string(), |o| o.name.clone());
                        bail!("{} is already inside {}, so it can't contain it", name(g), name(m))
                    }
                } else if t.query_opt("select 1 from pp_user where username=$1", &[&m])?.is_none() { bail!("There is no user named {m}") }
                t.execute("insert into pp_group_member values ($1,$2,$3) on conflict do nothing", &[g, &m, &is])?;
            }
            store::audit(&mut t,&u.username,"group-change",g,&detail)?;
            t.commit()?;
            note("group-change", &format!("{g} {j}")); ok()
        }
        // Tokens for SCIM provisioning. The token is shown once; only its hash is kept
        ("GET", ["scim"]) => js(json!({ "url": format!("{}/suite/scim/v2", r.base(app)), "tokens": c.query("select substr(hash,1,12),name,by,at,used_at from pp_scim_token order by at", &[])?.iter().map(|x| json!({ "id": x.get::<_, String>(0), "name": x.get::<_, String>(1), "by": x.get::<_, String>(2), "at": x.get::<_, chrono::DateTime<chrono::Utc>>(3), "usedAt": x.get::<_, Option<chrono::DateTime<chrono::Utc>>>(4) })).collect::<Vec<_>>() })),
        ("POST", ["scim"]) => {
            let j = r.json()?;
            let name = j["name"].as_str().unwrap_or("").trim().to_string();
            if name.is_empty() || name.len() > 100 { bail!("Name the token after what uses it, such as Entra ID") }
            let t = auth::token();
            let mut tx = c.transaction()?;
            tx.execute("insert into pp_scim_token(hash,name,by) values ($1,$2,$3)", &[&auth::sha(&t), &name, &u.username])?;
            store::audit(&mut tx,&u.username,"scim-token-create",&auth::sha(&t)[..12],&name)?;
            tx.commit()?;
            note("scim-token-create", &name); js(json!({ "token": t }))
        }
        ("DELETE", ["scim", id]) => {
            let mut t = c.transaction()?;
            if t.execute("delete from pp_scim_token where substr(hash,1,12)=$1", &[id])? == 0 { return deny(404, "No such token") }
            store::audit_or_alarm(&mut t,&u.username,"scim-token-delete",id,"")?;
            t.commit()?;
            note("scim-token-delete", id); ok() }
        ("GET", ["idps"]) => {
            let l = crate::sso::all(&mut c, app.cfg.get("secret.key"))?;
            let p = auth::policy();
            js(json!({ "providers": l.iter().map(|i| json!({ "id": i.id, "kind": i.kind, "name": i.name, "enabled": i.enabled, "config": i.cfg, "hasSecret": i.secret.is_some() })).collect::<Vec<_>>(),
                "callback": format!("{}/suite/auth/oidc/callback", r.base(app)), "signOutTo": format!("{}/suite/", r.base(app)),
                "policy": { "passwords": app.cfg.on("login.passwords"), "minPassword": p.min_password, "maxFailures": p.max_failures, "lockoutMinutes": p.lockout_minutes, "hours": p.hours, "idle": p.idle, "adminIdle": p.admin_idle } }))
        }
        ("PUT" | "DELETE", ["idps", id]) if *id == crate::sso::CONFIGURED => bail!("This provider is set in the server's configuration, with the sso.oidc settings. Change it there"),
        ("POST", ["idps"]) | ("PUT", ["idps", _]) => {
            let j = r.json()?;
            let kind = j["kind"].as_str().unwrap_or("");
            if !matches!(kind, "oidc" | "ldap" | "saml") { bail!("Choose OpenID Connect, SAML or LDAP") }
            let name = j["name"].as_str().unwrap_or("").trim().to_string();
            if name.is_empty() { bail!("Give it a name. People see it on the sign-in page") }
            let cfg = j["config"].clone();
            let s = |k: &str| cfg[k].as_str().unwrap_or("").trim().to_string();
            if kind == "oidc" && (s("issuer").is_empty() || s("clientId").is_empty()) { bail!("An OpenID provider needs its issuer address and a client ID") }
            #[cfg(not(target_arch = "wasm32"))]
            if kind == "saml" { crate::sso::saml::validate(&cfg)?; }
            if kind == "ldap" && (s("url").is_empty() || s("baseDn").is_empty()) { bail!("A directory needs its address and where to look for people") }
            if !s("filter").is_empty() && !s("filter").contains("{username}") { bail!("The filter must contain {{username}}") }
            for k in ["adminGroups", "designerGroups"] { if !cfg[k].is_null() && !cfg[k].is_array() { bail!("{k} must be a list of group names") } }
            if (cfg["adminGroups"].as_array().is_some_and(|a| !a.is_empty()) || cfg["designerGroups"].as_array().is_some_and(|a| !a.is_empty())) && s(if kind == "oidc" { "groupsClaim" } else { "groupsAttribute" }).is_empty() { bail!("Roles follow the provider's groups, so set the groups {} too", if kind == "oidc" { "claim" } else { "attribute" }) }
            for g in cfg["managedGroups"].as_array().into_iter().flatten().chain([&cfg["authGroup"], &cfg["apiGroup"]]).filter_map(|g| g.as_str()).filter(|g| !g.is_empty()) {
                if c.query_opt("select 1 from pp_object where uuid=$1 and kind='group' and not deleted", &[&g])?.is_none() { bail!("There's no group with the ID {g}") }
            }
            let id = match seg { ["idps", id] => id.to_string(), _ => uuid::Uuid::new_v4().to_string() };
            #[cfg(not(target_arch = "wasm32"))]
            if kind == "saml" {
                let cert = s("spCertificate");
                let supplied = j["secret"].as_str().filter(|x| !x.is_empty());
                if !cert.is_empty() {
                    let stored = crate::sso::all(&mut c, app.cfg.get("secret.key"))?.into_iter().find(|i| i.id == id && i.kind == "saml").and_then(|i| i.secret);
                    crate::sso::saml::sp_key(&cert, supplied.or(stored.as_deref()).context("Supply the SP private key")?)?;
                } else if supplied.is_some() { bail!("Supply the SP certificate with the key") }
            }
            if kind == "oidc" && !matches!(s("clientAuth").as_str(), "" | "client_secret" | "private_key_jwt") { bail!("Choose a client secret or a private key") }
            if kind == "oidc" && !s("apiAudience").is_empty() {
                // An ID token is for the client ID: it mustn't double as an API token
                if s("apiAudience") == s("clientId") { bail!("The API audience must differ from the client ID, so sign-in tokens can't call the APIs") }
                if s("apiGroup").is_empty() { bail!("Choose the group of accounts that may use access tokens") }
            }
            #[cfg(not(target_arch = "wasm32"))]
            if kind == "oidc" && s("clientAuth") == "private_key_jwt" {
                // The key that will be used: the new one, or the one stored already
                let key = match j["secret"].as_str().filter(|x| !x.is_empty()) { Some(x) => x.to_string(), None => crate::sso::all(&mut c, app.cfg.get("secret.key"))?.into_iter().find(|i| i.id == id).and_then(|i| i.secret).unwrap_or_default() };
                crate::sso::client_key(&key)?;
            }
            // Never send a stored private key to the provider as a client secret
            #[cfg(not(target_arch = "wasm32"))]
            if kind == "oidc" && s("clientAuth") != "private_key_jwt" && j["secret"].as_str().is_none_or(|x| x.is_empty())
                && crate::sso::all(&mut c, app.cfg.get("secret.key"))?.into_iter().find(|i| i.id == id).and_then(|i| i.secret).is_some_and(|k| crate::sso::client_key(&k).is_ok()) {
                bail!("Enter the client secret: the stored one is the private key")
            }
            let secret = match j["secret"].as_str() { Some(x) if !x.is_empty() => Some(auth::encrypt(app.cfg.get("secret.key"), x)?), _ => None };
            let mut t = c.transaction()?;
            t.execute("insert into pp_idp(id,kind,name,enabled,config,secret,position) values ($1,$2,$3,$4,$5,$6,(select coalesce(max(position),0)+1 from pp_idp)) on conflict (id) do update set name=$3, enabled=$4, config=$5, secret=coalesce($6, pp_idp.secret)",
                &[&id, &kind, &name, &(j["enabled"] != false), &cfg, &secret])?;
            // Clearing the SP certificate turns signing and decryption off: drop the private key with it
            if kind == "saml" && cfg["spCertificate"].as_str().unwrap_or("").is_empty() {
                t.execute("update pp_idp set secret=null where id=$1", &[&id])?;
            }
            store::audit(&mut t,&u.username,"identity-provider-change",&id,&format!("{kind} {name}{}",if j["enabled"]==false { ", off" } else { "" }))?;
            t.commit()?;
            note("identity-provider-change", &name); js(json!({ "id": id }))
        }
        ("POST", ["idps", id, "test"]) => {
            let j = r.json()?;
            let i = crate::sso::all(&mut c, app.cfg.get("secret.key"))?.into_iter().find(|i| i.id == *id).context("Save it first")?;
            js(json!({ "message": crate::sso::test(&i, j["username"].as_str().unwrap_or(""), j["password"].as_str().unwrap_or(""))? }))
        }
        ("POST", ["idps", id, "up"]) => { c.execute("with o as (select id, row_number() over (order by position, name) * 2 as n from pp_idp) update pp_idp p set position = case when p.id=$1 then o.n - 3 else o.n end from o where o.id=p.id", &[id])?; ok() }
        ("DELETE", ["idps", id]) => {
            let mut t = c.transaction()?;
            t.execute("delete from pp_idp where id=$1", &[id])?;
            t.execute("update pp_user set idp=null where idp=$1", &[id])?;
            store::audit(&mut t,&u.username,"identity-provider-delete",id,"")?;
            t.commit()?;
            note("identity-provider-delete", id); ok()
        }
        ("GET", ["keys"]) => js(json!(c.query("select id,name,username,created_at,last_used,expires from pp_api_key order by created_at desc", &[])?.iter().map(|x| json!({ "id": x.get::<_, String>(0), "name": x.get::<_, String>(1), "username": x.get::<_, String>(2), "createdAt": x.get::<_, Time>(3), "lastUsed": x.get::<_, Option<Time>>(4), "expires": x.get::<_, Option<Time>>(5) })).collect::<Vec<_>>())),
        ("POST", ["keys"]) => { let j = r.json()?; let days = serde_json::from_value(j["days"].clone()).context("Enter a whole number of days")?; let k = add_key(&mut c, j["name"].as_str().unwrap_or(""), j["username"].as_str().unwrap_or(""), days, &u.username)?; note("api-key-create", j["name"].as_str().unwrap_or("")); js(json!({ "key": k })) }
        ("DELETE", ["keys", id]) => { revoke_key(&mut c,id,&u.username)?; note("api-key-delete", id); ok() }
        ("GET", ["processes", id]) => {
            let Ok(id) = id.parse() else { return deny(404, "Use a numeric process ID") };
            js(proc::details(&crate::host::PHost::new(app,c,u.clone())?, id)?)
        }
        ("POST", ["processes", id, act]) => { drop(c); let id: i64 = id.parse()?; tx(app, u, |h| match *act { "pause" | "resume" => proc::control(h,id,act), "upgrade" => proc::upgrade(h, id, r.q("version").map(|v| v.parse()).transpose()?), "retry" => proc::retry(h, id), "cancel" => proc::cancel(h, id), _ => deny(404, "Not found") })?; note(&format!("process-{act}"), &id.to_string()); ok() }
        ("POST", ["jobs", "retry"]) => {
            let mut t = c.transaction()?;
            // A step takes one message. Of several parked for the same one, the first is enough
            t.execute("delete from pp_job j where kind='message' and run_at='infinity' and exists(select 1 from pp_job o where o.kind='message' and o.id<>j.id
                and o.payload->>'process'=j.payload->>'process' and o.payload->>'token'=j.payload->>'token' and (o.run_at<>'infinity' or o.id<j.id))", &[])?;
            let n = t.execute("update pp_job set run_at=now(), attempts=0 where run_at='infinity'", &[]).or_else(overtaken)?;
            t.commit()?;
            js(json!({ "retried": n })) }
        ("POST", ["outbox", "send"]) => {
            if app.cfg.get("smtp.host").is_empty() { return deny(409, SMTP_SETUP) }
            let id = r.json()?["id"].as_i64();
            let mut t = c.transaction()?;
            let n = t.execute("with m as (update pp_outbox set status='queued' where status='held' and ($1::bigint is null or id=$1) returning id)
                insert into pp_job(kind,payload,run_at) select 'email-full',jsonb_build_object('id',id),now() from m", &[&id])?;
            store::audit(&mut t, &u.username, "mail-release", &id.map(|i| i.to_string()).unwrap_or_default(), &format!("{n} held emails"))?;
            t.commit()?;
            js(json!({ "queued": n }))
        }
        ("POST", ["jobs", id, "retry"]) => {
            let n = c.execute("update pp_job j set run_at=now(), attempts=0 where id=$1 and not (kind='message' and run_at='infinity' and exists(select 1 from pp_job o where o.kind='message' and o.id<>j.id
                and o.payload->>'process'=j.payload->>'process' and o.payload->>'token'=j.payload->>'token' and o.run_at<>'infinity'))", &[&id.parse::<i64>()?]).or_else(overtaken)?;
            if n == 0 { return deny(409, "This job is gone, or another message is already on its way to the same step") }
            ok()
        }
        ("POST", ["deployments", id, verdict @ ("approve" | "reject")]) => {
            let j = r.json().unwrap_or(json!({}));
            crate::deploy::review(app, id, &u.username, *verdict == "approve", j["note"].as_str().unwrap_or("").trim(), j["settings"].as_str())?;
            ok()
        }
        ("GET", ["unused-files"]) => crate::documents::list_unused(&mut c),
        ("POST", ["unused-files", "delete"]) => {
            let j = r.json()?;
            let ids: Vec<String> = serde_json::from_value(j["ids"].clone()).context("Send the files to delete")?;
            crate::documents::delete_unused(&mut c, &u.username, &ids)
        }
        ("GET", ["logs", f]) => match app.log.tail(f, 500) { Some(l) => js(json!(l)), None => deny(404, "No such log") },
        ("POST", ["plugins","components"]) => {
            let file = r.parts.iter().find(|p| p.name=="file").context("Choose a component ZIP")?;
            let names = crate::components::install(&mut c,&file.bytes,&u.username)?;
            note("component-install",&names.join(", "));
            js(json!({"installed":names}))
        }
        ("DELETE", ["plugins","components",name]) => {
            let name = name.to_ascii_lowercase();
            let mut t = c.transaction()?;
            if t.execute("delete from pp_component where name=$1",&[&name])? == 0 { return deny(404, "There is no component with that name") }
            store::audit(&mut t,&u.username,"component-remove",&name,"")?;
            t.commit()?;
            note("component-remove",&name);
            ok()
        }
        ("GET", ["plugins"]) => {
            let reg = app.store.fresh(&mut c)?;
            let label = |id: &str| reg.get(id).map(|o| o.name.clone());
            let standins: Vec<J> = c.query("select name,kind,target,by,at from pp_plugin order by kind,name", &[])?.iter().map(|x| { let t: String = x.get(2); json!({ "name": x.get::<_, String>(0), "kind": x.get::<_, String>(1), "target": t, "targetName": label(&t), "by": x.get::<_, String>(3), "at": x.get::<_, Time>(4) }) }).collect();
            let objs: Vec<_> = reg.all().filter(|o| !o.xml.is_empty()).map(|o| o.object()).collect();
            let have = crate::deploy::standins(&mut c)?;
            let needed: Vec<J> = crate::deploy::plugin_needs(&objs).into_iter().filter(|((_, n), _)| !have.contains(n)).map(|((kind, name), by)| json!({ "kind": kind, "name": name, "usedBy": by })).collect();
            let pick = |k: &str| { let mut v: Vec<J> = reg.of(k).iter().map(|o| json!({ "uuid": o.uuid, "name": o.name })).collect(); v.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str())); v };
            js(json!({ "standins": standins, "needed": needed, "rules": pick("rule"), "models": pick("processModel") }))
        }
        ("POST", ["plugins"]) => {
            let j = r.json()?;
            let (kind, target) = (j["kind"].as_str().unwrap_or(""), j["target"].as_str().unwrap_or(""));
            let name = j["name"].as_str().unwrap_or("").trim();
            // Function names are matched without case, as Appian does; step kinds exactly
            let name = if kind == "function" { name.to_lowercase() } else { name.to_string() };
            let want = match kind { "function" => "rule", "step" => "processModel", _ => bail!("Choose a plug-in function or a plug-in step") };
            if name.is_empty() || name.len() > 200 || name.starts_with("a!") || !name.chars().all(|c| c.is_alphanumeric() || "._-".contains(c)) { bail!("Give the plug-in's function name or step type, as the application uses it") }
            let reg = app.store.fresh(&mut c)?;
            if !reg.get(target).is_some_and(|o| o.kind == want) { bail!("Choose an existing {}", if want == "rule" { "expression rule" } else { "process model" }) }
            let mut t = c.transaction()?;
            store::audit(&mut t,&u.username,"plugin-standin",&name,&format!("{kind} {target}"))?;
            t.execute("insert into pp_plugin(name,kind,target,by) values ($1,$2,$3,$4) on conflict (name) do update set kind=$2, target=$3, by=$4, at=now()", &[&name, &kind, &target, &u.username])?;
            t.commit()?;
            note("plugin-standin", &format!("{kind} {name} -> {target}")); ok()
        }
        ("DELETE", ["plugins", name]) => {
            let mut t = c.transaction()?;
            t.execute("delete from pp_plugin where name=$1", &[name])?;
            store::audit(&mut t,&u.username,"plugin-standin-remove",name,"")?;
            t.commit()?;
            note("plugin-standin-remove", name); ok() }
        ("GET", ["settings"]) => {
            let nodes = c.query("select name,overrides from pp_node where seen_at > now() - interval '30 seconds' order by name", &[])?;
            let nodes: Vec<_> = nodes.iter().map(|n| (n.get::<_, String>(0), n.get::<_, J>(1))).collect();
            let mut rows = vec![];
            for &(k, d, help) in config::SETTINGS {
                let saved = app.cfg.saved(&mut c, k)?;
                let mut source = app.cfg.source(k);
                let mut value = app.cfg.get(k);
                if source == "Default" {
                    if let Some(v) = &saved { value = v; source = "Database"; }
                }
                let mut row = json!({"name":k, "value":value, "source":source, "default":d, "help":help, "editable":config::editable(k), "saved":saved});
                if config::editable(k) {
                    row["overrides"] = nodes.iter().filter_map(|(node, fixed)| {
                        let source = fixed[k].as_str().filter(|s| matches!(*s, "file" | "env"))?;
                        Some(json!({"node":node, "source":source}))
                    }).collect();
                }
                rows.push(row);
            }
            for &(k, help) in config::SECRETS {
                rows.push(json!({"name":k, "value":if app.cfg.get(k).is_empty() { "not set" } else { "set" }, "default":"", "help":help, "source":app.cfg.source(k)}));
            }
            js(json!(rows))
        }
        ("PUT" | "DELETE", ["settings", key]) => {
            if !config::editable(key) { bail!("This setting cannot be changed in the console") }
            let storage = format!("config.{key}");
            let mut t = c.transaction()?;
            let (action, detail) = if r.method == "PUT" {
                let j = r.json()?;
                let value = j["value"].as_str().context("Enter a value")?;
                check_setting(&mut t, key, value, &[])?;
                t.execute("insert into pp_setting values ($1,$2) on conflict (key) do update set value=excluded.value", &[&storage,&json!(value)])?;
                ("setting.change", value.chars().take(200).collect::<String>())
            } else {
                t.execute("delete from pp_setting where key=$1", &[&storage])?;
                ("setting.reset", String::new())
            };
            store::audit(&mut t,&u.username,action,key,&detail)?;
            t.commit()?;
            note(action,key);
            ok()
        }
        _ => deny(404, "Not found"),
    }
}
pub fn nodes(c: &mut crate::db::Conn, app: &App) -> Result<Vec<J>> {
    let mut v: Vec<J> = c.query("select name,address,roles,version,started_at,seen_at,seen_at > now() - interval '30 seconds' from pp_node order by name", &[])?.iter().map(|x| json!({ "name": x.get::<_, String>(0), "address": x.get::<_, String>(1), "roles": x.get::<_, String>(2), "version": x.get::<_, String>(3), "startedAt": x.get::<_, Time>(4), "seenAt": x.get::<_, Time>(5), "up": x.get::<_, bool>(6) })).collect();
    // Nodes the topology expects but that never started
    for t in &app.cfg.topology.nodes { if !v.iter().any(|n| n["name"] == t.name.as_str()) { v.push(json!({ "name": t.name, "address": format!("{}:{}", t.host, t.port), "roles": t.roles, "up": false })) } }
    Ok(v)
}
fn random(name: &str) -> String {
    // Even a one-character username must not occur in a temporary password.
    let first = name.to_ascii_lowercase().chars().next();
    // Preserve at least 32 random hexadecimal characters when adding class hints.
    let length = auth::policy().min_password.max(if auth::policy().classes > 0 { 36 } else { 16 });
    let mut p = String::new();
    if auth::policy().classes > 0 {
        for choices in ["AZ","az","09","!?"] { p.push(choices.chars().find(|x| Some(x.to_ascii_lowercase()) != first).unwrap()); }
    }
    while p.len() < length {
        p.extend(auth::token().chars().filter(|ch| Some(*ch) != first).take(length - p.len()));
    }
    p
}
/// The date an account stops working, as YYYY-MM-DD. Empty means never, and missing means no change.
fn expiry(j: &J) -> Result<Option<String>> {
    let Some(text) = j["expires"].as_str().map(str::trim) else { return Ok(None) };
    if text.is_empty() { return Ok(Some(String::new())) }
    let date = chrono::NaiveDate::parse_from_str(text, "%Y-%m-%d").ok().context("Enter the expiry date as YYYY-MM-DD")?;
    if date <= chrono::Utc::now().date_naive() { bail!("Choose an expiry date after today, or turn the account off") }
    Ok(Some(date.to_string()))
}
/// Catches slips of the pen. Whether mail arrives, only sending can tell
fn mailable(e: &str) -> Result<()> {
    let whole = e.split_once('@').is_some_and(|(a, b)| !a.is_empty() && !b.is_empty() && !b.contains('@')) && !e.contains(|c: char| c.is_whitespace() || c.is_control());
    if !e.is_empty() && !whole { bail!("Enter an email address like name@example.org") }
    Ok(())
}
const TURNED_OFF: &str = "active true to false";
/// Returns what changed, for the audit record: access in full, personal details by name only.
pub fn edit_user(c: &mut impl postgres::GenericClient, n: &str, j: &J) -> Result<Option<String>> {
    let read = "select jsonb_build_object('role',role,'active',active,'supervisor',coalesce(supervisor,''),'department',department,
        'firstName',first_name,'lastName',last_name,'email',email,'zone',zone,'expires',coalesce(expires_on::text,'')) from pp_user where username=$1 for update";
    let s = |k: &str| j[k].as_str().map(|s| s.trim().to_string());
    if s("role").is_some_and(|r| !matches!(r.as_str(), "user" | "designer" | "admin")) { bail!("Unknown role") }
    if let Some(parent) = s("supervisor").filter(|p| !p.is_empty()) {
        // Keeping a supervisor who has since been turned off is allowed, so their people can still be edited
        if c.query_opt("select 1 from pp_user where username=$1 and (active or username=(select supervisor from pp_user where username=$2))", &[&parent, &n])?.is_none() { bail!("Choose an active supervisor") }
        if c.query_opt("with recursive chain as (select username,supervisor from pp_user where username=$1 union select u.username,u.supervisor from pp_user u join chain c on u.username=c.supervisor) select 1 from chain where username=$2", &[&parent, &n])?.is_some() { bail!("That would create a loop in the organisation chart") }
    }
    if let Some(z) = s("zone").filter(|z| !z.is_empty()) { papillon_expr::zone::parse(&z)?; }
    // Account edits take turns, so two administrators can't each take away the other's lasting access at once
    c.execute("select pg_advisory_xact_lock(7271003)", &[])?;
    let Some(before) = c.query_opt(read, &[&n])?.map(|r| r.get::<_, J>(0)) else { return Ok(None) };
    // The form says what it was opened with. A value somebody else changed since then isn't put back unseen
    if let Some(k) = j["was"].as_object().into_iter().flatten().find_map(|(k, v)| (before.get(k).is_some_and(|b| b.as_str().unwrap_or("") != v.as_str().unwrap_or("")) && before[k] != j[k]).then_some(k)) {
        let what = match k.as_str() { "firstName" => "first name", "lastName" => "last name", "zone" => "time zone", "expires" => "expiry date", k => k };
        return crate::http::deny(409, &format!("Somebody else changed the {what} of {n} in the meantime. Close this, open it again and make your change once more"))
    }
    // The form sends the date back unchanged, and it may have passed
    let expires = if j["expires"] == before["expires"] { None } else { expiry(j)? };
    c.execute("update pp_user set first_name=coalesce($2,first_name), last_name=coalesce($3,last_name), email=coalesce($4,email), role=coalesce($5,role), active=coalesce($6,active), supervisor=case when $7::text is null then supervisor else nullif($7,'') end, department=coalesce($8,department), zone=coalesce($9,zone), expires_on=case when $10::text is null then expires_on else nullif($10,'')::date end where username=$1", &[&n, &s("firstName"), &s("lastName"), &s("email"), &s("role"), &j["active"].as_bool(), &s("supervisor"), &s("department"), &s("zone"), &expires])?;
    let after: J = c.query_one(read, &[&n])?.get(0);
    // Checked whenever this account stops being an active administrator with no expiry date: a new date, turning it off or a new role
    let lasting = |v: &J| v["role"] == "admin" && v["active"] == true && v["expires"] == "";
    if lasting(&before) && !lasting(&after) && !c.query_one("select exists(select from pp_user where role='admin' and active and expires_on is null)", &[])?.get::<_, bool>(0) {
        bail!("Keep at least one active administrator without an expiry date")
    }
    let text = |v: &J| v.as_str().map_or_else(|| v.to_string(), |s| if s.is_empty() { "none".into() } else { s.into() });
    Ok(Some(["role", "active", "expires", "supervisor", "department", "firstName", "lastName", "email", "zone"].iter().filter(|k| before[**k] != after[**k]).map(|k| {
        if matches!(*k, "firstName" | "lastName" | "email" | "zone") { format!("{k} changed") } else { format!("{k} {} to {}", text(&before[*k]), text(&after[*k])) }
    }).collect::<Vec<_>>().join(", ")))
}

/// Called inside the first-admin or browser sample transaction.
pub fn add_user(c: &mut crate::db::Conn, name: &str, first: &str, last: &str, email: &str, role: &str, pw: Option<&str>) -> Result<String> {
    insert_user(&mut **c, name, first, last, email, role, pw, "", "", None, &[], "system")
}
pub fn create_user(c: &mut crate::db::Conn, name: &str, first: &str, last: &str, email: &str, role: &str, pw: Option<&str>, department: &str, zone: &str, expires: Option<&str>, groups: &[String], actor: &str) -> Result<String> {
    let mut t = c.transaction()?;
    let password = insert_user(&mut t,name,first,last,email,role,pw,department,zone,expires,groups,actor)?;
    t.commit()?;
    Ok(password)
}
pub fn insert_user(t: &mut impl postgres::GenericClient, name: &str, first: &str, last: &str, email: &str, role: &str, pw: Option<&str>, department: &str, zone: &str, expires: Option<&str>, groups: &[String], actor: &str) -> Result<String> {
    if !zone.is_empty() { papillon_expr::zone::parse(zone)?; }
    if name.is_empty() || name.len() > 100 || !name.chars().all(|c| c.is_alphanumeric() || "._-@+".contains(c)) { bail!("Usernames can have letters, numbers and . _ - @ +") }
    if !matches!(role, "user" | "designer" | "admin") { bail!("The role must be user, designer or admin") }
    if t.query_opt("select 1 from pp_user where lower(username)=lower($1)", &[&name])?.is_some() { bail!("{name} already exists") }
    let p = pw.map(Into::into).unwrap_or_else(|| random(name));
    t.execute("insert into pp_user(username,password,first_name,last_name,email,role,must_change,department,zone) values ($1,$2,$3,$4,$5,$6,$7,$8,$9)", &[&name, &auth::hash_password(name, &p)?, &first, &last, &email, &role, &pw.is_none(), &department, &zone])?;
    let grp = if role == "user" { "SYSTEM_GROUP_ROLE_APPLICATION_USERS" } else { "SYSTEM_GROUP_ROLE_DESIGNERS" };
    t.execute("insert into pp_group_member values ($1,$2,false) on conflict do nothing", &[&grp, &name])?;
    store::audit(t, actor, "user-create", name, role)?;
    for i in groups { t.execute("insert into pp_group_member values ($1,$2,false) on conflict do nothing", &[i, &name])?; }
    if let Some(date) = expires {
        t.execute("update pp_user set expires_on=$2::text::date where username=$1", &[&name,&date])?;
        store::audit(t,actor,"account-expiry",name,date)?;
    }
    Ok(p)
}
pub fn reset(c: &mut crate::db::Conn, name: &str, pw: Option<&str>, actor: &str) -> Result<String> {
    let p = pw.map(Into::into).unwrap_or_else(|| random(name));
    let mut t = c.transaction()?;
    auth::replace_password(&mut t,name,&p,None,pw.is_none())?;
    t.execute("delete from pp_session where lower(username)=lower($1)", &[&name])?;
    t.execute("delete from pp_login where lower(username)=lower($1) and not ok", &[&name])?;
    store::audit(&mut t,actor,"password-reset",name,"")?;
    t.commit()?;
    Ok(p)
}
fn unlock(c: &mut impl postgres::GenericClient, name: &str) -> Result<()> {
    let p = auth::policy();
    // Clear address counts atomically with the account, retaining other users' own failures.
    c.execute("with cleared as (
        update pp_login set address_cleared=true where not ok and not blocked and not address_cleared
          and lower(username)<>lower($1) and ip<>'' and ip in (select pp_user_locks($1,$2,$3))
          and at > now() - make_interval(mins => $2)
    ) delete from pp_login where lower(username)=lower($1) and not ok", &[&name, &p.lockout_minutes, &p.max_failures])?;
    Ok(())
}
pub fn add_key(c: &mut crate::db::Conn, name: &str, user: &str, days: Option<i32>, actor: &str) -> Result<String> {
    if days.is_some_and(|n| !(1..=36500).contains(&n)) { bail!("Enter between 1 and 36500 days") }
    if name.trim().is_empty() { bail!("Name the key after what will use it") }
    let Some(r) = c.query_opt("select username from pp_user where lower(username)=lower($1) and active and (expires_on is null or expires_on>(now() at time zone 'UTC')::date)", &[&user])? else { bail!("There is no active user named {user}") };
    let k = format!("pp_{}", auth::token());
    let mut t = c.transaction()?;
    let id = uuid::Uuid::new_v4().to_string();
    t.execute("insert into pp_api_key(id,name,hash,username,expires) values ($1,$2,$3,$4,now() + make_interval(days => $5))", &[&id, &name, &auth::sha(&k), &r.get::<_, String>(0), &days])?;
    store::audit(&mut t,actor,"api-key-create",&id,user)?;
    t.commit()?;
    Ok(k)
}
pub fn revoke_key(c: &mut crate::db::Conn, id: &str, actor: &str) -> Result<bool> {
    let mut t = c.transaction()?;
    if t.execute("delete from pp_api_key where id=$1", &[&id])? == 0 { return Ok(false) }
    store::audit_or_alarm(&mut t,actor,"api-key-delete",id,"")?;
    t.commit()?;
    Ok(true)
}
