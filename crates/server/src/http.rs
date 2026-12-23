//! HTTP: sign-in, routing, the deployment API, Web APIs and health.
//! `web` listens on the network and passes requests here.
use crate::auth::{self, Level, Login, User};
use crate::host::PHost;
use crate::{admin, deploy, studio, ui, App};
use anyhow::{anyhow, Context, Result};
use ::http::{HeaderMap, Method};
use bytes::Bytes;
use papillon_expr::value::Fields;
use papillon_expr::{Ctx, Env, Value};
use serde_json::{json, Value as J};
use std::sync::atomic::Ordering;

#[derive(Debug)]
pub struct Http(pub u16, pub String);
impl std::fmt::Display for Http { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { f.write_str(&self.1) } }
impl std::error::Error for Http {}
pub fn deny<T>(code: u16, m: impl Into<String>) -> Result<T> { Err(anyhow!(Http(code, m.into()))) }

pub struct Part { pub name: String, pub file: Option<String>, pub bytes: Bytes }
pub struct Req { pub method: Method, pub path: String, pub query: String, pub headers: HeaderMap, pub body: Bytes, pub parts: Vec<Part>, pub ip: String }
impl Req {
    pub fn header(&self, k: &str) -> &str { self.headers.get(k).and_then(|v| v.to_str().ok()).unwrap_or("") }
    pub fn json(&self) -> Result<J> { if self.body.is_empty() { return Ok(json!({})) } serde_json::from_slice(&self.body).map_err(|e| anyhow!(Http(400, format!("The request isn't valid JSON: {e}")))) }
    pub fn q(&self, k: &str) -> Option<String> { query(&self.query).into_iter().find(|(a, _)| a == k).map(|x| x.1) }
    fn part(&self, n: &str) -> Option<&Part> { self.parts.iter().find(|p| p.name == n) }
    pub fn base(&self, app: &App) -> String { let u = app.cfg.get("server.url"); if u.is_empty() { format!("http://{}", self.header("host")) } else { u.trim_end_matches('/').into() } }
}
pub fn unescape(s: &str, plus: bool) -> String {
    let b = s.as_bytes(); let (mut o, mut i) = (vec![], 0);
    while i < b.len() { match b[i] { b'%' if i + 2 < b.len() + 0 && s.get(i + 1..i + 3).is_some_and(|h| u8::from_str_radix(h, 16).is_ok()) => { o.push(u8::from_str_radix(&s[i + 1..i + 3], 16).unwrap()); i += 3 } b'+' if plus => { o.push(b' '); i += 1 } c => { o.push(c); i += 1 } } }
    String::from_utf8_lossy(&o).into_owned()
}
fn query(q: &str) -> Vec<(String, String)> { q.split('&').filter(|p| !p.is_empty()).map(|p| { let (k, v) = p.split_once('=').unwrap_or((p, "")); (unescape(k, true), unescape(v, true)) }).collect() }

pub struct Resp { pub code: u16, pub headers: Vec<(String, String)>, pub body: Vec<u8> }
impl Resp {
    pub fn json(j: J) -> Self { Resp::bytes("application/json", j.to_string().into_bytes()) }
    pub fn text(t: impl Into<String>) -> Self { Resp::bytes("text/plain; charset=utf-8", t.into().into_bytes()) }
    pub fn bytes(ty: &str, body: Vec<u8>) -> Self { Resp { code: 200, headers: vec![("content-type".into(), ty.into())], body } }
    pub fn with(mut self, k: &str, v: impl Into<String>) -> Self { self.headers.push((k.into(), v.into())); self }
    pub fn code(mut self, c: u16) -> Self { self.code = c; self }
    pub fn file(self, name: &str) -> Self { let safe: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || "-_. ".contains(c) { c } else { '_' }).collect(); self.with("content-disposition", format!("attachment; filename=\"{safe}\"")) }
}

/// The text of a script the pages use, or nothing.
pub fn script(name: &str) -> &'static str { WEB.iter().find(|w| w.0 == name).map_or("", |w| w.2) }
const WEB: &[(&str, &str, &str)] = &[
    ("tour.css", "text/css", include_str!("../../../web/tour.css")),
    ("tour.js", "text/javascript", include_str!("../../../web/tour.js")),
    ("app.css", "text/css", include_str!("../../../web/app.css")),
    ("terms.js", "text/javascript", include_str!("../../../web/terms.js")),
    ("core.js", "text/javascript", include_str!("../../../web/core.js")),
    ("render.js", "text/javascript", include_str!("../../../web/render.js")),
    ("styled.js", "text/javascript", include_str!("../../../web/styled.js")),
    ("run.js", "text/javascript", include_str!("../../../web/run.js")),
    ("studio.js", "text/javascript", include_str!("../../../web/studio.js")),
    ("plan.js", "text/javascript", include_str!("../../../web/plan.js")),
    ("plan-diff.js", "text/javascript", include_str!("../../../web/plan-diff.js")),
    ("views.js", "text/javascript", include_str!("../../../web/views.js")),
    ("insight-dates.js", "text/javascript", include_str!("../../../web/insight-dates.js")),
    ("insights.js", "text/javascript", include_str!("../../../web/insights.js")),
    ("source.js", "text/javascript", include_str!("../../../web/source.js")),
    ("designer.js", "text/javascript", include_str!("../../../web/designer.js")),
    ("objects.js", "text/javascript", include_str!("../../../web/objects.js")),
    ("components.js", "text/javascript", include_str!("../../../web/components.js")),
    ("docs.js", "text/javascript", include_str!("../../../web/docs.js")),
    ("expr.js", "text/javascript", include_str!("../../../web/expr.js")),
    ("modeler.js", "text/javascript", include_str!("../../../web/modeler.js")),
    ("admin.js", "text/javascript", include_str!("../../../web/admin.js")),
    ("logo.svg", "image/svg+xml", include_str!("../../../web/logo.svg")),
];
const INDEX: &str = include_str!("../../../web/index.html");

/// Answers one request. A bug in a request must not stop the node.
pub fn answer(app: &'static App, r: &Req) -> Resp {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| route(app, r))).unwrap_or_else(|_| Err(anyhow!(Http(500, "Something went wrong. The server log has the details".into())))).unwrap_or_else(|e| failure(app, &r.path, e))
}
pub(crate) fn pressure(app: &App, p: crate::db::Pressure, path: &str, e: &anyhow::Error) -> Resp {
    app.log.incident(p.cause, &p.detail(path, e), true);
    let r = Resp::json(json!({"error":p.message})).code(p.status);
    if p.status == 503 { r.with("retry-after", "2") } else { r }
}
fn failure(app: &App, path: &str, e: anyhow::Error) -> Resp {
    crate::store::note_failure(&e);
    if let Some(p) = crate::db::pressure(&e) { return pressure(app, p, path, &e) }
    if let Some(Http(c, m)) = e.downcast_ref::<Http>() { if *c >= 500 { app.log.error(&format!("{path}: {m}")) } return Resp::json(json!({ "error": m })).code(*c) }
    if let Some(db) = e.downcast_ref::<postgres::Error>().and_then(|p| p.as_db_error()) {
        #[cfg(not(target_arch = "wasm32"))]
        let code = db.code().code();
        #[cfg(target_arch = "wasm32")]
        let code = db.code();
        // Not a 409, which would close the form: the person can change the value and send it again
        if let Some(message) = crate::db::conflict(code) {
            app.log.warn(&format!("{path}: {}", db.message()));
            let r = Resp::json(json!({"error":message}));
            // Nothing was saved and the same request can work in a moment: the browser sends it again by itself
            return if code.starts_with("23") { r.code(400) } else { r.code(503).with("retry-after", "1") }
        }
        if code == "PP409" {
            return Resp::json(json!({"error":db.message()})).code(409)
        }
        // Text with a character that PostgreSQL can't hold, U+0000
        if code == "22021" || code == "22P05" { return Resp::json(json!({"error":"This contains a character that can't be saved. Remove it and try again"})).code(400) }
    }
    if let Some(code) = crate::db::failed(&e) {
        app.log.error(&format!("{path}: {e:#}"));
        let r = Resp::json(json!({ "error": "The database had a problem with this request. The server log has the details" })).code(code);
        return if code == 503 { r.with("retry-after", "2") } else { r };
    }
    Resp::json(json!({ "error": format!("{e:#}"), "at": e.downcast_ref::<papillon_expr::ExprError>().and_then(|x| x.span).map(|s| [s.0, s.1]) })).code(400)
}

