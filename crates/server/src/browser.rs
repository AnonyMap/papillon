//! Runs the server inside a web page, for the sample on GitHub Pages. `site/worker.js` calls
//! these functions. Requests and answers are a JSON head followed by raw bytes.
use crate::http::{answer, unescape, Part, Req};
use crate::{admin, config, db, deploy, log, proc, store, App};
use anyhow::{bail, Result};
use bytes::Bytes;
use serde_json::{json, Value as J};
use std::cell::Cell;
use std::sync::OnceLock;
use std::time::Instant;

static APP: OnceLock<App> = OnceLock::new();
thread_local! { static LAST_CLEANUP: Cell<Option<Instant>> = const { Cell::new(None) }; }

/// A sample application: its name, package, data, and its people: name, first name, last name, role, groups.
/// The first person tells whether a browser already has it, so one added later reaches people who visited before.
type Sample = (&'static str, &'static [u8], &'static str, &'static [(&'static str, &'static str, &'static str, &'static str, &'static [&'static str])]);
const SAMPLES: &[Sample] = &[
    ("Equipment Requests", include_bytes!("../../../examples/equipment-requests.zip"), include_str!("../../../examples/equipment-requests.sql"), &[
        ("ana", "Ana", "Moreau", "user", &["EQ Users"]), ("ben", "Ben", "Okafor", "user", &["EQ Approvers", "EQ Users"]),
        ("dee", "Dee", "Larsen", "designer", &[]), ("admin", "", "", "admin", &[])]),
    ("Building Compliance", include_bytes!("../../../examples/building-compliance.zip"), include_str!("../../../examples/building-compliance.sql"), &[
        ("carla", "Carla", "Mendes", "user", &["BC Compliance Officers"]), ("ivan", "Ivan", "Petrov", "user", &["BC Inspectors"]),
        ("nora", "Nora", "Quinn", "user", &["BC Inspectors"]), ("sam", "Sam", "Adeyemi", "user", &["BC Site Managers"]),
        ("mia", "Mia", "Novak", "user", &["BC Site Managers"]), ("erin", "Erin", "Walsh", "user", &["BC Structural Engineers"]),
        ("fred", "Fred", "Lund", "user", &["BC Fire Safety"])]),
    ("Ledger Lane", include_bytes!("../../../examples/ledger-lane.zip"), "", &[
        ("ellis", "Ellis", "", "user", &["LL Clerks"])]),
    ("Dispatch", include_bytes!("../../../examples/dispatch.zip"), "", &[
        ("remy", "Remy", "", "user", &["DS Viewers"])]),
    ("Night Orchard", include_bytes!("../../../examples/night-orchard.zip"), "", &[
        ("stargazer", "", "", "user", &["NO Visitors"])]),
    ("Tideworks", include_bytes!("../../../examples/tideworks.zip"), include_str!("../../../examples/tideworks.sql"), &[
        ("ira", "Ira", "", "user", &["TW Operators"])]),
    ("Pressroom", include_bytes!("../../../examples/pressroom.zip"), "", &[
        ("printer", "", "", "user", &["PR Readers"])]),
    ("Northline", include_bytes!("../../../examples/northline.zip"), include_str!("../../../examples/northline.sql"), &[
        ("bulletin", "", "", "user", &["NL Readers"])]),
    ("Common Ground", include_bytes!("../../../examples/common-ground.zip"), include_str!("../../../examples/common-ground.sql"), &[
        ("val", "Val", "Singh", "user", &["GF Trustees"]), ("jo", "Jo", "Park", "user", &["GF Neighbors"]),
        ("lou", "Lou", "Silva", "user", &["GF Finance"]), ("intake", "", "", "user", &["GF Intake"])]),
    ("Case Management", include_bytes!("../../../examples/case-management.zip"), include_str!("../../../examples/case-management.sql"), &[
        ("rita", "Rita", "Gomez", "user", &["CM Requesters"]), ("nate", "Nate", "Osei", "user", &["CM North Team"]),
        ("wendy", "Wendy", "Shah", "user", &["CM Maintenance"]), ("maria", "Maria", "Costa", "user", &["CM Facilities"])]),
];

