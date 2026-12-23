//! Listens on the network. Requests are handled on blocking threads, because the database client is synchronous.
use crate::http::{self, unescape, Part, Req, Resp};
use crate::App;
use anyhow::{Context, Result};
use axum::body::{Body, Bytes};
use axum::extract::{ConnectInfo, FromRequest, Multipart, Request, State};
use axum::http::{HeaderValue, StatusCode};
use axum::response::Response;
use serde_json::json;
use std::sync::atomic::Ordering;

pub async fn serve(app: &'static App, addr: &str) -> Result<()> {
    let l = tokio::net::TcpListener::bind(addr).await.with_context(|| format!("Can't listen on {addr}. Is something else using it?"))?;
    app.log.info(&format!("node {} ({}) listening on http://{addr}", app.cfg.node(), app.cfg.get("node.roles")));
    let max = app.cfg.int("upload.max-mb") as usize * (1 << 20) + (1 << 20);
    let r = axum::Router::new().fallback(entry).layer(axum::extract::DefaultBodyLimit::max(max)).with_state(app);
    axum::serve(l, r.into_make_service_with_connect_info::<std::net::SocketAddr>()).with_graceful_shutdown(stop(app)).await?;
    Ok(())
}
async fn stop(app: &'static App) {
    let mut t = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).unwrap();
    tokio::select! { _ = t.recv() => {} _ = tokio::signal::ctrl_c() => {} }
    let s = app.cfg.int("server.drain-seconds");
    app.draining.store(true, Ordering::SeqCst);
    app.log.info(&format!("stopping: reporting not ready for {s} seconds, then finishing open requests"));
    tokio::time::sleep(std::time::Duration::from_secs(s)).await;
}

/// The client address from X-Forwarded-For, written by `hops` proxies of our own: each appends the
/// address it received from, so the entries to their left are the client's to invent. All header
/// lines count, in order. Anything that isn't an address is ignored.
fn forwarded(headers: &axum::http::HeaderMap, hops: usize) -> Option<String> {
    let entries: Vec<&str> = headers.get_all("x-forwarded-for").iter().filter_map(|v| v.to_str().ok()).flat_map(|v| v.split(',')).map(str::trim).collect();
    let pick = entries.get(entries.len().checked_sub(hops.max(1)).unwrap_or(0))?;
    pick.parse::<std::net::IpAddr>().ok().map(|a| a.to_string())
}

#[cfg(test)]
mod forwarded_tests {
    use super::forwarded;
    fn h(lines: &[&str]) -> axum::http::HeaderMap {
        let mut m = axum::http::HeaderMap::new();
        for l in lines { m.append("x-forwarded-for", l.parse().unwrap()); }
        m
    }
    #[test]
    fn picks_by_hops() {
        assert_eq!(forwarded(&h(&["6.6.6.6, 10.0.0.5"]), 1).as_deref(), Some("10.0.0.5"));
        assert_eq!(forwarded(&h(&["6.6.6.6, 203.0.113.9, 10.0.0.5"]), 2).as_deref(), Some("203.0.113.9"));
        assert_eq!(forwarded(&h(&["6.6.6.6", "203.0.113.9"]), 1).as_deref(), Some("203.0.113.9"));
        // Fewer entries than proxies: the request skipped an outer one, so the first is what ours saw
        assert_eq!(forwarded(&h(&["203.0.113.9"]), 2).as_deref(), Some("203.0.113.9"));
        assert_eq!(forwarded(&h(&["6.6.6.6, not-an-address"]), 1), None);
        assert_eq!(forwarded(&h(&[]), 1), None);
        assert_eq!(forwarded(&h(&["2001:db8::1"]), 1).as_deref(), Some("2001:db8::1"));
    }
}

/// The most a request may hold before Papillon knows who sent it.
const SIGNED_OUT_LIMIT: usize = 2 << 20;
/// Whether a request may be as large as an upload. None is for addresses that never take that much, where nobody has to sign in.
async fn large_allowed(app: &'static App, method: &axum::http::Method, path: &str, headers: &axum::http::HeaderMap, ip: &str) -> Option<Result<bool>> {
    let seg: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    if matches!(*method, axum::http::Method::GET | axum::http::Method::HEAD) || !matches!(seg.as_slice(), ["suite", "api" | "webapi" | "scim" | "deployment-management", ..]) || seg[1..] == ["api", "login"] { return None }
    let r = Req { method: axum::http::Method::GET, path: format!("/{}", seg.join("/")), query: String::new(), headers: headers.clone(), body: Bytes::new(), parts: vec![], ip: ip.into() };
    Some(tokio::task::spawn_blocking(move || http::known(app, &r)).await.unwrap_or_else(|e| Err(e.into())))
}
/// Takes in a request that isn't wanted, without keeping it, so that the browser stays to read the answer.
async fn discard(body: Body, max: usize) {
    use http_body_util::BodyExt;
    let mut body = http_body_util::Limited::new(body, max);
    while let Some(Ok(_)) = body.frame().await {}
}

