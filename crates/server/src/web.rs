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

async fn entry(State(app): State<&'static App>, ConnectInfo(peer): ConnectInfo<std::net::SocketAddr>, req: Request) -> Response {
    let t = std::time::Instant::now();
    let (method, uri, headers) = (req.method().clone(), req.uri().clone(), req.headers().clone());
    let path = uri.path().to_string();
    // Liveness must not depend on the database or on free threads
    if path == "/health/live" { return build(Resp::json(json!({ "status": "UP" })), false) }
    let ip = if app.cfg.on("server.trusted-proxy") { headers.get("x-forwarded-for").and_then(|v| v.to_str().ok()).and_then(|v| v.rsplit(',').next()).map(|s| s.trim().to_string()) } else { None }.unwrap_or_else(|| peer.ip().to_string());
    let multi = headers.get("content-type").and_then(|v| v.to_str().ok()).is_some_and(|c| c.starts_with("multipart/form-data"));
    // Match the same decoded segments as the HTTP router, including repeated slashes.
    let decoded = unescape(&path, false);
    let portal_upload = matches!(decoded.split('/').filter(|s| !s.is_empty()).collect::<Vec<_>>().as_slice(),
        ["suite", "portal-api", _, "upload"]);
    let https = app.cfg.get("server.url").starts_with("https");
    let req = if portal_upload {
        // Allow small multipart headers in addition to the file. Limit the
        // stream even when there is no Content-Length.
        let max = crate::portal::FILE_LIMIT + if multi { 16 * 1024 } else { 0 };
        if headers.get("content-length").and_then(|v| v.to_str().ok()?.parse::<usize>().ok()).is_some_and(|n| n > max) {
            return build(Resp::json(json!({"error":"Choose a file up to 5 MiB"})).code(413), https)
        }
        req.map(|b| Body::new(http_body_util::Limited::new(b, max)))
    } else { req };
    let (mut body, mut parts) = (Bytes::new(), vec![]);
    let read: std::result::Result<(), String> = async {
        if multi {
            let mut remaining = (app.cfg.int("upload.max-mb") as usize) << 20;
            if portal_upload { remaining = remaining.min(crate::portal::FILE_LIMIT) }
            let mut m = Multipart::from_request(req, &()).await.map_err(|e| e.to_string())?;
            while let Some(f) = m.next_field().await.map_err(|e| e.body_text())? {
                if parts.len() >= 128 { return Err("Multipart length limit: at most 128 fields".into()) }
                let (name, file) = (f.name().unwrap_or("").to_string(), f.file_name().map(Into::into));
                let bytes = f.bytes().await.map_err(|e| e.body_text())?;
                remaining = remaining.checked_sub(bytes.len()).ok_or("Multipart length limit: fields exceed upload.max-mb")?;
                parts.push(Part { name, file, bytes });
            }
        } else { body = Bytes::from_request(req, &()).await.map_err(|e| e.body_text())? }
        Ok(())
    }.await;
    if let Err(e) = read { return build(Resp::json(json!({ "error": format!("Couldn't read the request: {e}") })).code(if e.contains("length limit") || e.contains("too large") { 413 } else { 400 }), https) }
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
    if t.elapsed().as_secs() >= 5 { app.log.warn(&format!("slow request: {m} {path} took {:.1}s", t.elapsed().as_secs_f32())) }
    build(resp, https)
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
