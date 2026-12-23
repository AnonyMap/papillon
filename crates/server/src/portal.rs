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

// Count a native IPv6 /64 together. IPv4-mapped addresses share the IPv4 bucket.
fn visitor(ip: &str) -> String {
    match ip.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V6(a)) => a.to_ipv4_mapped().map_or_else(|| {
            let s = a.segments();
            format!("{:x}:{:x}:{:x}:{:x}::/64", s[0], s[1], s[2], s[3])
        }, |v| v.to_string()),
        _ => ip.to_string(),
    }
}

impl RequestLimit {
    pub const fn new() -> Self { Self(Mutex::new(None)) }


    /// True when this address has made too many requests this minute.
    pub fn busy(&self, ip: &str, limit: u32) -> bool {
        let mut m = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let m = m.get_or_insert_with(HashMap::new);
        let now = Instant::now();
        let key = visitor(ip);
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

pub const FILE_LIMIT: usize = 10 * 1024 * 1024;

fn visitor_file(name: &str, bytes: &[u8]) -> Result<(String, String)> {
    if bytes.len() > FILE_LIMIT { return deny(413, "Choose a file up to 10 MB") }
    let (base, ext) = name.rsplit_once('.').context("Choose a PDF, PNG or JPEG")?;
    if base.trim().is_empty() || name.len() > 240 || name.contains(['/', '\\']) || name.chars().any(char::is_control) { bail!("Check the file name") }
    let ext = ext.to_ascii_lowercase();
    let valid = match ext.as_str() {
        "png" => bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
        "jpg" | "jpeg" => bytes.starts_with(b"\xff\xd8\xff"),
        "pdf" => bytes.starts_with(b"%PDF-"),
        _ => false,
    };
    if !valid { bail!("Choose a PDF, PNG or JPEG matching its extension") }
    Ok((base.to_owned(), ext))
}

#[cfg(not(target_arch = "wasm32"))]
fn verify(site: &str, secret: &str, token: &str, ip: &str) -> bool {
    !token.is_empty() && token.len() <= 16384 && crate::tls::http().redirects(0).timeout(Duration::from_secs(8)).build()
        .post("https://api.hcaptcha.com/siteverify")
        .send_form(&[("secret", secret), ("sitekey", site), ("response", token), ("remoteip", ip)])
        .ok().and_then(|r| r.into_json::<J>().ok()).is_some_and(|j| j["success"] == true)
}
#[cfg(target_arch = "wasm32")]
fn verify(_: &str, _: &str, _: &str, _: &str) -> bool { false }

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
            Ok(Resp::json(json!({ "name": p.name, "pages": pages, "uploads": p.data["uploads"], "captchaSite": p.data["captchaSite"], "logoUrl": p.data["logoUrl"],
                "cssProfile": crate::admin::profile(&mut app.pool.get()?, p.data["cssProfile"].as_str().unwrap_or(""))?,
                "accentColor": p.data["accentColor"], "headerBackgroundColor": p.data["headerBackgroundColor"], "backgroundColor": p.data["backgroundColor"] })))
        }
        (true, ["screen"]) => {
            let j = r.json()?;
            let page = j["page"].as_str().unwrap_or("");
            let pg = crate::store::list(&p.data["pages"], "url", page).context("There is no such page")?;
            let face = reg.get(pg["target"].as_str().unwrap_or("")).context("The page interface is missing")?;
            if let Some(site) = p.data["captchaSite"].as_str().filter(|s| !s.is_empty()) {
                let secret = crate::host::PHost::new(app, app.pool.get()?, user.clone())?.secret(&p.uuid, "captchaSecret");
                if !secret.is_some_and(|key| verify(site, &key, j["captcha"].as_str().unwrap_or(""), &r.ip)) {
                    return deny(403, "Complete the hCaptcha check and try again")
                }
            }
            let mut values = json!({});
            for name in pg["parameters"].as_array().into_iter().flatten().filter_map(J::as_str) {
                if let Some(v) = r.q(name) { values[name] = json!(v) }
            }
            let checked = p.data["captchaSite"].as_str().is_some_and(|s| !s.is_empty());
            Ok(Resp::json(tx(app, &user, |h| {
                h.in_portal.set(true);
                let out = crate::ui::open(h, &json!({ "kind": "portal", "portal": stub,
                    "page": page, "pageWidth": j["pageWidth"].as_u64(), "parameters": values, "portalVersion": p.version, "interfaceVersion": face.version }))?;
                // One solved check opens one form: keep its screen short-lived so it can't be replayed all day
                if checked { h.c.borrow_mut().execute("update pp_ui set once=true, expires=least(expires, now()+interval '30 minutes') where id=$1", &[&out["screen"].as_str().unwrap_or("")])?; }
                Ok(out)
            })?))
        }
        (true, ["upload"]) if p.data["uploads"] == true => {
            let id = r.header("x-portal-screen");
            Ok(Resp::json(tx(app, &user, |h| {
                let mut c = h.c.borrow_mut();
                let src: Option<J> = c.query_opt("select source from pp_ui where id=$1 and username=$2 and expires>now() for update", &[&id, &user.username])?.map(|r| r.get(0));
                if !src.is_some_and(|s| s["kind"] == "portal" && s["portal"] == *stub && s["portalVersion"] == p.version) {
                    return deny(404, "This page has expired. Reload it")
                }
                // Files already filed from this form count too, so submitting again doesn't reset the allowance
                let count: i64 = c.query_one("select count(*) from pp_document where portal_screen=$1 or from_portal=$1", &[&id])?.get(0);
                if r.parts.is_empty() || count + r.parts.len() as i64 > 5 { bail!("Upload up to five files per form") }
                // Refuse a visitor over the limit before anything is stored: with S3, a stored object outlives the rollback.
                // Checked again under the lock below, which decides
                let visitor = visitor(&r.ip);
                let files = r.parts.len() as i32;
const USAGE: &str = "select coalesce(sum(files),0), coalesce(sum(files) filter(where visitor=$2),0)
                    from pp_portal_upload where portal=$1 and uploaded > clock_timestamp()-interval '1 hour'";
                let over = |u: &postgres::Row| -> Option<&'static str> {
                    if u.get::<_,i64>(1) + i64::from(files) > 20 { Some("Upload up to 20 files per address per hour") }
                    else if u.get::<_,i64>(0) + i64::from(files) > 200 { Some("This form is receiving a lot of files. Try again later") } else { None } };
                if let Some(m) = over(&c.query_one(USAGE, &[&stub, &visitor])?) { return deny(429, m) }
                let mut stored = vec![];
                for part in &r.parts {
                    let (name, ext) = visitor_file(part.file.as_deref().unwrap_or(""), &part.bytes)?;
                    let doc = uuid::Uuid::new_v4().to_string();
                    crate::documents::insert_scoped(&app.cfg, &mut c, &doc, &name, &ext, None, &part.bytes, &user.username, Some(id))?;
                    if let Some(field) = r.q("field") { crate::ui::remember_upload(&mut c, &user.username, id, &field, &doc, &name)?; }
                    stored.push(json!({"id": doc, "name": part.file}));
                }
                // Serialize admission across nodes, including concurrent screens.
                // The charge rolls back with the upload if any part fails.
                c.execute("select pg_advisory_xact_lock(7271019,hashtext($1))", &[&stub])?;
                if let Some(m) = over(&c.query_one(USAGE, &[&stub, &visitor])?) { return deny(429, m) }
                c.execute("insert into pp_portal_upload(portal,visitor,files) values ($1,$2,$3)", &[&stub,&visitor,&files])?;
                Ok(json!(stored))
            })?))
        }
        (true, ["event"]) => {
            let j = r.json()?;
            Ok(Resp::json(tx(app, &user, |h| {
                // Only screens opened on this portal: the account's other screens stay out of reach
                let id = j["screen"].as_str().unwrap_or("");
                let src: Option<serde_json::Value> = h.c.borrow_mut().query_opt("select source from pp_ui where id=$1 and username=$2", &[&id, &h.user.username])?.map(|r| r.get(0));
                let Some(src) = src else {
                    // Submitted already: only the browser that sent it knows the screen and the key of its last press
                    return match crate::ui::answered(h, &j)? { Some(a) => Ok(a), None => deny(404, "This page has expired. Reload it") }
                };
                if src["kind"] != "portal" || src["portal"] != *stub { return deny(404, "This page has expired. Reload it") }
                h.portal_screen.replace(Some(id.to_string()));
                crate::ui::event(h, &j)
            })?))
        }
        _ => deny(404, "Not found"),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn visitor_files_require_size_signature_and_extension() {
        assert!(super::visitor_file("scan.PDF", b"%PDF-1.7").is_ok());
        assert!(super::visitor_file("scan.jpg", b"%PDF-1.7").is_err());
        assert!(super::visitor_file("scan.exe", b"%PDF-1.7").is_err());
        assert!(super::visitor_file("../scan.pdf", b"%PDF-1.7").is_err());
        assert!(super::visitor_file("scan.jpg", &vec![255; 10485761]).unwrap_err().to_string().contains("10 MB"));
    }
    #[test]
    fn each_address_gets_its_own_allowance() {
        assert_eq!(super::visitor("::ffff:127.0.0.1"), super::visitor("127.0.0.1"));
        assert_eq!(super::visitor("2001:db8::a"), super::visitor("2001:db8::b"));
        let ip = "test-portal-limit";
        assert!((0..3).all(|_| !super::HITS.busy(ip, 3)));
        assert!(super::HITS.busy(ip, 3));
        assert!(!super::HITS.busy("another-address", 3));
    }
}