fn cookie(r: &Req) -> Option<String> { r.headers.get_all("cookie").iter().filter_map(|v| v.to_str().ok()).flat_map(|v| v.split(';')).find_map(|p| p.trim().strip_prefix("papillon_session=").map(Into::into)) }
/// Who is asking, from an API key or a browser session. The second value is the session's CSRF token.
fn who(app: &App, r: &Req) -> Result<Option<(User, Option<String>)>> {
    let key = if !r.header("appian-api-key").is_empty() { r.header("appian-api-key") } else { r.header("authorization").strip_prefix("Bearer ").unwrap_or("") };
    let mut c = app.pool.get()?;
    if !key.is_empty() {
        if let Some(u) = auth::api_key(&mut c, key)? { return Ok(Some((u, None))) }
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(u) = crate::sso::api_token(app, &mut c, key).map_err(|e| anyhow!(Http(401, format!("{e:#}"))))? { return Ok(Some((u, None))) }
        return Ok(None)
    }
    Ok(match cookie(r) { Some(t) => auth::session(&mut c, &t, r.header("x-idle") == "1")?.map(|(u, c)| (u, Some(c))), None => None })
}
/// Whether a request carries a session, key or password that is good now. Asked before a large request is read.
pub fn known(app: &App, r: &Req) -> Result<bool> {
    #[cfg(not(target_arch = "wasm32"))]
    if r.path.starts_with("/suite/scim/") { return crate::scim::signed(app, r) }
    if let Some((n, p)) = basic(r).filter(|_| r.path.starts_with("/suite/webapi/")) {
        return Ok(matches!(auth::login(&mut app.pool.get()?, &n, &p, &r.ip, auth::Purpose::Basic)?, Login::Ok { .. }))
    }
    match who(app, r) { Ok(u) => Ok(u.is_some()), Err(e) if e.downcast_ref::<Http>().is_some_and(|h| h.0 == 401) => Ok(false), Err(e) => Err(e) }
}
fn basic(r: &Req) -> Option<(String, String)> {
    use base64::Engine;
    let text = base64::engine::general_purpose::STANDARD.decode(r.header("authorization").strip_prefix("Basic ")?).ok()?;
    String::from_utf8(text).ok()?.split_once(':').map(|(n, p)| (n.into(), p.into()))
}
/// Runs `f` in one transaction: everything it does is kept, or nothing is.
pub fn tx<T>(app: &App, u: &User, f: impl FnOnce(&PHost) -> Result<T>) -> Result<T> { let h = PHost::new(app, app.pool.get()?, u.clone())?; h.begin()?; let r = f(&h)?; h.commit()?; Ok(r) }

