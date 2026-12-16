//! Portals: public pages anyone can open without signing in, as in Appian Portals.
//!
//! A portal's pages run as its service account, an active basic user an administrator chose, so visitors can do
//! exactly what that account can and no more. Screens are found by their random IDs and tied to the portal they
//! were opened on. Each address may only make so many requests a minute.
use crate::auth::User;
use crate::http::{deny, tx, Req, Resp};
use crate::App;
use anyhow::{bail, Context, Result};
use papillon_expr::Value;
use serde_json::{json, Value as J};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub struct RequestLimit(Mutex<Option<HashMap<String, (Instant, u32)>>>);
static HITS: RequestLimit = RequestLimit::new();

impl RequestLimit {
    pub const fn new() -> Self { Self(Mutex::new(None)) }


    /// True when this address has made too many requests this minute.
    pub fn busy(&self, ip: &str, limit: u32) -> bool {
        let mut m = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let m = m.get_or_insert_with(HashMap::new);
        let now = Instant::now();
        // One IPv6 network holds countless addresses, so count each /64 as one visitor
        let key = match ip.parse::<std::net::IpAddr>() {
            Ok(std::net::IpAddr::V6(a)) if a.to_ipv4_mapped().is_none() => { let s = a.segments(); format!("{:x}:{:x}:{:x}:{:x}::/64", s[0], s[1], s[2], s[3]) }
            _ => ip.to_string(),
        };
        if m.len() > 100_000 { m.retain(|_, (t, _)| now.duration_since(*t) < Duration::from_secs(60)) }
        // Still full of recent visitors: refuse new ones rather than grow without bound
        if m.len() > 100_000 && !m.contains_key(&key) { return true }
        let e = m.entry(key).or_insert((now, 0));
        if now.duration_since(e.0) >= Duration::from_secs(60) { *e = (now, 0) }
        e.1 = e.1.saturating_add(1);
        e.1 > limit
    }
}

/// Only explicitly selected, scalar interface inputs can come from the address.
pub fn parameters(page: &J, interface: &crate::store::Obj, values: &J) -> Result<(String, papillon_expr::value::Fields)> {
    let mut args = Vec::new();
    let mut fields = papillon_expr::value::Fields::new();
    let names = page["parameters"].as_array();
    if let Some(names) = names.filter(|v| !v.is_empty()) {
        let rule = interface.rule().context("Choose a page interface")?;
        for (index, (name, ty)) in rule.params.iter().enumerate() {
            if !names.iter().any(|n| n == name) { args.push("null()".to_string()); continue }
            let kind = ty.rsplit(['}', ':']).next().unwrap_or("").to_ascii_lowercase();
            let raw = values[name].as_str().unwrap_or("");
            if raw.len() > 2048 { bail!("URL parameter {name} is too long") }
            let bad = || anyhow::anyhow!("Invalid {kind} URL parameter {name}");
            let value = match kind.as_str() {
                "string" | "text" | "int" | "integer" | "long" | "double" | "decimal" | "boolean" | "date" if raw.is_empty() => Value::Null,
                "string" | "text" => Value::text(raw),
                "int" | "integer" | "long" => Value::Int(raw.parse().map_err(|_| bad())?),
                "double" | "decimal" => Value::Dec(raw.parse::<f64>().ok().filter(|v| v.is_finite()).ok_or_else(bad)?),
                "boolean" => Value::Bool(raw.to_ascii_lowercase().parse().map_err(|_| bad())?),
                "date" => Value::Date(raw.parse().map_err(|_| bad())?),
                _ => bail!("Choose a Text, Integer, Decimal, Boolean or Date input for {name}"),
            };
            // Generate only positional slots. Neither visitor text nor input names become code.
            let slot = format!("p{index}");
            args.push(format!("ri!{slot}"));
            fields.insert(slot, value);
        }
        if let Some(missing) = names.iter().filter_map(J::as_str).find(|name| !rule.params.iter().any(|(n, _)| n == name)) {
            bail!("URL parameter {missing} has no matching interface input")
        }
        if fields.len() != names.len() { bail!("Check the URL parameters against the page's interface inputs") }
    }
    Ok((args.join(", "), fields))
}

pub fn route(app: &'static App, r: &Req, seg: &[&str]) -> Result<Resp> {
    if HITS.busy(&r.ip, app.cfg.int("portal.requests-per-minute").max(1) as u32) { return Ok(Resp::json(json!({ "error": "Too many requests. Wait a minute and try again" })).code(429).with("retry-after", "60")) }
    let Some(stub) = seg.first() else { return deny(404, "There is no portal here") };
    let reg = app.store.fresh(&mut app.pool.get()?)?;
    let Some(p) = reg.of("portal").into_iter().find(|o| o.data["urlStub"].as_str() == Some(*stub) && o.data["published"] == true) else { return deny(404, "There is no portal here") };
    // Checked on every request: the account may have been changed since the portal was published
    let account = p.data["serviceAccount"].as_str().unwrap_or("");
    let user: Option<User> = crate::auth::load(&mut app.pool.get()?, account)?.filter(|u| u.role == "user");
    let Some(user) = user else { app.log.error(&format!("Portal {} has no usable service account ({account}), so it's closed", p.name)); return deny(503, "This portal isn't available right now") };
    let post = r.method == http::Method::POST;
    match (post, &seg[1..]) {
        (false, []) => {
            let pages: Vec<_> = p.data["pages"].as_array().into_iter().flatten().map(|pg| {
                let mut page = json!({ "name": pg["name"], "url": pg["url"] });
                for k in ["parameters", "hidden", "fullWidth"] { if !pg[k].is_null() { page[k] = pg[k].clone() } }
                page
            }).collect();
            Ok(Resp::json(json!({ "name": p.name, "pages": pages, "logoUrl": p.data["logoUrl"],
                "accentColor": p.data["accentColor"], "headerBackgroundColor": p.data["headerBackgroundColor"], "backgroundColor": p.data["backgroundColor"] })))
        }
        (true, ["screen"]) => {
            let j = r.json()?;
            let page = j["page"].as_str().unwrap_or("");
            let pg = crate::store::list(&p.data["pages"], "url", page).context("There is no such page")?;
            let face = reg.get(pg["target"].as_str().unwrap_or("")).context("The page interface is missing")?;
            let mut values = json!({});
            for name in pg["parameters"].as_array().into_iter().flatten().filter_map(J::as_str) {
                if let Some(v) = r.q(name) { values[name] = json!(v) }
            }
            Ok(Resp::json(tx(app, &user, |h| crate::ui::open(h, &json!({ "kind": "portal", "portal": stub,
                "page": page, "parameters": values, "portalVersion": p.version, "interfaceVersion": face.version })))?))
        }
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
        assert!((0..3).all(|_| !super::HITS.busy(ip, 3)));
        assert!(super::HITS.busy(ip, 3));
        assert!(!super::HITS.busy("another-address", 3));
    }
}
