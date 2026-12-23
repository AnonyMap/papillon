//! Log files: `server.log` for people, CSV files for audit and deployments.
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

const MAX: u64 = 20 << 20;
const KEEP: u32 = 5;
pub struct Log { dir: PathBuf, stdout: bool, files: Mutex<std::collections::HashMap<&'static str, File>>, pub errors: AtomicU64, recent: Mutex<std::collections::HashMap<&'static str, std::time::Instant>> }
fn csv(s: &str) -> String { let s = s.replace(['\r', '\n'], " "); let s = if s.starts_with(['=', '+', '-', '@']) { format!("'{s}") } else { s }; if s.contains([',', '"']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s } }
fn now() -> String { chrono::Utc::now().format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string() }
impl Log {
    pub fn new(dir: &Path, stdout: bool) -> Self { let _ = std::fs::create_dir_all(dir); Log { dir: dir.into(), stdout, files: Default::default(), errors: AtomicU64::new(0), recent: Default::default() } }
    fn write(&self, name: &'static str, head: &str, line: &str) {
        let mut m = self.files.lock().unwrap();
        let p = self.dir.join(name);
        if m.get(name).and_then(|f| f.metadata().ok()).is_some_and(|x| x.len() > MAX) {
            m.remove(name);
            for i in (1..KEEP).rev() { let _ = std::fs::rename(self.dir.join(format!("{name}.{i}")), self.dir.join(format!("{name}.{}", i + 1))); }
            let _ = std::fs::rename(&p, self.dir.join(format!("{name}.1")));
        }
        if !m.contains_key(name) { let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&p) else { return }; if !head.is_empty() && f.metadata().is_ok_and(|x| x.len() == 0) { let _ = writeln!(f, "{head}"); } m.insert(name, f); }
        let _ = writeln!(m.get_mut(name).unwrap(), "{line}");
    }
    fn line(&self, level: &str, m: &str) { let l = format!("{} {level:<5} {}", now(), m.replace('\n', " | ")); if self.stdout { println!("{l}") } self.write("server.log", "", &l) }
    pub fn info(&self, m: &str) { self.line("INFO", m) }
    pub fn warn(&self, m: &str) { self.line("WARN", m) }
    pub fn error(&self, m: &str) { self.errors.fetch_add(1, Ordering::Relaxed); self.line("ERROR", m) }
    /// One line per cause per minute, even when every request and worker fails together.
    /// The detail says where the first of them happened. Never pass SQL text or values.
    pub fn incident(&self, cause: &'static str, detail: &str, error: bool) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let mut recent = self.recent.lock().unwrap();
            if recent.get(cause).is_some_and(|t| t.elapsed().as_secs() < 60) { if error { self.errors.fetch_add(1, Ordering::Relaxed); } return }
            recent.insert(cause, std::time::Instant::now());
        }
        let line = if detail.is_empty() { cause.to_string() } else { format!("{cause}: {detail}") };
        if error { self.error(&line) } else { self.warn(&line) }
    }
    pub fn background_error(&self, job: &str, e: &anyhow::Error) {
        if let Some(p) = crate::db::pressure(e) { self.incident(p.cause, &p.detail(job, e), true) }
        else { self.error(&format!("{job}: {e:#}")) }
    }
    pub fn audit(&self, user: &str, ip: &str, action: &str, target: &str) {
        let t = now();
        // In a container the files go when the pod does, so audit records also go to standard output as one JSON object a line, for the cluster's log collector to forward
        if self.stdout { println!("{}", serde_json::json!({ "time": t, "type": "audit", "user": user, "address": ip, "action": action, "target": target })) }
        self.write("audit.csv", "time,user,address,action,target", &[&t, user, ip, action, target].map(csv).join(","))
    }
    pub fn deployment(&self, id: &str, name: &str, status: &str, user: &str) { self.info(&format!("deployment {id} ({name}) {status}")); self.write("deployments.csv", "time,uuid,name,status,user", &[&now(), id, name, status, user].map(csv).join(",")) }
    /// The last lines of a log, for the admin console.
    pub fn tail(&self, name: &str, n: usize) -> Option<Vec<String>> {
        if !matches!(name, "server.log" | "audit.csv" | "deployments.csv") { return None }
        use std::io::{Read, Seek, SeekFrom};
        let Ok(mut f) = File::open(self.dir.join(name)) else { return Some(vec![]) };
        let len = f.metadata().ok()?.len();
        f.seek(SeekFrom::Start(len.saturating_sub(1 << 20))).ok()?;
        let mut b = vec![]; f.read_to_end(&mut b).ok()?;
        let t = String::from_utf8_lossy(&b).into_owned();
        let v: Vec<String> = t.lines().map(Into::into).collect();
        Some(v[v.len().saturating_sub(n)..].to_vec())
    }
}
#[cfg(test)] mod tests { #[test] fn csv_is_safe() { assert_eq!(super::csv("a,\"b\"\nc"), "\"a,\"\"b\"\" c\""); assert_eq!(super::csv("=cmd()"), "'=cmd()"); } }
