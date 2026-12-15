//! Portals: public pages anyone can open without signing in, as in Appian Portals.
//!
//! A portal's pages run as its service account, an active basic user an administrator chose, so visitors can do
//! exactly what that account can and no more. Screens are found by their random IDs and tied to the portal they
//! were opened on. Each address may only make so many requests a minute.
use crate::auth::User;
use crate::http::{deny, tx, Req, Resp};
use crate::App;
use anyhow::Result;
use serde_json::json;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

static HITS: Mutex<Option<HashMap<String, (Instant, u32)>>> = Mutex::new(None);

/// True when this address has made too many requests this minute.
fn busy(ip: &str, limit: u32) -> bool {
    let mut m = HITS.lock().unwrap_or_else(|e| e.into_inner());
    let m = m.get_or_insert_with(HashMap::new);
    let now = Instant::now();
    if m.len() > 100_000 { m.retain(|_, (t, _)| now.duration_since(*t) < Duration::from_secs(60)) }
    let e = m.entry(ip.to_string()).or_insert((now, 0));
    if now.duration_since(e.0) >= Duration::from_secs(60) { *e = (now, 0) }
    e.1 += 1;
    e.1 > limit
}

pub fn route(app: &'static App, r: &Req, seg: &[&str]) -> Result<Resp> {
    if busy(&r.ip, app.cfg.int("portal.requests-per-minute").max(1) as u32) { return Ok(Resp::json(json!({ "error": "Too many requests. Wait a minute and try again" })).code(429).with("retry-after", "60")) }
    let Some(stub) = seg.first() else { return deny(404, "There is no portal here") };
    let reg = app.store.fresh(&mut app.pool.get()?)?;
    let Some(p) = reg.of("portal").into_iter().find(|o| o.data["urlStub"].as_str() == Some(*stub) && o.data["published"] == true) else { return deny(404, "There is no portal here") };
    // Checked on every request: the account may have been changed since the portal was published
    let account = p.data["serviceAccount"].as_str().unwrap_or("");
    let user: Option<User> = crate::auth::load(&mut app.pool.get()?, account)?.filter(|u| u.role == "user");
    let Some(user) = user else { app.log.error(&format!("Portal {} has no usable service account ({account}), so it's closed", p.name)); return deny(503, "This portal isn't available right now") };
    let post = r.method == http::Method::POST;
    match (post, &seg[1..]) {
        (false, []) => Ok(Resp::json(json!({ "name": p.name, "pages": p.data["pages"].as_array().into_iter().flatten().map(|x| json!({ "name": x["name"], "url": x["url"] })).collect::<Vec<_>>() }))),
        (true, ["screen"]) => { let j = r.json()?; let page = j["page"].as_str().unwrap_or("").to_string(); Ok(Resp::json(tx(app, &user, |h| crate::ui::open(h, &json!({ "kind": "portal", "portal": stub, "page": page })))?)) }
        (true, ["event"]) => {
            let j = r.json()?;
            Ok(Resp::json(tx(app, &user, |h| {
                // Only screens opened on this portal: the account's other screens stay out of reach
                let id = j["screen"].as_str().unwrap_or("");
                let src: Option<serde_json::Value> = h.c.borrow_mut().query_opt("select source from pp_ui where id=$1 and username=$2", &[&id, &h.user.username])?.map(|r| r.get(0));
                if !src.is_some_and(|s| s["kind"] == "portal" && s["portal"] == *stub) { return deny(404, "This page has expired. Reload it") }
                crate::ui::event(h, &j)
            })?))
        }
        _ => deny(404, "Not found"),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn each_address_gets_its_own_allowance() {
        let ip = "test-portal-limit";
        assert!((0..3).all(|_| !super::busy(ip, 3)));
        assert!(super::busy(ip, 3));
        assert!(!super::busy("another-address", 3));
    }
}