fn route(app: &'static App, r: &Req) -> Result<Resp> {
    let seg: Vec<&str> = r.path.split('/').filter(|s| !s.is_empty()).collect();
    let get = r.method == Method::GET || r.method == Method::HEAD;
    // PostgreSQL can't hold this character, and no name or ID here has it
    if r.path.contains('\0') || unescape(&r.query, true).contains('\0') { return deny(400, "This address isn't valid") }
    match seg.as_slice() {
        #[cfg(not(target_arch = "wasm32"))]
        [] if get && std::env::var_os("PAPILLON_DEMO_IMAGES").is_some() =>
            return Ok(Resp::bytes("text/html; charset=utf-8", include_bytes!("../../../web/tour.html").to_vec())),
        #[cfg(not(target_arch = "wasm32"))]
        ["images", file] if get && std::env::var_os("PAPILLON_DEMO_IMAGES").is_some()
            && matches!(*file, "fund.png" | "rail.png" | "pressroom.png" | "orchard.png" | "tide.png" | "invoice-manual.png" | "county.png" | "tutorial-form.png") =>
            return Ok(Resp::bytes("image/png", std::fs::read(std::path::Path::new(&std::env::var("PAPILLON_DEMO_IMAGES")?).join(file))?)),
        [] => return Ok(Resp::text("").code(302).with("location", "/suite/")),
        ["health", "ready"] => return Ok(ready(app)),
        ["metrics"] => {
            let allow = app.cfg.get("metrics.allow");
            if !allow.trim().is_empty() && !crate::cidr::listed(&r.ip, allow) { return deny(403, "Metrics are only for the monitoring system") }
            return metrics(app)
        }
        ["suite", "static", f] => return WEB.iter().find(|w| w.0 == *f).map(|w| Resp::bytes(w.1, w.2.into()).with("cache-control", "no-cache")).map_or_else(|| deny(404, "Not found"), Ok),
        ["suite", "api", "login"] if r.method == Method::POST => return sign_in(app, r),
        ["suite", "api", "branding", "logo", hash] if get => {
            static LOGOS: crate::portal::RequestLimit = crate::portal::RequestLimit::new();
            if LOGOS.busy(&r.ip, app.cfg.int("branding.logo-requests-per-minute").max(1) as u32) {
                return Ok(Resp::json(json!({"error":"Too many logo requests. Try again in a minute"})).code(429).with("retry-after", "60"))
            }
            return admin::logo(&mut app.pool.get()?, hash)
        }
        ["suite", "api", endpoint @ ("marking" | "boot")] if get => {
            let mut c = app.pool.get()?;
            let t = app.cfg.effective(&mut c, "marking.text")?;
            let marking = if t.trim().is_empty() { json!(null) } else { json!({ "text": t.trim(), "background": app.cfg.effective(&mut c, "marking.background")?, "color": app.cfg.effective(&mut c, "marking.color")? }) };
            if *endpoint == "marking" { return Ok(Resp::json(marking)) }
            return Ok(Resp::json(json!({ "marking": marking, "terminology": app.cfg.effective(&mut c, "ui.terminology")? })))
        }
        ["suite", "api", "branding"] if get => return Ok(Resp::json(admin::branding(&mut app.pool.get()?)?)),
        ["suite", "api", "login", "options"] if get => {
            let mut c = app.pool.get()?;
            let mut o = crate::sso::options(&mut c, app.cfg.on("login.passwords"))?;
            if let Some(n) = notice(app, &mut c)? { o["notice"] = n; }
            return Ok(Resp::json(o));
        }
        #[cfg(not(target_arch = "wasm32"))]
        ["suite", "auth", rest @ ..] if get || (r.method == Method::POST && rest == ["saml", "acs"]) => return crate::sso::route(app, r, rest),
        ["suite", "deployment-management", v, rest @ ..] => return deployments(app, r, v, rest),
        ["suite", "webapi", rest @ ..] => return web_api(app, r, &rest.join("/")),
        ["suite", "scim", "v2", rest @ ..] => return crate::scim::route(app, r, rest),
        ["suite", "portal-api", rest @ ..] => return crate::portal::route(app, r, rest),
        ["suite", "portal", ..] if get => return Ok(Resp::bytes("text/html; charset=utf-8", INDEX.into()).with("content-security-policy", "default-src 'self'; script-src 'self' https://hcaptcha.com https://*.hcaptcha.com; connect-src 'self' https://hcaptcha.com https://*.hcaptcha.com; img-src 'self' data: https:; style-src 'self' 'unsafe-inline' https://hcaptcha.com https://*.hcaptcha.com; frame-src 'self' https:; media-src 'self' https:; frame-ancestors 'self'; base-uri 'none'; form-action 'self'; object-src 'none'")),
        ["suite", "api", ..] => {}
        ["suite", ..] if get => return Ok(Resp::bytes("text/html; charset=utf-8", INDEX.into())),
        _ => return deny(404, "Not found"),
    }
    let Some((u, csrf)) = who(app, r)? else { return deny(401, "Please sign in") };
    if let (false, Some(t)) = (get, &csrf) { if r.header("x-csrf") != t { return deny(403, "This page is out of date. Reload it and try again") } }
    let rest = &seg[2..];
    if u.must_change && !matches!(rest, ["me"] | ["logout"] | ["password"]) { return deny(403, "Choose a new password first") }
    let ok = || Ok(Resp::json(json!({ "ok": true })));
    match (r.method.as_str(), rest) {
        #[cfg(not(target_arch = "wasm32"))]
        (_, ["oauth", path @ ..]) => crate::oauth::route(&PHost::new(app, app.pool.get()?, u.clone())?, r, path, csrf.as_deref()),
        ("GET", ["me"]) => {
            let info = if csrf.is_some() { previous_login(app,&cookie(r).unwrap_or_default())? } else { J::Null };
            let left = match (&csrf, cookie(r)) { (Some(_), Some(t)) => auth::left(&mut app.pool.get()?, &t, u.admin())?, _ => None };
            Ok(Resp::json(json!({ "signIn": info, "idleSeconds": left.map(|l| l.0), "endsSeconds": left.map(|l| l.1), "user": u, "csrf": csrf, "twoStep": cfg!(not(target_arch = "wasm32")), "oauth": cfg!(not(target_arch = "wasm32")), "idleMinutes": if u.admin() { auth::policy().admin_idle } else { auth::policy().idle }, "version": env!("CARGO_PKG_VERSION") }))) },
        ("POST", ["logout", "others"]) => {
            let (Some(_), Some(token)) = (csrf, cookie(r)) else { return deny(403, "Sign in with a browser session") };
            let mut c = app.pool.get()?;
            let mut t = c.transaction()?;
            t.execute("delete from pp_session where lower(username)=lower($1) and hash<>$2", &[&u.username, &auth::sha(&token)])?;
            crate::store::audit_or_alarm(&mut t,&u.username,"logout-others","","")?;
            t.commit()?;
            app.log.audit(&u.username, &r.ip, "logout-others", &u.username);
            ok()
        }
        ("POST", ["logout"]) => {
            let mut c = app.pool.get()?;
            #[cfg_attr(target_arch = "wasm32", allow(unused_mut))]
            let mut away: Option<String> = None;
            if let Some(t) = cookie(r) {
                // Signing out of Papillon also signs out of the identity provider, when it offers that
                #[cfg(not(target_arch = "wasm32"))]
                { away = crate::sso::sign_out(app, r, &mut c, &t).unwrap_or_else(|e| { app.log.warn(&format!("signing out at the identity provider: {e:#}")); None }); }
                let mut tx = c.transaction()?;
                tx.execute("delete from pp_session where hash=$1", &[&auth::sha(&t)])?;
                crate::store::audit_or_alarm(&mut tx,&u.username,"logout","","")?;
                tx.commit()?;
                app.log.audit(&u.username, &r.ip, "logout", "");
            }
            Ok(Resp::json(json!({ "ok": true, "redirect": away })).with("set-cookie", "papillon_session=; Path=/suite; Max-Age=0"))
        }
        ("GET", ["task-email"]) => Ok(Resp::json(json!({"enabled":app.pool.get()?.query_one("select task_email from pp_user where username=$1", &[&u.username])?.get::<_, bool>(0)}))),
        ("POST", ["task-email"]) => {
            let enabled = r.json()?["enabled"].as_bool().context("Choose whether to receive task emails")?;
            app.pool.get()?.execute("update pp_user set task_email=$1 where username=$2", &[&enabled, &u.username])?;
            ok()
        }
        ("POST", ["zone"]) => {
            let j = r.json()?;
            let z = j["zone"].as_str().context("Choose a time zone")?;
            if !z.is_empty() { papillon_expr::zone::parse(z)?; }
            app.pool.get()?.execute("update pp_user set zone=$1 where username=$2", &[&z, &u.username])?;
            ok()
        }
        ("POST", ["locale"]) => {
            let j = r.json()?;
            let Some(locale) = j["locale"].as_str() else { return deny(400, "Expected a locale") };
            if !locale.is_empty() && !papillon_package::translations::locale(locale) { return deny(400, "Enter a locale such as en_US or fr") }
            app.pool.get()?.execute("update pp_user set locale=$1 where username=$2", &[&locale, &u.username])?;
            Ok(Resp::json(json!({"ok":true})))
        }
        ("POST", ["password"]) => {
            let j = r.json()?;
            let mut c = app.pool.get()?;
            // Goes through the normal sign-in check, so guesses here are limited too
            if c.query_opt("select 1 from pp_user where username=$1 and password is null", &[&u.username])?.is_some() { return deny(400, "Your password is kept by your organisation’s sign-in, so change it there") }
            let Login::Verified = auth::login(&mut c, &u.username, j["old"].as_str().unwrap_or(""), &r.ip, auth::Purpose::ChangePassword)? else { return deny(400, "The current password isn't right") };
            if j["old"] == j["new"] { return deny(400, "Choose a password you haven't just used") }
            let mut t = c.transaction()?;
            auth::replace_password(&mut t,&u.username,j["new"].as_str().unwrap_or(""),Some(j["old"].as_str().unwrap_or("")),false)?;

            // Sign out everywhere else
            t.execute("delete from pp_session where username=$1 and hash<>$2", &[&u.username, &auth::sha(&cookie(r).unwrap_or_default())])?;
            crate::store::audit(&mut t,&u.username,"password-change",&u.username,"")?;
            t.commit()?;
            app.log.audit(&u.username, &r.ip, "password-change", &u.username);
            ok()
        }
        ("GET", ["quick-tasks"]) => tx(app, &u, |h| Ok(Resp::json(json!(crate::proc::quick_tasks(h, r.q("process").map(|v| v.parse()).transpose()?)?)))),
        ("POST", ["processes", id, "quick", node]) => tx(app, &u, |h| Ok(Resp::json(json!({ "task": crate::proc::start_quick(h, id.parse()?, node.parse()?)? })))),
        ("POST", ["processes", id, action @ ("pause" | "resume")]) => tx(app, &u, |h| {
            crate::proc::control(h, id.parse()?, action)?;
            ok()
        }),
        ("GET", ["processes", id, "repair"]) => tx(app, &u, |h| Ok(Resp::json(crate::proc::repair_view(h,id.parse()?)?))),
        ("POST", ["processes", id, "repair"]) => tx(app, &u, |h| {
            crate::proc::repair(h, id.parse()?, &r.json()?)?;
            Ok(Resp::json(json!({"ok":true, "stopped":crate::proc::still_stopped(h, id.parse()?)?})))
        }),
        ("GET", ["home"]) => tx(app, &u, |h| {
            let sites: Vec<J> = h.reg.of("site").iter().filter(|o| h.can(o) >= Level::Viewer).map(|o| json!({ "name": ui::site_name(h, o), "url": o.data["urlStub"], "description": o.description, "accent": ui::site_color(h, o, "accentColor") })).collect();
            let reports: Vec<J> = h.reg.of("report").iter().filter(|o| h.can(o) >= Level::Viewer && o.data["task"] != true).map(|o| json!({ "name": o.name, "url": o.data["urlStub"], "description": o.description })).collect();
            let (tasks, more) = tasks(h, Some(r))?;
            Ok(Resp::json(json!({ "sites": sites, "reports": reports, "tasks": tasks, "moreTasks": more, "mentions": crate::news::alerts(h)?, "replyAlerts": crate::replies::alerts(h)?, "processAlerts": crate::proc::alerts(h)?, "quickTasks": crate::proc::has_quick_tasks(h)?, "branding": admin::branding(&mut h.c.borrow_mut())? })))
        }),
        ("POST", ["reply-alerts", id, "dismiss"]) => tx(app, &u, |h| {
            h.c.borrow_mut().execute("delete from pp_reply_alert where username=$1 and reply=$2", &[&u.username, &id.parse::<i64>()?])?;
            ok()
        }),
        ("POST", ["process-alerts", id, "dismiss"]) => tx(app, &u, |h| {
            h.c.borrow_mut().execute("delete from pp_process_alert where username=$1 and id=$2", &[&u.username, &id.parse::<i64>()?])?;
            ok()
        }),
        ("POST", ["tasks", id, "cancel"]) => tx(app, &u, |h| {
            crate::proc::cancel_quick(h, id.parse()?)?;
            ok()
        }),
        ("POST", ["tasks", id, "back"]) => tx(app, &u, |h| Ok(Resp::json(json!({ "task": crate::proc::back(h, id.parse()?)? })))),
        ("POST", ["tasks", id, action @ ("accept" | "reassign" | "return")]) => tx(app, &u, |h| {
            let data = if *action == "reassign" { r.json()? } else { J::Null };
            crate::proc::handoff(h, id.parse()?, action, data["username"].as_str().unwrap_or(""))?;
            ok()
        }),
        ("POST", ["grids", "filters"]) => tx(app, &u, |h| Ok(Resp::json(ui::grid_filters(h, &r.json()?)?))),
        ("GET", ["grids", "export"]) => tx(app, &u, |h| ui::export_grid(h, &r.q("screen").unwrap_or_default(), &r.q("id").unwrap_or_default(), r.q("format"))),
        ("GET", ["records", rt, "export"]) => tx(app, &u, |h| ui::export(h, rt, r.q("screen"), r.q("format"))),
        ("GET", ["tasks"]) => tx(app, &u, |h| Ok(Resp::json(json!(tasks(h, Some(r))?.0)))),
        ("GET", ["news"]) => tx(app, &u, |h| crate::news::list(h, r)),
        ("POST", ["news"]) => tx(app, &u, |h| crate::news::post(h, &r.json()?)),
        ("POST", ["news", id, "comments"]) => tx(app, &u, |h| crate::news::comment(h, id, &r.json()?)),
        ("POST", ["mentions", id, "dismiss"]) => tx(app, &u, |h| {
            h.c.borrow_mut().execute("delete from pp_mention where username=$1 and id=$2", &[&h.user.username, &id.parse::<i64>().map_err(|_| anyhow!(Http(400, "Choose a mention".into())))?])?;
            Ok(Resp::json(json!({"ok":true})))
        }),
        ("GET", ["site", s]) => tx(app, &u, |h| {
            let o = h.reg.named_site(s).filter(|o| h.can(o) >= Level::Viewer).ok_or_else(|| anyhow!(Http(404, "There is no site here, or you can't see it".into())))?;
            fn menu(items: &[J], unlisted: &mut Vec<J>) -> Vec<J> {
                let mut pages = vec![];
                for p in items {
                    let mut item = json!({ "name": p["name"], "url": p["url"], "icon": p["icon"], "width": p["width"] });
                    if p["group"] == true {
                        let children = menu(p["children"].as_array().unwrap(), unlisted);
                        // A hidden group keeps its pages reachable by address, out of the menu
                        if p["hidden"] == true { unlisted.extend(children); continue }
                        if children.is_empty() { continue }
                        item["children"] = json!(children);
                    } else if p["hidden"] == true {
                        unlisted.push(item);
                        continue
                    }
                    pages.push(item);
                }
                pages
            }
            let mut unlisted = vec![];
            let pages = menu(&ui::nav(h, &o.data["pages"]), &mut unlisted);
            // Only the looks: the rest names hidden pages and who can see them
            let set = |k: &str| o.data["settings"][k].as_str().unwrap_or("").to_string();
            let color = |k: &str| ui::site_color(h, &o, k);
            let name = ui::site_name(h, &o);
            let pic = |k: &str| o.data[k].as_str().filter(|u| h.reg.get(u).is_some_and(|d| h.can(&d) >= Level::Viewer)).map(String::from);
            let mine = if set("tasksInSitesVisibility") == "HIDDEN" || set("tasksInSitesVisibility").is_empty() { J::Null } else { json!(tasks(h, None)?.0.len()) };
            let profile = admin::profile(&mut h.c.borrow_mut(), &set("cssProfile"))?;
            let mut site = json!({ "name": name, "showName": set("showName") != "false", "pages": pages, "logo": pic("logo"), "favicon": pic("favicon"), "tasks": mine,
                "style": { "cssProfile": profile, "accentColor": color("accentColor"), "headerBackgroundColor": color("headerBackgroundColor"), "selectedColor": color("selectedTabBackgroundColor"), "layout": set("primaryNavLayoutType"), "nav": set("navigationBarStyle"), "buttonShape": set("buttonShape"), "inputShape": set("inputShape"), "dialogShape": set("dialogShape"), "buttonCase": set("buttonLabelCase"),
                    "pageCase": set("pageLabelCase"), "showProfile": set("showProfile") != "false", "showSettings": set("showSettings") != "false",
                    "homeLink": set("tempoLinkVisibility") == "EVERYONE", "loadingColor": color("loadingBarColor"), "pageBackground": color("pageBackgroundColor") } });
            if !unlisted.is_empty() { site["unlisted"] = json!(unlisted) }
            Ok(Resp::json(site))
        }),
        ("POST", ["screen"]) => { let j = r.json()?; if j["kind"] == "portal" { return deny(403, "Open the portal to use this form") } Ok(Resp::json(tx(app, &u, |h| ui::open(h, &j))?)) }
        ("POST", ["event"]) => { let j = r.json()?; Ok(Resp::json(tx(app, &u, |h| ui::event(h, &j))?)) }
        ("GET", ["people"]) => {
            let like = format!("%{}%", r.q("q").unwrap_or_default().replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
            tx(app, &u, |h| {
                let mut v: Vec<J> = h.c.borrow_mut().query("select username, trim(first_name || ' ' || last_name) from pp_user where active and (username ilike $1 or first_name || ' ' || last_name ilike $1) order by 1 limit 20", &[&like])?.iter().map(|r| { let (a, b): (String, String) = (r.get(0), r.get(1)); json!({ "$obj": "user", "id": a, "label": if b.is_empty() { a.clone() } else { b } }) }).collect();
                let q = r.q("q").unwrap_or_default().to_lowercase();
                v.extend(h.reg.of("group").iter().filter(|g| g.name.to_lowercase().contains(&q)).take(20).map(|g| json!({ "$obj": "group", "id": g.uuid, "label": g.name })));
                Ok(Resp::json(json!(v)))
            })
        }
        // The files and their pending screen descriptions belong to one upload.
        ("POST", ["documents"]) => tx(app, &u, |h| {
            let mut c = h.c.borrow_mut();
            let mut ids = vec![];
            if let (Some(screen), Some(_)) = (r.q("screen"), r.q("field")) { ui::accepts_upload(&mut c, &u.username, &screen)?; }
            for p in &r.parts {
                let full = p.file.clone().unwrap_or_else(|| "file".into());
                let full = full.rsplit(['/', '\\']).next().unwrap_or("file").to_string();
                let (n, e) = full.rsplit_once('.').unwrap_or((&full, ""));
                let id = uuid::Uuid::new_v4().to_string();
                crate::documents::insert(&app.cfg, &mut c, &id, n, e, None, &p.bytes, &u.username)?;
                ids.push(json!({ "id": id, "name": full }));
            }
            // Last, so the screen isn't locked while files travel to storage
            if let (Some(screen), Some(field)) = (r.q("screen"), r.q("field")) {
                for d in &ids {
                    let name = d["name"].as_str().unwrap();
                    ui::remember_upload(&mut c, &u.username, &screen, &field, d["id"].as_str().unwrap(), name.rsplit_once('.').map_or(name, |x| x.0))?;
                }
            }
            Ok(Resp::json(json!(ids)))
        }),
        ("GET" | "POST", ["documents", id, "versions"]) => tx(app, &u, |h| crate::documents::versions(h, id, r, None)),
        ("GET", ["documents", id, "versions", n]) => tx(app, &u, |h| crate::documents::versions(h, id, r, Some(n))),
        ("GET", ["record-images", n]) => tx(app, &u, |h| {
            let missing = || deny(404, "Record image unavailable");
            let Ok(number) = n.parse::<i64>() else { return missing() };
            let Some(link) = h.c.borrow_mut().query_opt("select document,rt,field,row_id from pp_record_image where number=$1", &[&number])? else { return missing() };
            let doc: String = link.get(0);
            if h.reg.get(&doc).is_some() { return missing() }
            let Ok(t) = h.record_table(&Value::obj("recordType", link.get::<_, String>(1))) else { return missing() };
            let guards = h.guards()?;
            let mut c = h.c.borrow_mut();
            if !t.has_image(&mut **c, &h.reg, &guards, link.get(2), link.get(3), number, &h.reader())? { return missing() }
            let Some(row) = c.query_opt("select lower(ext),bytes,object_key,size from pp_document where id=$1 and portal_screen is null", &[&doc])? else { return missing() };
            let mime = match row.get::<_, &str>(0) {
                "png" => "image/png", "jpg" | "jpeg" => "image/jpeg", "gif" => "image/gif", "webp" => "image/webp", _ => return missing(),
            };
            Ok(Resp::bytes(mime, crate::documents::read(&app.cfg, &row, 1)?))
        }),
        ("GET", ["documents", id]) => tx(app, &u, |h| {
            if !can_download(h, id)? { return deny(403, "You don't have permission to open this document") }
            if r.q("preview").as_deref() == Some("card") {
                let Some(row) = h.c.borrow_mut().query_opt("select name,ext,size from pp_document where id=$1", &[id])? else { return deny(404, "This document doesn't exist") };
                return Ok(Resp::json(json!({"name":row.get::<_, String>(0), "ext":row.get::<_, String>(1), "size":row.get::<_, i64>(2)})))
            }
            let Some(x) = h.c.borrow_mut().query_opt("select name,ext,bytes,object_key,size from pp_document where id=$1", &[id])? else { return deny(404, "This document doesn't exist") };
            let e: String = x.get(1);
            let preview = r.q("preview");
            let sheet = preview.as_deref() == Some("sheet");
            let word = preview.as_deref() == Some("word");
            let slides = preview.as_deref() == Some("slides");
            // Known before the file is read, so a very large one costs nothing
            if sheet && !matches!(e.to_ascii_lowercase().as_str(), "xlsx" | "xls" | "csv" | "tsv") { return deny(400, "Only spreadsheets have this preview") }
            if word && !e.eq_ignore_ascii_case("docx") { return deny(400, "Only DOCX files have this preview") }
            if slides && !e.eq_ignore_ascii_case("pptx") { return deny(400, "Only PPTX files have this preview") }
            if (sheet || word || slides) && x.get::<_, i64>(4) > 16 << 20 { return Ok(Resp::json(json!({ "note": "This file is too large to preview. Download the file to open it." }))) }
            let bytes = crate::documents::read(&app.cfg, &x, 2)?;
            if word { return Ok(Resp::json(crate::word::preview(&bytes))) }
            if slides { return Ok(Resp::json(crate::slides::preview(&bytes))) }
            if sheet { return Ok(Resp::json(crate::excel::preview(&e.to_ascii_lowercase(), &bytes, r.q("tab").and_then(|n| n.parse().ok()).unwrap_or(0)))) }
            // Never serve Office files as active content. Regular downloads stay attachments.
            if r.q("preview").as_deref() == Some("1") {
                if e.eq_ignore_ascii_case("pdf") && bytes.starts_with(b"%PDF-") { return Ok(Resp::bytes("application/pdf", bytes)) }
                let ext = e.to_ascii_lowercase();
                if matches!(ext.as_str(), "csv" | "tsv") {
                    return match crate::excel::delimited::decode(&bytes,"") {
                        Ok(text) => Ok(Resp::bytes("text/plain; charset=utf-8",text.into_bytes())),
                        Err(e) => deny(400,&e.to_string()),
                    }
                }
                if matches!(ext.as_str(), "txt" | "md" | "json" | "log") {
                    return Ok(Resp::bytes("text/plain; charset=utf-8", bytes))
                }
                if let Some(text) = crate::documents::excerpt(&ext, &bytes) {
                    return Ok(Resp::bytes("text/plain; charset=utf-8", text.into_bytes()))
                }
            }
            let t = match e.to_lowercase().as_str() { "png" => "image/png", "jpg" | "jpeg" => "image/jpeg", "gif" => "image/gif", "webp" => "image/webp", "ico" => "image/x-icon", _ => "application/octet-stream" };
            if t == "application/octet-stream" && r.q("preview").as_deref() == Some("1") {
                return Ok(Resp::bytes("text/plain; charset=utf-8", b"Preview unavailable. Download this file to open it.".to_vec()))
            }
            let res = Resp::bytes(t, bytes);
            Ok(if t.starts_with("image") { res } else { res.file(&format!("{}.{e}", x.get::<_, String>(0))) })
        }),
        ("GET", ["components",revision]) => crate::components::frame(&mut app.pool.get()?,revision),
        (_, ["studio", rest @ ..]) => {
            if !u.designer() {
                let mode = app.cfg.effective(&mut app.pool.get()?, "ui.terminology")?;
                let designer = crate::terms::term(&mode, "designer");
                return deny(403, format!("Papillon {designer} is for designers. Ask an administrator for access"))
            }
            studio::route(app, r, &u, rest)
        }
        (_, ["admin", rest @ ..]) => { if !u.admin() { return deny(403, "Only administrators can open the admin console") } admin::route(app, r, &u, rest) }
        _ => deny(404, "Not found"),
    }
}
/// Whether someone who can see an entry's feed sees the entry: it names no viewers, or names them or a group of theirs.
/// The portal screen this request or process belongs to, if any.
pub fn portal_here(h: &PHost) -> Result<Option<String>> {
    if let Some(s) = h.portal_screen.borrow().clone() { return Ok(Some(s)) }
    // A page still opening has no screen yet, so it matches no visitor's files
    if h.in_portal.get() { return Ok(Some(String::new())) }
    if h.pid.get() == 0 { return Ok(None) }
    Ok(h.c.borrow_mut().query_opt("select portal_screen from pp_process where id=$1", &[&h.pid.get()])?.and_then(|r| r.get(0)))
}
/// The portal screen a filed visitor document came from.
pub fn portal_origin(h: &PHost, id: &str) -> Result<Option<String>> {
    Ok(h.c.borrow_mut().query_opt("select from_portal from pp_document where id=$1", &[&id])?.and_then(|r| r.get(0)))
}
pub fn can_download(h: &PHost, id: &str) -> Result<bool> {
    // A portal file never grants access through the service account, a task or a record.
    if let Some(r) = h.c.borrow_mut().query_opt("select exists(select 1 from pp_process p where p.id=$2 and p.portal_screen=d.portal_screen) from pp_document d where d.id=$1 and d.portal_screen is not null", &[&id, &h.pid.get()])? {
        return Ok(r.get(0))
    }
    if let Some(o) = h.reg.get(id) { return Ok(h.can(&o) >= Level::Viewer) }
    // A visitor file or receipt filed in a folder: in a portal, only its own form and that form's processes,
    // never other visitors acting as the same service account. Elsewhere the usual checks apply
    if let Some(from) = portal_origin(h, id)? { if let Some(here) = portal_here(h)? { return Ok(from == here) } }
    if h.user.admin() { return Ok(true) }
    // Before borrowing the connection: working these out may query
    let guards = h.guards()?;
    let mut c = h.c.borrow_mut();
    let Some(row) = c.query_opt("select created_by from pp_document where id=$1", &[&id])? else { return deny(404, "This document doesn't exist") };
    if row.get::<_, String>(0).eq_ignore_ascii_case(&h.user.username) { return Ok(true) }
    // Match typed references, not arbitrary text containing the same UUID.
    let groups: Vec<_> = h.user.groups.iter().cloned().collect();
    let vars = json!({"id": id});
    if c.query_opt(r#"select 1 from pp_process where lower(initiator)=lower($1)
        and jsonb_path_exists(pvs, 'strict $.** ? (@."$obj" == "document" && @.id == $id)', $2, true) limit 1"#, &[&h.user.username, &vars])?.is_some() { return Ok(true) }
    if c.query_opt(r#"select 1 from pp_task t join pp_task_assignee a on a.task=t.id
        where t.status in ('assigned','accepted') and ((a.kind='user' and lower(a.id)=lower($1)) or (a.kind='group' and a.id=any($2)))
        and jsonb_path_exists(t.inputs, 'strict $.** ? (@."$obj" == "document" && @.id == $id)', $3, true) limit 1"#, &[&h.user.username, &groups, &vars])?.is_some() { return Ok(true) }
    for o in h.reg.all().filter(|o| o.kind == "recordType") {
        if let Ok(t) = h.record_table(&Value::obj("recordType", &o.uuid)) {
            // A record type whose rules can't be worked out gives no access, and doesn't block the others
            if t.references_document(&mut **c, id, &h.reg, &guards, &h.reader()).unwrap_or(false) { return Ok(true) }
        }
    }
    Ok(false)
}
fn tasks(h: &PHost, request: Option<&Req>) -> Result<(Vec<J>, bool)> {
    let param = |key| request.and_then(|r| r.q(key)).unwrap_or_default();
    let limit = match param("size").as_str() { "" => 200i64, n => n.parse::<i64>()?.clamp(1, 200) };
    let offset = match param("offset").as_str() { "" => 0i64, n => n.parse::<u32>()? as i64 };
    let order = match param("sort").as_str() {
        "" | "newest" => "",
        "deadline" => "t.deadline nulls last,",
        "priority" => "t.priority,",
        _ => anyhow::bail!("Unknown task order"),
    };
    let priority = match param("priority").as_str() {
        "" => None, "0" => Some(0i32), "1" => Some(1), "2" => Some(2),
        _ => anyhow::bail!("Unknown task priority"),
    };
    let overdue = param("overdue") == "true";
    let search = param("q");
    let q = search.trim();
    let id = q.parse::<i64>().ok();
    let g: Vec<String> = h.user.groups.iter().cloned().collect();
    // The task with exactly the number typed comes before names that contain it
    let exact = if id.is_some() { "t.id=$6 desc," } else { "" };
    let sql = format!("select t.id,t.name,p.name,t.created_at,p.id,t.deadline,t.priority,p.held_by<>'{{}}'
        from pp_task t join pp_process p on p.id=t.process
        where t.status in ('assigned','accepted')
        and exists (select 1 from pp_task_assignee a where a.task=t.id and
            ((a.kind='user' and lower(a.id)=lower($1)) or (a.kind='group' and a.id=any($2))))
        and ($3::int is null or t.priority=$3) and (not $4 or t.deadline < now())
        and ($5='' or t.id=$6 or p.id=$6 or strpos(lower(t.name),lower($5))>0 or strpos(lower(p.name),lower($5))>0)
        order by {exact} {order} t.created_at desc,t.id desc limit $7 offset $8");
    let mut rows = h.c.borrow_mut().query(&sql, &[&h.user.username, &g, &priority, &overdue, &q, &id, &(limit+1), &offset])?;
    let more = rows.len() > limit as usize;
    rows.truncate(limit as usize);
    Ok((rows.iter().map(|r| json!({ "id": r.get::<_, i64>(0), "name": r.get::<_, String>(1), "process": r.get::<_, String>(2), "at": r.get::<_, chrono::DateTime<chrono::Utc>>(3), "deadline": r.get::<_, Option<chrono::DateTime<chrono::Utc>>>(5), "priority": r.get::<_, i32>(6), "processPaused": r.get::<_,bool>(7) })).collect(), more))
}
/// The notice people accept before signing in, when `login.notice` is set.
/// Read at the point of use, so a change in the admin console reaches every node at once.
pub fn notice(app: &App, c: &mut crate::db::Conn) -> Result<Option<J>> {
    let t = app.cfg.effective(c, "login.notice")?;
    if t.trim().is_empty() { return Ok(None) }
    Ok(Some(json!({ "title": app.cfg.effective(c, "login.notice-title")?, "text": t.trim(), "button": app.cfg.effective(c, "login.notice-button")? })))
}

fn sign_in(app: &App, r: &Req) -> Result<Resp> {
    // Needing JSON stops other sites from signing people in with a plain form
    if !r.header("content-type").starts_with("application/json") { return deny(415, "Send JSON") }
    let j = r.json()?;
    let name = j["username"].as_str().unwrap_or("").trim().to_string();
    // A sign-in notice must be accepted first. Someone setting up an authenticator is signed in already
    if j["accepted"] != true && j["enroll"] != true && notice(app, &mut app.pool.get()?)?.is_some() { return deny(403, "Accept the notice on the sign-in page first") }
    // Setting up an authenticator by choice needs the person's own session as well as the password, so a stolen password alone can't claim the account
    if j["enroll"] == true {
        let mine = match cookie(r) { Some(t) => auth::session(&mut app.pool.get()?, &t, false)?.is_some_and(|(u, _)| u.username.eq_ignore_ascii_case(&name)), None => false };
        if !mine { return deny(403, "Sign in first, then set up the authenticator from your account menu") }
    }
    match auth::login(&mut app.pool.get()?, &name, j["password"].as_str().unwrap_or(""), &r.ip, auth::Purpose::Browser(&j))? {
        Login::Challenge(body) => return Ok(Resp::json(body).code(202)),
        Login::Verified => unreachable!(),
        Login::Ok { token, csrf, user, recovery, info } => {
            app.log.audit(&name, &r.ip, "sign-in", "");
            let sec = if app.cfg.get("server.url").starts_with("https") { "; Secure" } else { "" };
            Ok(Resp::json(json!({ "user": user, "csrf": csrf, "recovery": recovery, "signIn": info })).with("set-cookie", format!("papillon_session={token}; Path=/suite; HttpOnly; SameSite=Lax{sec}")))
        }
        Login::Wrong if j["code"].is_string() => { app.log.audit(&name, &r.ip, "sign-in-failed", ""); deny(401, "Check your credentials and enter a fresh code") }
        Login::Wrong => { app.log.audit(&name, &r.ip, "sign-in-failed", ""); deny(401, "That username and password don't match") }
        Login::Locked => { app.log.audit(&name, &r.ip, "sign-in-locked", ""); deny(429, format!("Too many failed attempts. Wait {} minutes, or ask an administrator to reset the password", auth::policy().lockout_minutes)) }
        Login::Elsewhere(idp) => deny(401, format!("Sign in with {idp} instead")),
    }
}

fn previous_login(app: &App, token: &str) -> Result<J> {
    Ok(app.pool.get()?.query_opt("select sign_in_info from pp_session where hash=$1", &[&auth::sha(token)])?.and_then(|r| r.get::<_,Option<J>>(0)).unwrap_or_default())
}
fn ready(app: &App) -> Resp {
    let db = app.pool.get().map_err(|e| e.to_string()).and_then(|mut c| c.simple_query("select 1").map(|_| ()).map_err(|e| e.to_string()));
    let drain = app.draining.load(Ordering::SeqCst);
    let up = db.is_ok() && !drain;
    Resp::json(json!({ "status": if up { "UP" } else { "DOWN" }, "node": app.cfg.node(), "version": env!("CARGO_PKG_VERSION"), "database": if db.is_ok() { "UP" } else { "DOWN" }, "stopping": drain, "auditWarning": crate::store::AUDIT_FAILED.load(Ordering::SeqCst) })).code(if up { 200 } else { 503 })
}
/// Counts only: nothing here names people, objects or data.
fn metrics(app: &App) -> Result<Resp> {
    let mut o = String::new();
    let mut m = |n: &str, t: &str, h: &str, v: String| o += &format!("# HELP papillon_{n} {h}\n# TYPE papillon_{n} {t}\n{v}");
    let one = |n: &str, v: i64| format!("papillon_{n} {v}\n");
    m("requests_total", "counter", "HTTP requests handled by this node", one("requests_total", app.requests.load(Ordering::Relaxed) as i64));
    m("request_milliseconds_total", "counter", "Time spent on requests", one("request_milliseconds_total", app.request_ms.load(Ordering::Relaxed) as i64));
    m("audit_failures_total", "counter", "Audit records this node couldn't write to the database", one("audit_failures_total", crate::store::AUDIT_FAILURES.load(Ordering::SeqCst) as i64));
    m("log_errors_total", "counter", "Errors written to the server log", one("log_errors_total", app.log.errors.load(Ordering::Relaxed) as i64));
    let s = app.pool.state();
    m("db_connections", "gauge", "Open database connections", format!("papillon_db_connections{{state=\"busy\"}} {}\npapillon_db_connections{{state=\"idle\"}} {}\n", s.connections - s.idle_connections, s.idle_connections));
    // A full pool is what the gauge above is for: report it rather than waiting for a connection
    #[cfg(not(target_arch = "wasm32"))]
    let c = app.pool.get_timeout(std::time::Duration::from_millis(500));
    #[cfg(target_arch = "wasm32")]
    let c = app.pool.get();
    let Ok(mut c) = c else {
        m("cluster_metrics_available", "gauge", "1 when this scrape could read the cluster counts below", one("cluster_metrics_available", 0));
        return Ok(Resp::bytes("text/plain; version=0.0.4", o.into_bytes()));
    };
    m("cluster_metrics_available", "gauge", "1 when this scrape could read the cluster counts below", one("cluster_metrics_available", 1));
    let mut by = |q: &str, n: &str, l: &str| -> Result<String> { Ok(c.query(q, &[])?.iter().map(|r| format!("papillon_{n}{{{l}=\"{}\"}} {}\n", r.get::<_, String>(0), r.get::<_, i64>(1))).collect()) };
    // Keep zeroes for absent states. Only overdue jobs need a pause check.
    let p = by("select 'active',count(*) from pp_process where status='active'
        union all select 'paused',count(*) from pp_process where status='paused'", "processes", "status")?;
    let j = by("with counts as (select (select count(*) from pp_job) as total,
        (select count(*) from pp_job_queue where run_at < now()-interval '1 minute' and not held) as late,
        (select count(*) from pp_job where run_at='infinity') as failed)
        select 'waiting',total-late-failed from counts
        union all select 'late',late from counts
        union all select 'failed',failed from counts", "jobs", "state")?;
    let n = by("select s, count(n.name) from unnest(array['up','stopped','down']) s left join pp_node n on s = case when n.seen_at > now() - interval '30 seconds' then 'up' when n.seen_at = 'epoch' then 'stopped' else 'down' end group by 1", "nodes", "state")?;
    m("processes", "gauge", "Processes by status, whole cluster", p);
    m("jobs", "gauge", "Background jobs, whole cluster", j);
    m("nodes", "gauge", "Cluster nodes", n);
    Ok(Resp::bytes("text/plain; version=0.0.4", o.into_bytes()))
}

/// Same addresses, headers and fields as the public deployment API, so existing pipelines work.
fn deployments(app: &'static App, r: &Req, v: &str, rest: &[&str]) -> Result<Resp> {
    if !matches!(v, "v1" | "v2" | "v3") { return deny(404, "Use /v1, /v2 or /v3") }
    let Some((u, csrf)) = who(app, r)? else { return deny(401, "Send an API key in the appian-api-key header, or as a Bearer token") };
    if !u.admin() { return deny(403, "This API key's user must be an administrator") }
    if u.must_change { return deny(403, "This account must choose a new password first") }
    let get = r.method == Method::GET;
    if let (false, Some(t)) = (get, &csrf) { if r.header("x-csrf") != t { return deny(403, "Use an API key") } }
    let base = format!("{}/suite/deployment-management/{v}", r.base(app));
    let parse = || -> Result<J> { let p = r.part("json").context("The multipart form needs a part named json")?; serde_json::from_slice(&p.bytes).map_err(|e| anyhow!(Http(400, format!("The json part isn't valid JSON: {e}")))) };
    // Files are matched by the name given in the json part
    let file = |j: &J, k: &str| -> Result<Option<Vec<u8>>> { let Some(n) = j[k].as_str().filter(|s| !s.is_empty()) else { return Ok(None) }; r.parts.iter().find(|p| p.file.as_deref() == Some(n) || p.name == n).map(|p| Some(p.bytes.to_vec())).ok_or_else(|| anyhow!(Http(400, format!("{k} names “{n}”, but no file with that name was sent")))) };
    let text = |b: Option<Vec<u8>>| b.map(|b| String::from_utf8(b).map_err(|_| anyhow!(Http(400, "The customization file must be UTF-8 text".into())))).transpose();
    let refuse = |j: &J| -> Result<()> {
        for (k, w) in [("adminConsoleSettingsFileName", "Admin console settings files"), ("pluginsFileName", "Plug-ins"), ("databaseScriptsFileName", "Database scripts")] {
            let given = match &j[k] { J::Null => false, J::String(s) => !s.is_empty(), J::Array(a) => !a.is_empty(), _ => true };
            if given { return deny(400, format!("{w} can't be deployed yet. Remove {k} and apply them separately. Nothing was changed")) }
        }
        Ok(())
    };
    match (r.method.as_str(), rest) {
        ("POST", ["comparisons"]) => {
            let j = parse()?;
            let Some(p) = file(&j, "packageFileName")? else { return deny(400, "packageFileName is required") };
            Ok(Resp::json(deploy::compare(app, &p)?))
        }
        ("POST", ["inspections"]) => {
            let j = parse()?; refuse(&j)?;
            let Some(p) = file(&j, "packageFileName")? else { return deny(400, "packageFileName is required") };
            let id = deploy::begin(app, "inspection", "Inspection", &u.username, p, text(file(&j, "customizationFileName")?)?, crate::scripts::attachments(&j, r)?)?;
            Ok(Resp::json(json!({ "uuid": id, "url": format!("{base}/inspections/{id}") })))
        }
        ("POST", ["deployments"]) => {
            let j = parse()?;
            let name = j["name"].as_str().unwrap_or("").trim().to_string();
            if name.is_empty() { return deny(400, "name is required") }
            let id = match r.header("action-type").to_lowercase().as_str() {
                "" | "import" => {
                    refuse(&j)?;
                    let Some(p) = file(&j, "packageFileName")? else { return deny(400, "packageFileName is required") };
                    let (custom, scripts) = (text(file(&j, "customizationFileName")?)?, crate::scripts::attachments(&j, r)?);
                    if app.cfg.effective(&mut app.pool.get()?, "deploy.review")? == "true" { deploy::hold(app, &name, &u.username, p, custom, scripts)? }
                    else { deploy::begin(app, "import", &name, &u.username, p, custom, scripts)? }
                }
                "export" => {
                    let ids: Vec<String> = j["uuids"].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(Into::into)).collect();
                    let selected = j.get("adminConsoleSettings").map(deploy::settings::selection).transpose()?.unwrap_or_default();
                    if ids.is_empty() && selected.is_empty() { return deny(400, "uuids is required") }
                    match j["exportType"].as_str() { Some("package") => {} Some("application") => if ids.len() != 1 { return deny(400, "Export one application at a time") }, _ => return deny(400, "exportType must be package or application") }
                    deploy::begin_export(app, ids, selected, &name, &u.username)?
                }
                _ => return deny(400, "Action-Type must be import or export"),
            };
            app.log.audit(&u.username, &r.ip, "deployment", &id);
            Ok(Resp::json(json!({ "uuid": id, "url": format!("{base}/deployments/{id}"), "status": "IN_PROGRESS" })))
        }
        ("GET", [w @ ("inspections" | "deployments"), id, more @ ..]) => {
            let Some(d) = app.pool.get()?.query_opt("select kind,name,status,summary,log,artifact,icf from pp_deployment where id=$1 and (kind='inspection') = $2", &[id, &(*w == "inspections")])? else { return deny(404, "There is no deployment with this UUID") };
            let (kind, st): (String, String) = (d.get(0), d.get(2));
            match more {
                [] if *w == "inspections" => { let mut o = json!({ "status": st }); if st == "FAILED" { o["summary"] = json!({ "problems": { "totalErrors": 1, "totalWarnings": 0, "errors": [{ "errorMessage": d.get::<_, String>(4).trim_start_matches("ERROR").trim() }], "warnings": [] } }) } else { o["summary"] = d.get(3) } Ok(Resp::json(o)) }
                [] => {
                    let u = format!("{base}/deployments/{id}");
                    let mut o = json!({ "status": st, "deploymentLogUrl": format!("{u}/log") });
                    if kind == "import" {
                        o["summary"] = d.get(3);
                    } else if st == "COMPLETED" { o["packageZip"] = json!(format!("{u}/package-zip")); if !d.get::<_, Option<String>>(6).unwrap_or_default().is_empty() { o["customizationFileTemplate"] = json!(format!("{u}/customization-file-template")) } }
                    Ok(Resp::json(o))
                }
                ["log"] => Ok(Resp::text(d.get::<_, String>(4))),
                ["package-zip"] if kind == "export" => match d.get::<_, Option<Vec<u8>>>(5) { Some(b) => Ok(Resp::bytes("application/zip", b).file(&format!("{}.zip", d.get::<_, String>(1)))), None => deny(404, "This export has no package") },
                ["customization-file-template"] if kind == "export" => Ok(Resp::text(d.get::<_, Option<String>>(6).unwrap_or_default()).file("customization.properties")),
                _ => deny(404, "Not found"),
            }
        }
        _ => deny(404, "Not found"),
    }
}

/// Claim a slot before starting the expression transaction. The database
/// serializes only quota claims, never slow API calls or integrations.
fn web_api_wait(h: &PHost, api: &crate::store::Obj) -> Result<Option<i32>> {
    let mut c = h.c.borrow_mut();
    let limit: i32 = match api.data["requestsPerMinute"].as_str().filter(|s| !s.is_empty()) {
        Some(value) => value.parse()?,
        None => h.app.cfg.effective(&mut c, "webapi.requests-per-minute")?.parse()?,
    };
    let caller = match api.data["callerRequestsPerMinute"].as_str().filter(|s| !s.is_empty()) {
        Some(value) => value.parse()?,
        None => (limit / 4).max(1),
    };
    // Both counters use the same reset instant. Roll back the shared claim
    // when this username is over quota, so retries cannot starve other users.
    let mut t = c.transaction()?;
    if let Some(row) = t.query_opt("insert into pp_webapi_window as w values ($1,clock_timestamp()+interval '60 seconds',1)
        on conflict(api) do update set
          requests=case when w.resets<=excluded.resets-interval '60 seconds' then 1 else w.requests+1 end,
          resets=case when w.resets<=excluded.resets-interval '60 seconds' then excluded.resets else w.resets end
        where w.requests<$2 or w.resets<=excluded.resets-interval '60 seconds' returning resets", &[&api.uuid,&limit])? {
        let resets: chrono::DateTime<chrono::Utc> = row.get(0);
        if t.execute("insert into pp_webapi_caller as w values ($1,$2,$3,1)
            on conflict(api,username) do update set resets=excluded.resets,
              requests=case when w.resets=excluded.resets then w.requests+1 else 1 end
            where w.requests<$4 or w.resets<>excluded.resets", &[&api.uuid,&h.user.username,&resets,&caller])? == 1 {
            t.commit()?;
            return Ok(None)
        }
    }
    let wait: i32 = t.query_one("select ceil(extract(epoch from resets-clock_timestamp()))::int from pp_webapi_window where api=$1", &[&api.uuid])?.get(0);
    Ok(Some(wait.clamp(1,60)))
}

fn web_api(app: &App, r: &Req, path: &str) -> Result<Resp> {
    let u = if let Some((n, p)) = basic(r) {
        let mut c = app.pool.get()?;
        match auth::login(&mut c, &n, &p, &r.ip, auth::Purpose::Basic)? { Login::Challenge(_) | Login::Verified => return deny(401, "Use an API key for two-step accounts"), Login::Ok { user, .. } => user, Login::Wrong => return deny(401, "That username and password don't match"), Login::Locked => return deny(429, "Too many failed attempts. Try again later"), Login::Elsewhere(_) => return deny(401, "This account signs in through single sign-on. Use an API key to call this") }
    } else {
        match who(app, r)? { Some((u, None)) => u, Some((u, Some(t))) => { if r.method != Method::GET && r.header("x-csrf") != t { return deny(401, "Use an API key to call this") } u } None => return deny(401, "Send an API key in the appian-api-key header") }
    };
    if u.must_change { return deny(403, "This account must choose a new password first") }
    let host = PHost::new(app, app.pool.get()?, u)?;
    dispatch_api(&host, r, path)
}

fn dispatch_api(h: &PHost, r: &Req, path: &str) -> Result<Resp> {
    let app = h.app;
    // The longest matching address wins; what follows it becomes relativePath
    let api = h.reg.of("webApi").into_iter().filter(|o| o.data["method"].as_str().unwrap_or("GET").eq_ignore_ascii_case(r.method.as_str())).filter(|o| { let p = o.data["path"].as_str().unwrap_or("").trim_matches('/'); !p.is_empty() && (path == p || path.starts_with(&format!("{p}/"))) }).collect::<Vec<_>>();
    let len = |o: &crate::store::Obj| o.data["path"].as_str().map_or(0, |p| p.trim_matches('/').len());
    let best = api.iter().map(|o| len(o)).max().unwrap_or(0);
    let api: Vec<_> = api.into_iter().filter(|o| len(o) == best).collect();
    // Two APIs at one address: answering with either would let one stand in for the other
    if api.len() > 1 { h.app.log.error(&format!("Web APIs {} share an address, so neither answers", api.iter().map(|o| o.name.as_str()).collect::<Vec<_>>().join(" and "))); return deny(409, "Two Web APIs have this address. An administrator has to give one of them another") }
    let Some(api) = api.into_iter().next().filter(|o| h.can(o) >= Level::Viewer) else { return deny(404, "There is no Web API at this address") };
    if let Some(wait) = web_api_wait(h, &api)? {
        return Ok(Resp::text("Web API request limit reached").code(429).with("retry-after", wait.to_string()).with("cache-control", "no-store"))
    }
    h.begin()?;
    let env = Env::root();
    let rel = path[api.data["path"].as_str().unwrap_or("").trim_matches('/').len()..].trim_start_matches('/');
    let mut q = Fields::new();
    for (k, v) in query(&r.query) { let x = match q.get(&k) { Some(o) => { let mut l = o.items(); l.push(Value::text(v)); Value::list(l) } None => Value::text(v) }; q.insert(k, x); }
    let hs: Vec<Value> = r.headers.iter().filter(|(k, _)| !matches!(k.as_str(), "authorization" | "cookie" | "appian-api-key")).map(|(k, v)| Value::map([("name".to_string(), Value::text(k.as_str())), ("value".to_string(), Value::text(v.to_str().unwrap_or("")))].into_iter().collect())).collect();
    let body = String::from_utf8_lossy(&r.body);
    for (k, v) in [("method", Value::text(r.method.as_str())), ("body", Value::text(body)), ("relativePath", if rel.is_empty() { Value::Null } else { Value::text(rel) }), ("queryParameters", Value::Typed(papillon_expr::eval::OPEN.into(), std::sync::Arc::new(q))), ("headers", Value::list(hs)), ("url", Value::text(format!("{}{}", r.base(app), r.path)))] { env.set("http", &format!("request.{k}"), v.clone()); let mut m = env.get("http", "request").and_then(|b| b.value.fields().cloned()).unwrap_or_default(); m.insert(k.into(), v); env.set("http", "request", Value::map(m)); }
    let ctx = Ctx::new(h);
    // Reads must not change anything; other methods may call smart services
    if r.method != Method::GET { ctx.saving.set(true) }
    let v = ctx.run(api.data["expression"].as_str().unwrap_or(""), &env).map_err(|e| { app.log.error(&format!("Web API {}: {e}", api.name)); anyhow!(Http(500, "The Web API failed. The server log has the details".into())) })?;
    if v.field("#t").map(|t| t.to_text()).as_deref() != Some("httpResponse") { app.log.error(&format!("Web API {} didn't return a!httpResponse()", api.name)); return deny(500, "The Web API failed. The server log has the details") }
    let f = |k: &str| v.field(k).cloned().unwrap_or(Value::Null);
    let mut res = match f("body") {
        Value::Obj(o) if o.kind == "document" && !can_download(h, &o.id)? => return deny(404, "Document not found"),
        Value::Obj(o) if o.kind == "document" => { let Some(d) = h.c.borrow_mut().query_opt("select name,ext,bytes,object_key,size from pp_document where id=$1", &[&o.id])? else { return deny(404, "Document not found") }; Resp::bytes("application/octet-stream", crate::documents::read(&h.app.cfg, &d, 2)?).file(&format!("{}.{}", d.get::<_, String>(0), d.get::<_, String>(1))) }
        b => Resp { code: 200, headers: vec![], body: b.to_text().into_bytes() },
    };
    res.code = f("statusCode").int().unwrap_or(200).clamp(200, 599) as u16;
    for x in f("headers").items() { if let (Some(k), Some(v)) = (x.field("name"), x.field("value")) { res.headers.retain(|h| !h.0.eq_ignore_ascii_case(&k.to_text())); res.headers.push((k.to_text(), v.to_text())) } }
    // Apps can return HTML, so it must not run with the signed-in person's access
    res.headers.retain(|h| !matches!(h.0.to_lowercase().as_str(), "set-cookie" | "content-security-policy"));
    h.commit()?;
    Ok(res.with("content-security-policy", "sandbox; default-src 'none'; style-src 'unsafe-inline'; img-src data: https:"))
}
