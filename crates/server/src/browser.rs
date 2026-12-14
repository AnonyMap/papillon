//! Runs the server inside a web page, for the sample on GitHub Pages. `site/worker.js` calls
//! these functions. Requests and answers are a JSON head followed by raw bytes.
use crate::http::{answer, unescape, Part, Req};
use crate::{admin, config, db, deploy, log, proc, store, App};
use anyhow::{bail, Result};
use bytes::Bytes;
use serde_json::{json, Value as J};
use std::sync::OnceLock;

static APP: OnceLock<App> = OnceLock::new();
const PACKAGE: &[u8] = include_bytes!("../../../examples/equipment-requests.zip");
const DATA: &str = include_str!("../../../examples/equipment-requests.sql");
/// The same people as demo.sh: name, first name, last name, role, groups
const PEOPLE: &[(&str, &str, &str, &str, &[&str])] = &[
    ("admin", "", "", "admin", &[]), ("ana", "Ana", "Moreau", "user", &["EQ Users"]),
    ("ben", "Ben", "Okafor", "user", &["EQ Approvers", "EQ Users"]), ("dee", "Dee", "Larsen", "designer", &[])];

fn app() -> Result<&'static App> {
    if let Some(a) = APP.get() { return Ok(a) }
    let cfg = config::Config::load()?;
    let log = log::Log::new(&cfg.log_dir(), true);
    db::migrate(&db::Pool)?;
    store::seed(&db::Pool)?;
    let a = APP.get_or_init(|| App { cfg, pool: db::Pool, store: Default::default(), log, draining: Default::default(), requests: Default::default(), request_ms: Default::default() });
    crate::beat(a)?;
    Ok(a)
}
/// Adds the sample application, unless this browser already has it.
fn sample(a: &'static App) -> Result<()> {
    let mut c = a.pool.get()?;
    if c.query_one("select count(*) from pp_user", &[])?.get::<_, i64>(0) > 0 { return Ok(()) }
    c.batch_execute("begin")?;
    let r = (|| {
        let o = deploy::run(a, &mut c, PACKAGE, None, "admin", true)?;
        if o.failed > 0 { bail!("the sample application didn't import: {}", o.log) }
        for (name, first, last, role, groups) in PEOPLE {
            let email = if first.is_empty() { String::new() } else { format!("{name}@example.com") };
            admin::add_user(&mut c, name, first, last, &email, role, Some("papillon-demo"))?;
            for g in *groups { c.execute("insert into pp_group_member select uuid,$2,false from pp_object where kind='group' and name=$1 on conflict do nothing", &[g, name])?; }
        }
        Ok(c.batch_execute(&format!("{DATA}; reset search_path"))?)
    })();
    c.batch_execute(if r.is_ok() { "commit" } else { "rollback" })?;
    r
}

/// Gives the page memory to write a request into. `request` takes it back.
#[no_mangle]
pub extern "C" fn alloc(n: usize) -> *mut u8 { Box::into_raw(vec![0u8; n].into_boxed_slice()) as *mut u8 }
/// Reads a head length, the head, then the body. Returns a pointer to the answer: its length, then the same layout.
/// # Safety
/// `p` must come from `alloc(n)` and not be used again.
#[no_mangle]
pub unsafe extern "C" fn request(p: *mut u8, n: usize) -> *const u8 {
    let b = Bytes::from(Box::from_raw(std::ptr::slice_from_raw_parts_mut(p, n)));
    let (head, body) = handle(b).unwrap_or_else(|e| (json!({ "code": 500, "headers": [["content-type", "application/json"]] }), json!({ "error": format!("{e:#}") }).to_string().into_bytes()));
    let head = head.to_string();
    static OUT: std::sync::Mutex<Vec<u8>> = std::sync::Mutex::new(vec![]);
    let mut o = OUT.lock().unwrap();
    o.clear();
    for n in [8 + head.len() + body.len(), head.len()] { o.extend((n as u32).to_le_bytes()) }
    o.extend(head.as_bytes()); o.extend(body);
    o.as_ptr()
}
fn handle(b: Bytes) -> Result<(J, Vec<u8>)> {
    let n = 4 + u32::from_le_bytes(b[..4].try_into()?) as usize;
    let j: J = serde_json::from_slice(&b[4..n])?;
    let a = app()?;
    match j["do"].as_str() {
        Some("sample") => { sample(a)?; return Ok((json!({ "code": 200, "headers": [] }), vec![])) }
        // What an engine node does all the time: timers, waiting steps and email
        Some("work") => { while proc::work(a)? {} if j["beat"] == true { crate::beat(a)? } return Ok((json!({ "code": 200, "headers": [] }), vec![])) }
        _ => {}
    }
    let s = |k: &str| j[k].as_str().unwrap_or("").to_string();
    let mut headers = ::http::HeaderMap::new();
    for h in j["headers"].as_array().into_iter().flatten() { headers.append(::http::HeaderName::try_from(h[0].as_str().unwrap_or(""))?, h[1].as_str().unwrap_or("").parse()?); }
    let (mut at, mut parts) = (n, vec![]);
    for p in j["parts"].as_array().into_iter().flatten() {
        let end = at + p["size"].as_u64().unwrap_or(0) as usize;
        parts.push(Part { name: p["name"].as_str().unwrap_or("").into(), file: p["file"].as_str().map(Into::into), bytes: b.slice(at..end) });
        at = end;
    }
    let r = answer(a, &Req { method: s("method").parse()?, path: unescape(&s("path"), false), query: s("query"), headers, body: b.slice(at..), parts, ip: "127.0.0.1".into() });
    Ok((json!({ "code": r.code, "headers": r.headers }), r.body))
}
