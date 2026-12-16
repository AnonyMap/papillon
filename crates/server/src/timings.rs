//! Bounded per-node aggregates. Never retain raw paths or expression arguments.
use crate::store::Obj;
use serde_json::{json, Value as J};
use std::{collections::{BTreeMap, HashMap}, sync::Mutex, time::Duration};

#[derive(Default, Clone, Copy)]
struct Stat { calls: u64, micros: u64, peak: u64 }
impl Stat {
    fn add(&mut self, s: Stat) {
        self.calls += s.calls;
        self.micros += s.micros;
        self.peak = self.peak.max(s.peak);
    }
    fn mean(self) -> f64 { self.micros as f64 / self.calls.max(1) as f64 / 1000. }
}
#[derive(Default, Clone)]
struct Hour { total: Stat, routes: HashMap<String, Stat>, rules: HashMap<String, Stat> }
static HISTORY: Mutex<BTreeMap<i64, Hour>> = Mutex::new(BTreeMap::new());
fn hour() -> i64 { chrono::Utc::now().timestamp() / 3600 }

pub fn record(key: &str, elapsed: Duration, route: bool) {
    let now = hour();
    let Ok(mut history) = HISTORY.lock() else { return };
    if !history.contains_key(&now) { history.retain(|&h,_| (now-5..=now).contains(&h)); }
    let h = history.entry(now).or_default();
    let micros = elapsed.as_micros() as u64;
    let sample = Stat { calls: 1, micros, peak: micros };
    let entries = if route { h.total.add(sample); &mut h.routes } else { &mut h.rules };
    if let Some(s) = entries.get_mut(key) { s.add(sample); }
    else if entries.len() < 2048 { entries.insert(key.into(), sample); }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn route(method: &str, path: &str) -> String {
    let method = match method { "GET"|"POST"|"PUT"|"DELETE"|"PATCH" => method, _ => "OTHER" };
    let mut parts = path.trim_start_matches('/').split('/');
    let mut label = method.to_owned() + " ";
    for _ in 0..4 {
        let Some(part) = parts.next() else { break };
        label.push('/');
        match part {
            "suite"|"api"|"admin"|"studio"|"auth"|"health"|"ready"|"metrics"|"static"|"webapi"|"portal"|
            "deployment-management"|"login"|"logout"|"password"|"me"|"home"|"tasks"|"screen"|"event"|
            "site"|"news"|"records"|"people"|"documents"|"branding"|"objects"|"apps"|"processes"|"models"|
            "monitor"|"packages"|"users"|"groups"|"settings"|"keys"|"jobs"|"messages" => label.push_str(part),
            _ => { label.push('*'); break }
        }
    }
    label
}

pub fn report(objs: &[Obj]) -> J {
    let now = hour();
    let data = HISTORY.lock().map(|m| m.clone()).unwrap_or_default();
    let mut hours = vec![];
    let (mut routes,mut rules) = (HashMap::<String, Stat>::new(),HashMap::<String, Stat>::new());
    for n in now-5..=now {
        let h = data.get(&n);
        let total = h.map(|x| x.total).unwrap_or_default();
        hours.push(json!({"hour":n,"calls":total.calls,"mean":total.mean()}));
        if let Some(h) = h {
            for (k,s) in &h.routes { routes.entry(k.clone()).or_default().add(*s); }
            for (k,s) in &h.rules { rules.entry(k.clone()).or_default().add(*s); }
        }
    }
    let visible: HashMap<_,_> = objs.iter().map(|o| (o.uuid.as_str(),o)).collect();
    let top = |m: HashMap<String,Stat>, rule: bool| {
        let mut rows: Vec<_> = m.into_iter().filter(|(k,_)| !rule || visible.contains_key(k.as_str())).collect();
        rows.sort_by(|a,b| b.1.mean().total_cmp(&a.1.mean()).then(a.0.cmp(&b.0)));
        rows.into_iter().take(20).map(|(k,s)| {
            let mut j = json!({"calls":s.calls,"mean":s.mean(),"max":s.peak as f64 / 1000.,"name":k});
            if rule { let o = visible[k.as_str()]; j["uuid"] = json!(k); j["kind"] = json!(o.kind); j["name"] = json!(o.name); }
            j
        }).collect::<Vec<_>>()
    };
    json!({"hours":hours,"routes":top(routes,false),"rules":top(rules,true)})
}

#[test]
fn aggregates_without_paths_or_hidden_objects() {
    let key = route("POST","/suite/api/tasks/587/reassign");
    assert_eq!(key,"POST /suite/api/tasks/*");
    record(&key,Duration::from_millis(2),true);
    record(&key,Duration::from_millis(6),true);
    record("secret",Duration::from_secs(1),false);
    let j = report(&[]);
    assert_eq!(j["routes"][0]["mean"],4.);
    assert_eq!(j["routes"][0]["max"],6.);
    assert_eq!(j["rules"],json!([]));
}
