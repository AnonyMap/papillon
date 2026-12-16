//! Optional OTLP/HTTP JSON export. Only synchronous work inside a blocking
//! request or engine thread uses the thread-local parent. Never hold it across await.
use crate::{http::Resp, App};
use serde_json::{json, Value as J};
use std::{cell::Cell, sync::{mpsc::{sync_channel, SyncSender}, OnceLock}, time::{Duration, Instant, SystemTime}};
use std::io::Read;
use std::sync::atomic::{AtomicU64, Ordering};
use uuid::Uuid;

static EXPORT: OnceLock<SyncSender<J>> = OnceLock::new();
static DROPPED: AtomicU64 = AtomicU64::new(0);
type Context = (Uuid, u64);
thread_local! { static CURRENT: Cell<Option<Context>> = const { Cell::new(None) }; }

// A collector can accept a batch but reject individual spans. OTLP JSON
// normally encodes the 64-bit count as a string. Never count more than sent.
fn rejected(response: ureq::Response, sent: u64) -> u64 {
    let Ok(body) = serde_json::from_reader::<_, J>(response.into_reader().take(65536)) else { return 0 };
    let n = &body["partialSuccess"]["rejectedSpans"];
    n.as_u64().or_else(|| n.as_str()?.parse().ok()).unwrap_or(0).min(sent)
}

pub fn start(app: &'static App) -> anyhow::Result<()> {
    let url = app.cfg.get("tracing.endpoint");
    if url.is_empty() { return Ok(()) }
    let (tx, rx) = sync_channel(2048);
    std::thread::Builder::new().name("otlp".into()).spawn(move || {
        let agent = ureq::AgentBuilder::new().redirects(0).timeout(Duration::from_secs(3)).build();
        let resource = json!({"attributes":[
            {"key":"service.name","value":{"stringValue":"papillon"}},
            {"key":"service.instance.id","value":{"stringValue":app.cfg.node()}}
        ]});
        let mut failed = false;
        let minute = Duration::from_secs(60);
        let mut last = Instant::now();
        loop {
            // Report even if the last failed batch was followed by silence.
            if last.elapsed() >= minute {
                let count = DROPPED.swap(0, Ordering::Relaxed);
                if count > 0 { app.log.warn(&format!("OTLP dropped {count} spans in the last minute")) }
                last = Instant::now();
            }
            let first = match rx.recv_timeout(minute.saturating_sub(last.elapsed())) {
                Ok(span) => span,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                Err(_) => break,
            };
            let mut batch = vec![first];
            // Coalesce a burst without delaying the request or engine thread.
            std::thread::sleep(Duration::from_millis(20));
            batch.extend(rx.try_iter().take(255));
            let body = json!({"resourceSpans":[{"resource":resource,
                "scopeSpans":[{"scope":{"name":"papillon"},"spans":batch}]}]});
            let sent = batch.len() as u64;
            let lost = match agent.post(url).send_json(body) {
                Ok(r) if r.status() == 200 => rejected(r, sent),
                _ => sent,
            };
            if lost > 0 {
                DROPPED.fetch_add(lost, Ordering::Relaxed);
                if !failed { app.log.warn("OTLP export failed, dropping spans. Check tracing.endpoint") }
            }
            failed = lost > 0;
        }
    })?;
    EXPORT.set(tx).map_err(|_| anyhow::anyhow!("Tracing already started"))
}

struct Span {
    tx: &'static SyncSender<J>,
    parent: Option<Context>,
    current: Context,
    start: Instant,
    data: J,
}
impl Span {
    fn new(name: &str, start: Instant, kind: u8) -> Option<Self> {
        let tx = EXPORT.get()?;
        let parent = CURRENT.get();
        let trace = parent.map(|p| p.0).unwrap_or_else(Uuid::new_v4);
        let id = Uuid::new_v4().as_u128() as u64;
        let mut data = json!({"name":name, "kind":kind, "traceId":trace.simple().to_string(),
            "spanId":format!("{id:016x}"), "attributes":[]});
        if let Some((_, p)) = parent { data["parentSpanId"] = json!(format!("{p:016x}")); }
        CURRENT.set(Some((trace, id)));
        Some(Self { tx, parent, current:(trace, id), start, data })
    }
    fn attr(&mut self, key: &str, value: J) {
        self.data["attributes"].as_array_mut().unwrap().push(json!({"key":key,"value":value}));
    }
    fn error(&mut self) { self.data["status"] = json!({"code":2}); }
}
impl Drop for Span {
    fn drop(&mut self) {
        debug_assert_eq!(CURRENT.get(), Some(self.current));
        CURRENT.set(self.parent);
        if std::thread::panicking() { self.error() }
        let end = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default();
        self.data["startTimeUnixNano"] = json!(end.saturating_sub(self.start.elapsed()).as_nanos().to_string());
        self.data["endTimeUnixNano"] = json!(end.as_nanos().to_string());
        if self.tx.try_send(self.data.take()).is_err() { DROPPED.fetch_add(1, Ordering::Relaxed); }
    }
}

pub fn request(route: &str, start: Instant, f: impl FnOnce() -> Resp) -> Resp {
    let Some(mut span) = Span::new(route, start, 2) else { return f() };
    let r = f();
    span.attr("http.response.status_code", json!({"intValue":r.code.to_string()}));
    if r.code >= 500 { span.error() }
    r
}

pub enum Work<'a> { Rule(&'a str), Query(&'a str), Step(&'a str, i64) }

pub fn run<T, E>(work: Work, f: impl FnOnce() -> Result<T, E>) -> Result<T, E> {
    if EXPORT.get().is_none() { return f() }
    let (name, id) = match work {
        Work::Rule(id) => ("expression.rule", id),
        Work::Query(kind) => ("query", kind),
        Work::Step(model, _) => ("process.step", model),
    };
    let Some(mut span) = Span::new(name, Instant::now(), 1) else { return f() };
    if let Work::Query(_) = work {
        span.attr("papillon.query.kind", json!({"stringValue":id}));
    } else if let Ok(uuid) = Uuid::parse_str(id) {
        span.attr("papillon.object.uuid", json!({"stringValue":uuid.to_string()}));
    }
    if let Work::Step(_, node) = work { span.attr("papillon.node.id", json!({"intValue":node.to_string()})); }
    let r = f();
    if r.is_err() { span.error() }
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_success_counts_only_rejections() {
        let count = |body| rejected(ureq::Response::new(200, "OK", body).unwrap(), 7);
        assert_eq!(count("{}"), 0);
        assert_eq!(count(r#"{"partialSuccess":{"rejectedSpans":"3"}}"#), 3);
        assert_eq!(count(r#"{"partialSuccess":{"rejectedSpans":9}}"#), 7);
    }
}