static PROXY_NOTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

async fn entry(State(app): State<&'static App>, ConnectInfo(peer): ConnectInfo<std::net::SocketAddr>, req: Request) -> Response {
    let t = std::time::Instant::now();
    let (method, uri, headers) = (req.method().clone(), req.uri().clone(), req.headers().clone());
    let path = uri.path().to_string();
    // Liveness must not depend on the database or on free threads
    if path == "/health/live" { return build(Resp::json(json!({ "status": "UP" })), false) }
    // Without the setting, everyone behind the proxy shares one address, and so one set of limits
    if !app.cfg.on("server.trusted-proxy") && headers.contains_key("x-forwarded-for") && !PROXY_NOTED.swap(true, Ordering::Relaxed) {
        app.log.warn("A request came with X-Forwarded-For, but server.trusted-proxy is off, so sign-in, portal and Web API limits count everyone behind a proxy as one address. If Papillon is behind your own proxy, turn it on");
    }
    let ip = if app.cfg.on("server.trusted-proxy") { forwarded(&headers, app.cfg.int("server.trusted-proxy-hops") as usize) } else { None }.unwrap_or_else(|| peer.ip().to_string());
    let multi = headers.get("content-type").and_then(|v| v.to_str().ok()).is_some_and(|c| c.starts_with("multipart/form-data"));
    // Match the same decoded segments as the HTTP router, including repeated slashes.
    let decoded = unescape(&path, false);
    let portal_upload = matches!(decoded.split('/').filter(|s| !s.is_empty()).collect::<Vec<_>>().as_slice(),
        ["suite", "portal-api", _, "upload"]);
    let https = app.cfg.get("server.url").starts_with("https");
    // Proxies block /metrics by its exact path. Serve it only there, so /metrics/, //metrics or
    // /%6detrics can't slip past a proxy's rule and still reach it.
    if path != "/metrics" && decoded.split('/').filter(|s| !s.is_empty()).eq(["metrics"]) {
        return build(Resp::json(json!({"error": "Not found"})).code(404), https)
    }
    let upload_bytes = (app.cfg.int("upload.max-mb") as usize) << 20;
    let limit = if portal_upload { upload_bytes.min(crate::portal::FILE_LIMIT) } else { upload_bytes };
    let smaller = || format!("This upload is too large. Choose smaller files (up to {} MiB in total) and try again.", limit >> 20);
    let too_large = |message: String| {
        app.log.incident("Request rejected because it exceeded the upload or request limit", &crate::timings::route(method.as_str(), &path), false);
        Resp::json(json!({"error":message})).code(413)
    };
    let mut public_limit = false;
    let req = if portal_upload {
        // Allow small multipart headers in addition to the file. Limit the
        // stream even when there is no Content-Length.
        let max = crate::portal::FILE_LIMIT + if multi { 16 * 1024 } else { 0 };
        if headers.get("content-length").and_then(|v| v.to_str().ok()?.parse::<usize>().ok()).is_some_and(|n| n > max) {
            return build(too_large(smaller()), https)
        }
        req.map(|b| Body::new(http_body_util::Limited::new(b, max)))
    } else if headers.get("content-length").map_or(headers.contains_key("transfer-encoding"), |v| v.to_str().ok().and_then(|v| v.parse::<usize>().ok()).is_none_or(|n| n > SIGNED_OUT_LIMIT)) {
        // Someone who hasn't signed in can't have the server keep large requests in memory
        match large_allowed(app, &method, &decoded, &headers, &ip).await {
            None => { public_limit = true; req.map(|b| Body::new(http_body_util::Limited::new(b, SIGNED_OUT_LIMIT))) },
            Some(Ok(true)) => req,
            Some(refused) => {
                discard(req.into_body(), upload_bytes + (1 << 20)).await;
                if let Err(e) = &refused {
                    if let Some(p) = crate::db::pressure(e) { return build(http::pressure(app, p, &path, e), https) }
                }
                let (code, why) = match refused { Ok(_) => (401, "Please sign in"), Err(e) => { app.log.error(&format!("{path}: {e:#}")); (503, "The database had a problem with this request. The server log has the details") } };
                return build(Resp::json(json!({ "error": why })).code(code), https)
            }
        }
    } else { req };
    let (mut body, mut parts) = (Bytes::new(), vec![]);
    let read_error = |status, why: String| {
        if status == StatusCode::PAYLOAD_TOO_LARGE {
            return too_large(if multi && !public_limit { smaller() } else { "This request is too large. Send less data and try again.".into() })
        }
        Resp::json(json!({ "error": format!("Couldn't read the request: {why}") })).code(400)
    };
    let read: std::result::Result<(), Resp> = async {
        if multi {
            let mut remaining = limit;
            let mut m = Multipart::from_request(req, &()).await.map_err(|e| read_error(status(&e, e.status()), e.body_text()))?;
            while let Some(f) = m.next_field().await.map_err(|e| read_error(status(&e, e.status()), e.body_text()))? {
                if parts.len() >= 128 { return Err(too_large("Send at most 128 fields at a time.".into())) }
                let (name, file) = (f.name().unwrap_or("").to_string(), f.file_name().map(Into::into));
                let bytes = f.bytes().await.map_err(|e| read_error(status(&e, e.status()), e.body_text()))?;
                remaining = remaining.checked_sub(bytes.len()).ok_or_else(|| too_large(smaller()))?;
                parts.push(Part { name, file, bytes });
            }
        } else { body = Bytes::from_request(req, &()).await.map_err(|e| read_error(status(&e, e.status()), e.body_text()))? }
        Ok(())
    }.await;
    if let Err(r) = read { return build(r, https) }
    let m = method.clone();
    let route = crate::timings::route(m.as_str(), &path);
    let resp = tokio::task::spawn_blocking(move || {
        let r = Req { method, path: decoded, query: uri.query().unwrap_or("").into(), headers, body, parts, ip };
        let resp = crate::trace::request(&route, t, || http::answer(app, &r));
        crate::timings::record(&route, t.elapsed(), true);
        resp
    }).await.unwrap_or_else(|e| Resp::json(json!({ "error": e.to_string() })).code(500));
    app.requests.fetch_add(1, Ordering::Relaxed);
    app.request_ms.fetch_add(t.elapsed().as_millis() as u64, Ordering::Relaxed);
    if resp.code < 500 && t.elapsed().as_secs() >= 5 { app.log.warn(&format!("slow request: {m} {path} took {:.1}s", t.elapsed().as_secs_f32())) }
    build(resp, https)
}
/// Portal and public requests have a limit around the usual one, which hides the inner error's status.
fn status(e: &(dyn std::error::Error + 'static), usual: StatusCode) -> StatusCode {
    let mut at = Some(e);
    while let Some(x) = at {
        if x.is::<http_body_util::LengthLimitError>() { return StatusCode::PAYLOAD_TOO_LARGE }
        at = x.source();
    }
    usual
}
fn build(r: Resp, https: bool) -> Response {
    let mut b = Response::builder().status(StatusCode::from_u16(r.code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR));
    let h = b.headers_mut().unwrap();
    for (k, v) in &r.headers { if let (Ok(k), Ok(v)) = (axum::http::HeaderName::try_from(k.as_str()), HeaderValue::from_str(v)) { h.append(k, v); } }
    h.insert("x-content-type-options", HeaderValue::from_static("nosniff"));
    h.insert("referrer-policy", HeaderValue::from_static("same-origin"));
    if !h.contains_key("content-security-policy") { h.insert("content-security-policy", HeaderValue::from_static("default-src 'self'; img-src 'self' data: https:; style-src 'self' 'unsafe-inline'; frame-src 'self' https:; media-src 'self' https:; frame-ancestors 'self'; base-uri 'none'; form-action 'self'; object-src 'none'")); }
    if !h.contains_key("cache-control") { h.insert("cache-control", HeaderValue::from_static("no-store")); }
    if https { h.insert("strict-transport-security", HeaderValue::from_static("max-age=31536000")); }
    b.body(Body::from(r.body)).unwrap()
}