fn app() -> Result<&'static App> {
    if let Some(a) = APP.get() { return Ok(a) }
    let cfg = config::Config::load()?;
    let log = log::Log::new(&cfg.log_dir(), true);
    db::migrate(&db::Pool, &log)?;
    store::seed(&db::Pool)?;
    let a = APP.get_or_init(|| App { cfg, pool: db::Pool, store: Default::default(), log, draining: Default::default(), requests: Default::default(), request_ms: Default::default() });
    crate::beat(a)?;
    Ok(a)
}
/// Adds each sample application this browser doesn't have yet.
fn sample(a: &'static App) -> Result<()> {
    let mut c = a.pool.get()?;
    for (app, package, data, people) in SAMPLES {
        if c.query_one("select count(*) from pp_user where username=$1", &[&people[0].0])?.get::<_, i64>(0) > 0 { continue }
        // Each file has its own transaction or none; this one holds the whole sample
        let data = data.lines().filter(|l| !matches!(l.trim(), "begin;" | "commit;")).collect::<Vec<_>>().join("\n");
        c.batch_execute("begin")?;
        let r = (|| {
            let o = deploy::run(a, &mut c, package, None, "admin", true, "sample", vec![], None)?;
            if o.failed > 0 { bail!("{app} didn't import: {}", o.log) }
            for (name, first, last, role, groups) in *people {
                if c.query_one("select count(*) from pp_user where username=$1", &[name])?.get::<_, i64>(0) > 0 { continue }
                let email = if first.is_empty() { String::new() } else { format!("{name}@example.com") };
                admin::add_user(&mut c, name, first, last, &email, role, Some("papillon-demo"))?;
                for g in *groups { c.execute("insert into pp_group_member select uuid,$2,false from pp_object where kind='group' and name=$1 on conflict do nothing", &[g, name])?; }
            }
            // Only on first import into this browser. Leave subsequent Designer edits alone.
            if let Some((name, account)) = match *app {
                "Northline" => Some(("Northline", "bulletin")),
                "Night Orchard" => Some(("Night Orchard", "stargazer")),
                "Pressroom" => Some(("Pressroom", "printer")),
                "Common Ground" => Some(("Common Ground Fund", "intake")),
                _ => None,
            } {
                let row = c.query_one("select uuid,path,data,version from pp_object where kind='portal' and name=$1 and not deleted", &[&name])?;
                let mut portal: J = row.get(2);
                portal["published"] = json!(true);
                portal["serviceAccount"] = json!(account);
                let xml = papillon_package::new::portal(&row.get::<_, String>(0), name, "", &portal)?;
                store::save_xml(&mut *c, &row.get::<_, String>(1), &xml, "admin", Some(row.get(3)))?;
            }
            if *app == "Common Ground" {
                let profiles = json!({"revision":1, "default":"", "profiles":[
                    {"name":"Ground Editorial", "font":"Georgia", "size":"18px", "headingWeight":"700"},
                    {"name":"Ground Office", "font":"system-ui", "size":"16px", "headingWeight":"700"}
                ]});
                c.execute("insert into pp_setting(key,value) values('css-profiles',$1) on conflict do nothing", &[&profiles])?;
            }
            Ok(c.batch_execute(&format!("{data}; reset search_path"))?)
        })();
        c.batch_execute(if r.is_ok() { "commit" } else { "rollback" })?;
        r?;
    }
    Ok(())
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
        Some("work") => {
            while proc::work(a, true)? {}
            if j["beat"] == true { crate::beat(a)? }
            // One synchronous worker serves all tabs. Use elapsed time because
            // browsers can suspend the three-second timer in the background.
            if LAST_CLEANUP.get().is_none_or(|t| t.elapsed().as_secs() >= 300) {
                LAST_CLEANUP.set(Some(Instant::now()));
                proc::cleanup(&mut a.pool.get()?, &a.cfg)?;
            }
            return Ok((json!({ "code": 200, "headers": [] }), vec![]))
        }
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
