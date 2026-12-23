use crate::model::{clean, Join, Model, Node, Timer};
use chrono::{Duration, NaiveDateTime};
use papillon_expr::value::Fields;
use papillon_expr::eval::{Binding, Target};
use papillon_expr::{zone, Ctx, Env, ExprError, Host, Value};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};

type R<T> = std::result::Result<T, ExprError>;

/// One active point in a running process.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Token {
    pub id: i64,
    pub node: i64,
    pub from: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub quick_by: Option<String>,
    /// Only newly scheduled delays carry a run number. Legacy waits fire once.
    #[serde(default, skip_serializing_if = "Option::is_none")] pub occurrence: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub repeat_until: Option<NaiveDateTime>,
    /// Originating task token (zero for start) and consecutive marked connections.
    #[serde(default, skip_serializing_if = "Option::is_none")] pub chain: Option<(i64,u8)>,
    /// Wall clock milliseconds. Absent on tokens created before timing was enabled.
    #[serde(default, skip_serializing_if = "Option::is_none")] pub entered: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub waiting: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub join_started: Option<i64>,
    /// A retry or rule poll must not count as another arrival.
    #[serde(default)] pub joined: bool,
    /// ready, queued, task, timer, rule, message, sub, or error
    pub state: String,
    /// For repeated steps: which instance this is and how many remain together.
    #[serde(default)] pub instance: Option<(i64, i64)>,
    /// One arrival can spawn many instances. Other arrivals at this node run independently.
    #[serde(default, skip_serializing_if = "Option::is_none")] pub batch: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub exception_to: Option<i64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")] pub alerted: bool,
    #[serde(default)] pub message: String,
    #[serde(default, skip_serializing_if = "String::is_empty")] pub correlation: String,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub deadline: Option<NaiveDateTime>,
    /// The wait before this step starts is over, or a person cut it short.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")] pub delayed: bool,
    /// The chain went through a join that used other paths' arrivals up, so stepping back would wait for them for ever.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")] pub merged: bool,
    /// Of a repeated step, how many instances have to finish before the process moves on. 0: it moves on after each
    #[serde(default, skip_serializing_if = "Option::is_none")] pub quota: Option<i64>,
    /// Job removal commits separately from message delivery.
    #[serde(default, skip_serializing_if = "Vec::is_empty")] pub sent: Vec<usize>,
    /// Set once an escalation changed it
    #[serde(default, skip_serializing_if = "Option::is_none")] pub priority: Option<i64>,
    #[serde(default)] pub item: serde_json::Value,
    /// What the step waited for came, but its outputs failed. Retrying uses this instead of waiting or starting a subprocess again.
    #[serde(default, skip_serializing_if = "Option::is_none")] pub results: Option<serde_json::Value>,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct State {
    /// Flushed in the same transaction as the process. Never grow the engine snapshot.
    #[serde(skip)] pub events: Vec<StepEvent>,
    /// Calendar waits must not follow changes of assignee or run-as account.
    #[serde(default)] pub zone: String,
    /// Quick tasks reached by this process. Open copies are separate tokens.
    #[serde(default, skip_serializing_if = "Vec::is_empty")] pub quick: Vec<i64>,
    /// Opening values belong to the action, independent of editable process variables.
    #[serde(default, skip_serializing_if = "Option::is_none")] pub update: Option<RecordUpdate>,
    /// Per predecessor arrival counts for first-of-each-round joins.
    #[serde(default)] pub first: BTreeMap<i64, BTreeMap<i64, u64>>,
    /// First arrival per pending round. Scheduling depends only on arrived, never on the clock.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")] pub join_times: BTreeMap<i64, VecDeque<i64>>,
    /// Recent successful visits (node, elapsed ms, blocked ms), and gateway edge totals.
    #[serde(default)] pub visits: VecDeque<(i64, i64, i64)>,
    /// At capacity, distinguish a full history from one that has discarded samples.
    #[serde(default, skip_serializing_if = "Option::is_none")] pub visits_trimmed: Option<bool>,
    #[serde(default)] pub paths: BTreeMap<i64, BTreeMap<i64, i64>>,
    pub next: i64, pub tokens: Vec<Token>, #[serde(default)] pub arrived: BTreeMap<i64, Vec<i64>>, #[serde(default)] pub done: BTreeMap<i64, i64>, #[serde(default)] pub log: Vec<(i64, String, String)> }
#[derive(Debug, Clone, Serialize)]
pub struct StepEvent {
    pub node: i64, pub token: i64, pub name: String, pub result: String,
    pub started: Option<i64>, pub finished: i64, pub actor: String,
    pub round: i64, pub instance: Option<(i64,i64)>, pub batch: Option<i64>,
    #[serde(skip_serializing_if = "String::is_empty")] pub detail: String,
}
impl State {
    /// Retire all routes, including partial joins. Keep history and token numbers.
    pub fn cancel(&mut self) {
        self.tokens.clear();
        self.quick.clear();
        for arrivals in self.arrived.values_mut() { arrivals.clear(); }
        self.join_times.clear();
        self.first.clear();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flow { Active, Completed, Failed }

pub struct TaskSpec { pub token: i64, pub node: i64, pub name: String, pub assignees: Vec<Value>, pub inputs: Fields, pub deadline: Option<NaiveDateTime>, pub notify: bool, pub priority: i64 }
pub struct Started { pub id: i64, pub finished: Option<Fields> }

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecordUpdate {
    pub record_type: String,
    pub key: serde_json::Value,
    pub original: serde_json::Value,
}

pub trait RecordCheck {
    /// Whether this write saves the protected record, after checking nobody else changed it.
    fn check_update(&self, update: &RecordUpdate, inputs: &Fields) -> R<bool>;
}

/// What the engine asks of the platform while a process runs.
pub trait ProcHost: Host + RecordCheck {
    fn designer(&self) -> R<Box<dyn ProcHost + '_>> { Err(ExprError::new("No active process designer")) }
    /// Group the service and its output mappings in one database savepoint.
    fn run_step(&self, step: &mut dyn FnMut() -> R<bool>) -> R<bool> { step() }
    fn run_node(&self, _model: &str, _node: i64, step: &mut dyn FnMut() -> R<bool>) -> R<bool> { self.run_step(step) }
    fn create_task(&self, t: TaskSpec) -> R<()>;
    fn set_timer(&self, token: i64, due: NaiveDateTime) -> R<()>;
    /// Wakes a step that waits before it starts. Apart from other timers, because a server from before these would run the
    /// wrong thing.
    fn set_delay(&self, token: i64, due: NaiveDateTime) -> R<()> { self.set_timer(token, due) }
    /// Schedules escalation `index` of the task waiting at `token`.
    fn set_escalation(&self, _token: i64, _index: usize, _due: NaiveDateTime) -> R<()> { Ok(()) }
    /// The task at `token` was left too long: give it to `reassign` if that isn't empty, email `email`, and set its priority.
    fn escalate(&self, _token: i64, _reassign: Vec<Value>, _email: Vec<Value>, _message: String, _priority: Option<i64>) -> R<()> { Ok(()) }
    fn start_sub(&self, model: &str, inputs: Fields, asynchronous: bool, token: i64) -> R<Started>;
    /// Runs a smart service node and returns its results by name.
    fn smart_service(&self, kind: &str, inputs: &Fields) -> R<Fields>;
    /// Called after each step, for a host that saves progress before the run ends.
    fn checkpoint(&self, _s: &State, _pvs: &Fields) {}
}

pub struct Engine<'a> { pub model: &'a Model, pub host: &'a dyn ProcHost, pub pid: i64, pub initiator: String, pub started: NaiveDateTime, /** What this process is called. The model's name until that is worked out */ pub name: String }
pub const VISIT_LIMIT: usize = 500;
const MAX_STEPS: usize = 10_000;

impl<'a> Engine<'a> {
    pub fn initial_pvs(model: &Model, given: &Fields) -> R<Fields> {
        model.pvs.iter().map(|p| {
            let v = given.iter().find(|(k, _)| k.eq_ignore_ascii_case(&p.name)).map(|(_, v)| v.clone()).unwrap_or_else(|| Value::from_json(&p.value));
            Ok((p.name.clone(), v.coerce(&p.ty)?))
        }).collect()
    }
    pub fn start(&self) -> State {
        let mut s = State { zone: self.host.zone().into(), ..Default::default() };
        for n in self.model.nodes.iter().filter(|n| n.kind == "core.0" && !n.message_start && n.schedule.is_none()) { self.push(&mut s, n.id, -1); }
        s
    }
    pub fn event_entry(&self, node: i64) -> State {
        let zone = self.node(node).ok().and_then(|n| n.schedule.as_ref())
            .map_or(self.host.zone(), |start| start.zone.as_str());
        let mut s = State { zone: zone.into(), ..Default::default() };
        self.push(&mut s, node, -1);
        s
    }
    fn push(&self, s: &mut State, node: i64, from: i64) { s.next += 1; s.tokens.push(Token { id: s.next, node, from, quick_by: None, occurrence: None, repeat_until: None, chain: None, entered: Some(self.millis()), waiting: None, join_started: None, joined: false, alerted: false, deadline: None, delayed: false, merged: false, quota: None, sent: vec![], priority: None, state: "ready".into(), instance: None, batch: None, exception_to: None, correlation: String::new(), message: String::new(), item: serde_json::Value::Null, results: None }) }
    fn millis(&self) -> i64 { self.host.now().and_utc().timestamp_millis() }
    fn arrival(times: &mut BTreeMap<i64, VecDeque<i64>>, have: &[i64], t: &Token) {
        let round = have.iter().filter(|&&from| from == t.from).count();
        let queue = times.entry(t.node).or_default();
        if queue.len() < round {
            queue.resize(round, t.entered.unwrap_or_default());
        }
    }
    fn completed(&self, s: &mut State, n: &Node, t: &Token) {
        if let Some(start) = t.entered {
            let end = self.millis();
            let join = t.join_started.filter(|&a| a > 0).map_or(0, |a| (start - a).max(0));
            let elapsed = (end - start).max(0);
            let blocked = t.waiting.map_or(0, |w| (end - w).clamp(0, elapsed));
            if s.visits.len() >= VISIT_LIMIT {
                s.visits.pop_front();
                s.visits_trimmed = Some(true);
            } else if s.visits.len() + 1 == VISIT_LIMIT {
                s.visits_trimmed = Some(false);
            }
            s.visits.push_back((n.id, elapsed + join, blocked + join));
        }
        self.event(s, t, "completed", "");
        *s.done.entry(n.id).or_default() += 1;
        self.log(s, n.id, "completed", &n.name);
    }
    fn node(&self, id: i64) -> R<&'a Node> { self.model.nodes.iter().find(|n| n.id == id).ok_or_else(|| ExprError::new("The flow leads to a step that doesn't exist")) }

    fn task_priority(&self, n: &Node, t: &Token) -> i64 {
        t.priority.or(n.priority).or_else(|| self.model.priority.filter(|_| n.kind == "internal.17")).unwrap_or(crate::model::NORMAL)
    }
    pub fn env(&self, pvs: &Fields, t: Option<&Token>) -> Env {
        let e = Env::root();
        for (k, v) in pvs { e.set("pv", k, v.clone()); }
        for (k, v) in vec![("id", Value::Int(self.pid)), ("initiator", Value::obj("user", &self.initiator)), ("name", Value::text(if self.name.is_empty() { &self.model.name } else { &self.name })), ("starttime", Value::DateTime(self.started)), ("priority", Value::text(crate::model::priority_name(self.model.priority.unwrap_or(crate::model::NORMAL))))] { e.set("pp", k, v); }
        for (k, v) in vec![("id", Value::text(&self.model.uuid)), ("uuid", Value::text(&self.model.uuid)), ("name", Value::text(&self.model.name)), ("description", Value::text(&self.model.description)), ("creator", Value::obj("user", &self.initiator))] { e.set("pm", k, v); }
        if let Some(t) = t {
            e.set("tp", "id", Value::Int(t.id));
            if let Ok(n) = self.node(t.node) {
                e.set("tp", "name", Value::text(&n.name));
                e.set("tp", "priority", Value::text(crate::model::priority_name(self.task_priority(n, t))));
            }
            e.set("tp", "instanceindex", Value::Int(t.instance.map_or(1, |i| i.0)));
            e.set("tp", "starttime", Value::DateTime(self.host.now()));
            if t.instance.is_some() { e.set("tp", "instanceitem", Value::from_storage(&t.item)); }
            // "One per item" steps see the list variable as just their own item
            if let Ok(n) = self.node(t.node) { if let Some(mu) = n.multi.as_ref().filter(|m| m.kind == 2) { let v = clean(&mu.expr); let v = v.trim_start_matches("pv!"); if pvs.keys().any(|k| k.eq_ignore_ascii_case(v)) && t.instance.is_some() { e.set("pv", v, Value::from_storage(&t.item)) } } }
        }
        e
    }
    fn eval(&self, ctx: &Ctx, src: &str, env: &Env) -> R<Value> { if clean(src).is_empty() { Ok(Value::Null) } else { ctx.run(src, env) } }

    fn as_actor(&self, node: i64, run: impl FnOnce(&Engine) -> R<bool>) -> R<bool> {
        let n = self.node(node)?;
        // A subprocess or a started process runs as the person who moved this one on, never as the designer:
        // otherwise whoever can edit the other model would act with this designer's rights
        if !n.run_as_designer || n.kind == "internal.38" || n.kind.contains("start-process") || n.kind.contains("complete-task") { return run(self) }
        let actor = self.host.designer()?;
        run(&Engine { host: &*actor, model: self.model, pid: self.pid, initiator: self.initiator.clone(), started: self.started, name: self.name.clone() })
    }
    /// Runs every step that can run now. Stops when all tokens wait or the process ends.
    pub fn run(&self, s: &mut State, pvs: &mut Fields) -> Flow {
        for steps in 0..=MAX_STEPS {
            let Some(i) = s.tokens.iter().position(|t| t.state == "ready") else {
                let waiting = s.arrived.iter().any(|(id,a)| !a.is_empty() && self.node(*id).is_ok_and(|n| n.join == Join::All || matches!(n.kind.as_str(), "core.2" | "core.5")));
                if !waiting && s.tokens.iter().all(|t| t.quick_by.is_some()) {
                    self.end(s);
                    return Flow::Completed
                }
                return if s.tokens.iter().any(|t| t.state == "error") { Flow::Failed } else { Flow::Active };
            };
            if steps == MAX_STEPS { break }
            if !self.admit(s, i) { continue }
            let t = s.tokens[i].clone();
            let mut actor = None;
            match self.host.run_node(&self.model.uuid, t.node, &mut || self.as_actor(t.node, |e| {
                let result = e.step(s, pvs, &t);
                if result.is_err() { actor = Some(e.host.user()); }
                result
            })) {
                Ok(true) => return Flow::Completed,
                Ok(false) => self.host.checkpoint(s, pvs),
                Err(e) => {
                    let name = self.node(t.node).map(|n| n.name.clone()).unwrap_or_default();
                    if let Some(x) = s.tokens.iter_mut().find(|x| x.id == t.id) { x.waiting.get_or_insert_with(|| self.millis()); x.state = "error".into(); x.message = e.message.clone(); }
                    self.event(s, &t, "error", &e.message);
                    if let Some(actor) = actor { s.events.last_mut().unwrap().actor = actor; }
                    self.log(s, t.node, "error", &format!("{name}: {}", e.message));
                    self.host.checkpoint(s, pvs);
                }
            }
        }
        for i in 0..s.tokens.len() {
            if s.tokens[i].state != "ready" { continue }
            let why = "Stopped after 10,000 steps without pausing. The flow may loop forever";
            s.tokens[i].state = "error".into();
            s.tokens[i].message = why.into();
            self.event(s, &s.tokens[i].clone(), "error", why);
        }
        Flow::Failed
    }
    fn event(&self, s: &mut State, t: &Token, result: &str, detail: &str) {
        let name = self.node(t.node).map(|n| n.name.clone()).unwrap_or_default();
        s.events.push(StepEvent {
            node: t.node, token: t.id, name, result: result.into(), actor: self.host.user(),
            started: t.join_started.filter(|&a| a > 0).or(t.entered), finished: self.millis(),
            round: s.done.get(&t.node).copied().unwrap_or(0) + 1, instance: t.instance,
            batch: t.batch, detail: detail.into(),
        });
    }
    // Record the interrupted waits with their own identities, not the
    // token that replaced them. Ready paths have not begun execution.
    fn interrupt(&self, s: &mut State, close: impl Fn(&Token) -> bool, result: &str) {
        for t in std::mem::take(&mut s.tokens) {
            if !close(&t) { s.tokens.push(t); }
            else if !matches!(t.state.as_str(), "ready" | "queued" | "error") { self.event(s, &t, result, ""); }
        }
    }
    fn end(&self, s: &mut State) {
        self.interrupt(s, |_| true, "cancelled");
        s.cancel();
    }
    fn log(&self, s: &mut State, node: i64, what: &str, msg: &str) { s.log.push((node, what.into(), msg.into())); if s.log.len() > 500 { s.log.remove(0); } }
    fn incoming(&self, id: i64) -> Vec<i64> { self.model.nodes.iter().filter(|n| n.to.iter().any(|c| c.to == id)).map(|n| n.id).collect() }

    // Synchronize before spawning repeated instances or running any side effects.
    // AND and complex gateways have their own fixed join below.
    fn admit(&self, s: &mut State, i: usize) -> bool {
        let t = &s.tokens[i];
        if t.joined || t.instance.is_some() { return true }
        let Ok(n) = self.node(t.node) else { return true };
        if n.join == Join::Each || matches!(n.kind.as_str(), "core.2" | "core.5") { return true }
        let need = self.incoming(n.id);
        if need.len() < 2 { return true }
        let ready = if n.join == Join::First {
            // The first path to reach round N wins. Other paths can lag by several rounds.
            let counts = s.first.entry(n.id).or_default();
            let round = counts.values().copied().max().unwrap_or(0);
            let count = counts.entry(t.from).or_default();
            *count += 1;
            *count > round
        } else {
            let have = s.arrived.entry(n.id).or_default();
            have.push(t.from);
            Self::arrival(&mut s.join_times, have, t);
            if need.iter().all(|from| have.contains(from)) {
                for from in need { have.swap_remove(have.iter().position(|x| *x == from).unwrap()); }
                s.tokens[i].join_started = s.join_times.get_mut(&n.id).and_then(VecDeque::pop_front);
                true
            } else { false }
        };
        if ready { s.tokens[i].joined = true; }
        else { s.tokens.remove(i); }
        ready
    }

    /// Runs one token. True means the whole process ended.
    fn step(&self, s: &mut State, pvs: &mut Fields, t: &Token) -> R<bool> {
        let n = self.node(t.node)?;
        if let Some(r) = &t.results { return self.outputs(s, pvs, t, &self.host.user(), Value::from_storage(r).fields().cloned().unwrap_or_default()) }
        let ctx = Ctx::new(self.host);
        if n.quick_task && t.quick_by.is_none() {
            if !s.quick.contains(&n.id) { s.quick.push(n.id); }
            self.event(s, t, "available", "");
            self.log(s, n.id, "available", &n.name);
            return self.depart(s, t, n, true)
        }
        if !n.reentry.is_empty() && !t.delayed && t.instance.is_none() {
            // Open is all but another arrival that hasn't started: also a failed one, and what is left of a repeated step
            let open = |x: &Token| x.node == n.id && x.id != t.id && (x.state != "ready" || x.instance.is_some() || x.delayed);
            if s.tokens.iter().any(open) {
                if n.reentry == "keep" {
                    s.tokens.retain(|x| x.id != t.id);
                    self.event(s, t, "not started again", "");
                    self.log(s, n.id, "not started again", &n.name);
                    return Ok(false)
                }
                self.interrupt(s, open, "replaced");
                self.log(s, n.id, "replaced", &n.name);
            }
        }
        if n.delays() && !t.delayed && t.instance.is_none() {
            let env = self.env(pvs, None);
            let mut due = None;
            for tm in &n.timers { let at = self.due(s, &ctx, tm, &env)?; due = Some(due.map_or(at, |d: NaiveDateTime| d.min(at))); }
            let due = due.unwrap_or_else(|| self.host.now());
            // Resolve a relative cutoff once, so today()+1 cannot move every day.
            let until = if let Some(r) = n.repeat.as_ref().filter(|r| r.end == "date") {
                let end = self.eval(&ctx, &r.value, &env)?.datetime().ok_or_else(|| ExprError::new("Enter a date to stop repeating"))?;
                if due > end || self.host.now() > end { s.tokens.retain(|x| x.id != t.id); return Ok(false) }
                Some(end)
            } else { None };
            self.host.set_delay(t.id, due)?;
            if let Some(x) = s.tokens.iter_mut().find(|x| x.id == t.id) {
                x.repeat_until = until;
                x.occurrence = n.repeat.as_ref().map(|_| 1);
                x.delayed = true;
                x.waiting = Some(self.millis());
                x.state = "timer".into()
            }
            return Ok(false)
        }
        if let (Some(run), Some(r)) = (t.occurrence, &n.repeat) {
            // Split off this execution in its own step. Retrying its effects must
            // never enqueue the following wake-up a second time.
            let env = self.env(pvs, Some(t));
            let now = self.host.now();
            let mut last = false;
            let stop = match r.end.as_str() {
                "condition" => self.eval(&ctx, &r.value, &env)?.truthy(),
                "date" => t.repeat_until.is_some_and(|end| now > end),
                "count" => {
                    let count = self.eval(&ctx, &r.value, &env)?.num()
                        .filter(|v| v.fract() == 0.0 && (1.0..=i32::MAX as f64).contains(v))
                        .ok_or_else(|| ExprError::new("Enter a positive whole run count"))? as i64;
                    last = run >= count;
                    run > count
                }
                _ => false,
            };
            if stop { s.tokens.retain(|x| x.id != t.id); return Ok(false) }
            // Earlier runs nobody has finished. The wait for the next run isn't one of them
            let open = |x: &Token| x.node == n.id && x.id != t.id && x.occurrence.is_none() && x.state != "timer";
            let left = s.tokens.iter().filter(|x| open(x)).count();
            if left >= 1000 && n.reentry.is_empty() { return Err(ExprError::new("1,000 earlier runs of this step are still open. Finish some, then resume it")) }
            if !last {
                let due = self.due(s, &ctx, &Timer { amounts: r.amounts.clone(), ..Default::default() }, &env)?;
                if due < now + Duration::seconds(1) { return Err(ExprError::new("Repeat at least one second apart")) }
                if t.repeat_until.is_none_or(|end| due <= end) {
                    self.host.set_delay(s.next + 1, due)?;
                    self.push(s, n.id, t.from);
                    let next = s.tokens.last_mut().unwrap();
                    next.joined = true;
                    next.delayed = true;
                    next.waiting = next.entered;
                    next.repeat_until = t.repeat_until;
                    next.occurrence = Some(run + 1);
                    next.state = "timer".into();
                }
            }
            if left > 0 && n.reentry == "keep" {
                s.tokens.retain(|x| x.id != t.id);
                self.event(s, t, "not started again", "");
                self.log(s, n.id, "not started again", &n.name);
                return Ok(false)
            }
            if left > 0 && n.reentry == "replace" {
                self.interrupt(s, open, "replaced");
                self.log(s, n.id, "replaced", &n.name);
            }
            s.tokens.iter_mut().find(|x| x.id == t.id).unwrap().occurrence = None;
            return Ok(false)
        }
        if t.instance.is_none() {
            if let Some(m) = &n.multi {
                let v = self.eval(&ctx, &m.expr, &self.env(pvs, None))?;
                let too_many = || ExprError::new("A step can run at most 1,000 times at once");
                let items = if m.kind == 4 || (m.kind != 2 && !matches!(v, Value::List(_))) {
                    let count = v.int().unwrap_or(0);
                    if count > 1000 { return Err(too_many()) }
                    (1..=count).map(Value::Int).collect()
                } else {
                    let items = v.items();
                    if items.len() > 1000 { return Err(too_many()) }
                    items
                };
                let quota = match m.after.as_str() {
                    _ if m.sequential => None,
                    "each" => Some(0),
                    "first" => Some(1),
                    "count" => Some(self.eval(&ctx, &m.count, &self.env(pvs, None))?.int().filter(|n| *n > 0).ok_or_else(|| ExprError::new("Say how many instances have to finish before the process moves on"))?),
                    _ => None,
                };
                s.tokens.retain(|x| x.id != t.id);
                if items.is_empty() { return self.leave(s, n, t) }
                let count = items.len() as i64;
                for (i, it) in items.into_iter().enumerate() {
                    self.push(s, n.id, t.from);
                    let k = s.tokens.last_mut().unwrap();
                    k.join_started = t.join_started;
                    k.batch = Some(t.id);
                    k.instance = Some((i as i64 + 1, count));
                    k.quota = quota;
                    k.item = it.to_storage();
                    if m.sequential && i > 0 { k.waiting = k.entered; k.state = "queued".into() }
                }
                return Ok(false);
            }
        }
        let wait = |s: &mut State, st: &str| if let Some(x) = s.tokens.iter_mut().find(|x| x.id == t.id) { x.waiting.get_or_insert_with(|| self.millis()); x.state = st.into() };
        match n.kind.as_str() {
            "core.1" => {
                s.tokens.retain(|x| x.id != t.id);
                self.completed(s, n, t);
                if n.terminate { self.end(s); return Ok(true) }
                return Ok(false);
            }
            "core.2" | "core.5" => {
                // Wait for one arrival from every incoming line. A complex gateway
                // with no join setting does the same here; see docs/TODO.md.
                let need = self.incoming(n.id);
                let have = s.arrived.entry(n.id).or_default();
                let ready = t.joined || need.iter().all(|x| *x == t.from || have.contains(x)) || need.len() < 2;
                if !ready { have.push(t.from); Self::arrival(&mut s.join_times, have, t); s.tokens.retain(|x| x.id != t.id); return Ok(false) }
                // Keep the token and earlier arrivals intact if routing fails.
                let mut joined = t.clone();
                if !t.joined { joined.join_started = s.join_times.get(&n.id).and_then(|q| q.front().copied()); }
                let complex = n.kind == "core.5" && !n.rules.is_empty();
                if complex { self.choose(s, pvs, n, &joined, &ctx, false)?; }
                if !t.joined { s.join_times.get_mut(&n.id).and_then(VecDeque::pop_front); }
                s.tokens.retain(|x| x.id != t.id);
                let a = s.arrived.get_mut(&n.id).unwrap();
                for x in need.into_iter().filter(|x| !t.joined && *x != t.from) { if let Some(i) = a.iter().position(|y| *y == x) { a.remove(i); } }
                if complex { return Ok(false) }
                return self.leave(s, n, &joined);
            }
            "core.3" | "core.4" => { s.tokens.retain(|x| x.id != t.id); let r = self.choose(s, pvs, n, t, &ctx, n.kind == "core.4"); if r.is_err() { s.tokens.push(t.clone()) } return r }
            "papillon.receive-message" => {
                let inputs = self.inputs(&ctx, n, &self.env(pvs, Some(t)))?;
                let key = inputs.get("Correlation").map(Value::to_text).unwrap_or_default();
                if key.trim().is_empty() || key.len() > 512 { return Err(ExprError::new("A message needs a correlation value of 1 to 512 bytes")) }
                if let Some(x) = s.tokens.iter_mut().find(|x| x.id == t.id) {
                    x.waiting = Some(self.millis()); x.state = "message".into();
                    x.correlation = key;
                }
                self.limit(s, n, t, &ctx, &self.env(pvs, Some(t)))?;
                return Ok(false)
            }
            "core.7" => {
                let env = self.env(pvs, Some(t));
                for c in &n.conditions { if self.eval(&ctx, c, &env)?.truthy() { return self.outputs(s, pvs, t, &self.host.user(), Fields::new()) } }
                // A rule poll must never reset a relative timeout.
                let mut deadline = t.deadline;
                let mut exception_to = t.exception_to;
                if deadline.is_none() {
                    for tm in &n.timers {
                        let due = self.due(s, &ctx, tm, &env)?;
                        deadline = Some(deadline.map_or(due, |d| d.min(due)));
                    }
                    if let Some((at, to)) = self.exception(s, n, &ctx, &env)? {
                        if deadline.is_none_or(|d| at < d) { deadline = Some(at); exception_to = Some(to) }
                    }
                    if let Some(x) = s.tokens.iter_mut().find(|x| x.id == t.id) { x.exception_to = exception_to }
                }
                if !n.conditions.is_empty() {
                    let now = self.host.now();
                    if deadline.is_some_and(|d| d <= now) {
                        if let Some(to) = exception_to { self.timeout(s, t, n, to); return Ok(false) }
                        return self.outputs(s, pvs, t, &self.host.user(), Fields::new())
                    }
                    let poll = now + Duration::seconds(30);
                    self.host.set_timer(t.id, deadline.map_or(poll, |d| d.min(poll)))?;
                    if let Some(x) = s.tokens.iter_mut().find(|x| x.id == t.id) { x.deadline = deadline }
                    wait(s, "rule");
                    return Ok(false)
                }
                if let Some(due) = deadline { self.host.set_timer(t.id, due)?; wait(s, "timer"); return Ok(false) }
            }
            "internal.17" => {
                let env = self.env(pvs, Some(t));
                let inputs = self.inputs(&ctx, n, &env)?;
                let who = match &t.quick_by {
                    Some(user) => vec![Value::obj("user", user)],
                    None => self.assignees(n, &ctx, &env)?,
                };
                if who.is_empty() { return Err(ExprError::new("This task isn't assigned to anyone")) }
                let name = if n.name.trim_start().starts_with('=') { self.eval(&ctx, &n.name, &env)?.to_text() } else { n.name.clone() };
                let deadline = match &n.deadline {
                    Some(d) if !d.absolute.is_empty() => self.eval(&ctx, &d.absolute, &env)?.datetime(),
                    Some(d) => Some(self.due(s, &ctx, &Timer { amounts: vec![(d.unit.clone(), d.amount.clone())], ..Default::default() }, &env)?),
                    None => None,
                };
                self.host.create_task(TaskSpec { token: t.id, node: n.id, name, assignees: who, inputs, deadline, notify: n.notify, priority: self.task_priority(n, t) })?;
                self.limit(s, n, t, &ctx, &env)?;
                for (i, e) in n.escalations.iter().enumerate() { self.host.set_escalation(t.id, i, self.due(s, &ctx, &Timer { amounts: e.amounts.clone(), ..Default::default() }, &env)?)?; }
                wait(s, "task");
                return Ok(false);
            }
            "internal.38" => {
                let sub = n.sub.as_ref().filter(|x| !x.model.is_empty()).ok_or_else(|| ExprError::new("No process model is chosen for this subprocess"))?;
                let env = self.env(pvs, Some(t));
                let mut given = Fields::new();
                for i in &sub.inputs { given.insert(i.target.clone(), self.eval(&ctx, &i.expr, &env)?); }
                let r = self.host.start_sub(&sub.model, given, sub.asynchronous, t.id)?;
                if sub.asynchronous { return self.outputs(s, pvs, t, &self.host.user(), Fields::new()) }
                match r.finished { Some(f) => return self.outputs(s, pvs, t, &self.host.user(), f), None => { wait(s, "sub"); self.limit(s, n, t, &ctx, &env)?; return Ok(false) } }
            }
            _ => {}
        }
        let env = self.env(pvs, Some(t));
        let inputs = self.inputs(&ctx, n, &env)?;
        let mut protected = false;
        if matches!(n.kind.as_str(), "internal3.write_records_to_source" | "internal3.write_records_to_source_23r3") {
            if let Some(update) = &s.update { protected = self.host.check_update(update, &inputs)? }
        }
        let results = if matches!(n.kind.as_str(), "core.0" | "core.7" | "internal.16") { Fields::new() } else { self.host.smart_service(&n.kind, &inputs)? };
        // The step doesn't pause: the process carries on with Success and Error, as Appian documents. The history says why.
        if n.kind == "internal3.integration" && results.get("Success").is_some_and(|v| !v.truthy()) {
            let error = results.get("Error").unwrap_or(&Value::Null);
            let detail = |key| error.field(key).map(Value::to_text).unwrap_or_default();
            let reason = format!("Integration failed: {} {}", detail("title"), detail("message"));
            self.event(s, t, "warning", &reason);
            self.log(s, n.id, "warning", &reason);
        }
        let mut ac = inputs;
        ac.extend(results);
        let on = self.outputs(s, pvs, t, &self.host.user(), ac)?;
        // The process's own write is the change it was protecting. Later writes are its own.
        // If its outputs fail, the write is undone and a retry still needs the check
        if protected { s.update = None; }
        Ok(on)
    }

    fn assignees(&self, n: &Node, ctx: &Ctx, env: &Env) -> R<Vec<Value>> {
        let mut who = vec![];
        // A lane that assigns its tasks wins, unless the step keeps its own assignees
        let lane = n.lane.and_then(|l| self.model.lanes.get(l.max(0) as usize)).filter(|l| l.assign && !l.assignees.is_empty() && (!n.own_assignees || n.assignees.is_empty()));
        for a in lane.map_or(&n.assignees, |l| &l.assignees) { match a.kind.as_str() { "expression" => who.extend(self.eval(ctx, &a.value, env)?.items()), k => who.push(Value::obj(k, &a.value)) } }
        who.retain(|v| !v.is_empty());
        Ok(who)
    }
    /// Check the current pool under the same identity and with the same task
    /// properties as a launch, without evaluating form inputs or creating work.
    pub fn quick_offer(&self, s: &State, pvs: &Fields, node: i64) -> R<(String, Vec<Value>)> {
        let n = self.node(node)?;
        if !n.quick_task || !s.quick.contains(&node) { return Err(ExprError::new("Quick task unavailable")) }
        let mut preview = State { next: s.next, ..Default::default() };
        self.push(&mut preview, node, node);
        let mut offer = (String::new(), vec![]);
        self.as_actor(node, |e| {
            let ctx = Ctx::new(e.host);
            let env = e.env(pvs, preview.tokens.first());
            offer.1 = e.assignees(n, &ctx, &env)?;
            offer.0 = if n.name.trim_start().starts_with('=') { e.eval(&ctx, &n.name, &env)?.to_text() } else { n.name.clone() };
            Ok(true)
        })?;
        Ok(offer)
    }
    /// Caller has checked membership under the process lock.
    pub fn start_quick(&self, s: &mut State, node: i64, user: &str) -> R<i64> {
        if !s.quick.contains(&node) || !self.node(node)?.quick_task { return Err(ExprError::new("Quick task unavailable")) }
        self.push(s, node, node);
        let t = s.tokens.last_mut().unwrap();
        t.quick_by = Some(user.into());
        t.joined = true;
        t.delayed = true;
        Ok(t.id)
    }
    fn inputs(&self, ctx: &Ctx, n: &Node, env: &Env) -> R<Fields> {
        let mut f = Fields::new();
        for p in &n.params {
            let v = if clean(&p.expr).is_empty() { Value::from_json(&p.value) } else { ctx.run(&p.expr, env)? };
            f.insert(p.name.clone(), if p.custom || Value::encrypted_type(&p.ty) { v.coerce(&p.ty)? } else { v });
        }
        Ok(f)
    }
    /// Starts the time limit of a step that waits, if it has one.
    fn limit(&self, s: &mut State, n: &Node, t: &Token, ctx: &Ctx, env: &Env) -> R<()> {
        if let Some((due, to)) = self.exception(s, n, ctx, env)? {
            self.host.set_timer(t.id, due)?;
            if let Some(x) = s.tokens.iter_mut().find(|x| x.id == t.id) { x.exception_to = Some(to) }
        }
        Ok(())
    }
    fn exception(&self, s: &State, n: &Node, ctx: &Ctx, env: &Env) -> R<Option<(NaiveDateTime, i64)>> {
        let mut first = None;
        for timer in &n.exceptions {
            let to = timer.to.ok_or_else(|| ExprError::new("Choose a destination for the exception flow"))?;
            self.node(to)?;
            let due = self.due(s, ctx, timer, env)?;
            if first.is_none_or(|(at, _)| due < at) { first = Some((due, to)) }
        }
        Ok(first)
    }
    fn due(&self, s: &State, ctx: &Ctx, t: &Timer, env: &Env) -> R<NaiveDateTime> {
        if !t.absolute.trim().is_empty() {
            return ctx.run(&t.absolute, env)?.datetime().ok_or_else(|| ExprError::new("A timer needs a date or date and time"))
        }
        let (mut months, mut days, mut secs) = (0f64, 0f64, 0f64);
        for (u, x) in &t.amounts {
            let v = self.eval(ctx, x, env)?.num().unwrap_or(0.0);
            match u.as_str() {
                "months" => months += v, "weeks" => days += v * 7.0, "days" => days += v,
                "hours" => secs += v * 3600.0, "minutes" => secs += v * 60.0,
                "seconds" => secs += v, _ => (),
            }
        }
        if !(months + days + secs).is_finite() { return Err(ExprError::new("A wait needs a finite amount of time")) }
        let now = self.host.now();
        // Never round-trip elapsed waits through an ambiguous local hour.
        if months.trunc() != 0.0 || days.trunc() != 0.0 {
            let tz = zone::parse(if s.zone.is_empty() { self.host.zone() } else { &s.zone })?;
            let local = zone::wall(now, tz)?;
            let whole = chrono::Months::new(months.abs().min(1200.0) as u32);
            let shifted = if months < 0.0 { local.checked_sub_months(whole) } else { local.checked_add_months(whole) }
                .and_then(|d| d.checked_add_signed(Duration::days(days.clamp(-100000.0, 100000.0) as i64)))
                .ok_or_else(|| ExprError::new("Timer outside the date range"))?;
            secs += (zone::utc_lenient(shifted, tz)? - now).num_seconds() as f64;
        }
        secs += months.fract() * 2_592_000.0 + days.fract() * 86400.0;
        now.checked_add_signed(Duration::seconds(secs.clamp(0.0, 3e9) as i64))
            .ok_or_else(|| ExprError::new("Timer outside the date range"))
    }
    /// Follows gateway rules: the first match for XOR, every match otherwise.
    // Carry navigation along the actual route. Another marked path may reach the same task.
    fn follow(&self, s: &mut State, n: &Node, t: &Token, to: i64, single: bool) {
        self.push(s, to, n.id);
        if !single || n.multi.is_some() || !n.to.iter().any(|c| c.to == to && c.chained) { return }
        if !self.node(to).is_ok_and(|next| next.multi.is_none() && next.join == Join::Each) { return }
        let origin = match n.kind.as_str() {
            "core.0" => Some((0,0)),
            "internal.17" => Some((t.id,0)),
            _ => t.chain,
        };
        if let Some((id,steps)) = origin.filter(|&(_,count)| count < 50) {
            let next = s.tokens.last_mut().unwrap();
            next.chain = Some((id,steps+1));
            next.merged = n.kind != "internal.17" && (t.merged || matches!(n.kind.as_str(), "core.2" | "core.5") && self.incoming(n.id).len() > 1);
        }
    }

    fn choose(&self, s: &mut State, pvs: &mut Fields, n: &Node, t: &Token, ctx: &Ctx, one: bool) -> R<bool> {
        let env = self.env(pvs, None);
        let mut go = vec![];
        for r in &n.rules {
            if !self.eval(ctx, &r.expr, &env)?.truthy() { continue }
            let target = if r.to == -1 {
                self.model.implicit_end(n).ok_or_else(|| ExprError::new("Choose an explicit destination for the gateway rule"))?
            } else { r.to };
            go.push(target);
            if one { break }
        }
        if go.is_empty() { go.extend(n.default_to.or_else(|| n.to.iter().map(|c| c.to).find(|c| !n.rules.iter().any(|r| r.to == *c)))); }
        if go.is_empty() { return Err(ExprError::new("No path matches and this gateway has no default path")) }
        self.completed(s, n, t);
        let single = go.len() == 1;
        for g in go {
            *s.paths.entry(n.id).or_default().entry(g).or_default() += 1;
            self.follow(s, n, t, g, single)
        }
        Ok(false)
    }

    /// Completes a waiting or running step with its results, saves outputs and moves on.
    pub fn finish(&self, s: &mut State, pvs: &mut Fields, t: &Token, ac: Fields) -> R<bool> {
        let Some(t) = s.tokens.iter().find(|x| x.id == t.id && x.state == t.state).cloned() else { return Ok(false) };
        // The person who submitted a task remains its owner, even on designer-run mappings.
        self.as_actor(t.node, |e| e.outputs(s, pvs, &t, &self.host.user(), ac))
    }
    fn outputs(&self, s: &mut State, pvs: &mut Fields, t: &Token, owner: &str, ac: Fields) -> R<bool> {
        let n = self.node(t.node)?;
        let ctx = Ctx::new(self.host);
        let env = self.env(pvs, Some(t));
        for (k, v) in &ac { env.set("ac", k, v.clone()); }
        env.set("tp", "owner", Value::obj("user", owner));
        let mut set = vec![];
        for p in n.params.iter().filter(|p| !p.save_to.is_empty()) { set.push((p.save_to.clone(), ac.iter().find(|(k, _)| k.eq_ignore_ascii_case(&p.name)).map_or(Value::Null, |x| x.1.clone()))) }
        for o in &n.outputs { set.push((o.target.clone(), self.eval(&ctx, &o.expr, &env)?)) }
        if let Some(x) = n.sub.as_ref().filter(|x| !x.asynchronous) {
            for o in &x.outputs {
                let key = crate::model::output_name(&o.expr);
                let value = match ac.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)) {
                    Some((_, v)) => v.clone(),
                    None => {
                        let warning = format!("The subprocess has no output named {key}. Used null.");
                        self.event(s, t, "warning", &warning);
                        self.log(s, n.id, "warning", &warning);
                        Value::Null
                    }
                };
                set.push((o.target.clone(), value));
            }
        }
        let repeated = t.instance.is_some();
        if !set.is_empty() {
            let mut next = pvs.clone();
            for (target, v) in set { self.save(&mut next, &target, v, repeated)? }
            *pvs = next;
        }
        self.depart(s, t, n, false)
    }

    /// A partial join has arrivals but no waiting token. Release one round
    /// only, preserving any arrivals for subsequent rounds.
    pub fn repair_join(&self, s: &mut State, node: i64, action: &str, path: Option<i64>) -> R<()> {
        let n = self.node(node)?;
        if !matches!(action, "skip" | "restart") || s.tokens.iter().any(|t| t.node == node)
            || !s.arrived.get(&node).is_some_and(|a| !a.is_empty()) {
            return Err(ExprError::new("This join is no longer waiting"))
        }
        let have = s.arrived.get_mut(&node).unwrap();
        for from in self.incoming(node) {
            if let Some(i) = have.iter().position(|x| *x == from) { have.remove(i); }
        }
        s.join_times.get_mut(&node).and_then(VecDeque::pop_front);
        self.push(s, n.id, -1);
        s.tokens.last_mut().unwrap().joined = true;
        if action == "restart" {
            self.log(s, node, action, &n.name);
            Ok(())
        } else {
            self.repair(s, s.next, action, path)
        }
    }

    /// Leaves the task `id` undone and opens the task at `node` again, the one before it in a chain. What the steps
    /// between them did stays, and they run again when the task is finished again.
    /// `origin` is the task before that one, or 0, so people can step back again.
    pub fn back(&self, s: &mut State, id: i64, node: i64, origin: i64) -> R<()> {
        let to = self.node(node)?;
        let i = s.tokens.iter().position(|t| t.id == id && t.state == "task").ok_or_else(|| ExprError::new("This task is no longer open"))?;
        let single = |n: &Node| n.kind == "internal.17" && n.multi.is_none();
        if !to.allows_back || s.tokens[i].merged || !single(to) || !single(self.node(s.tokens[i].node)?) { return Err(ExprError::new("You can't go back from this task")) }
        let old = s.tokens.remove(i);
        self.event(s, &old, "back", &to.name);
        self.push(s, node, to.id);
        let t = s.tokens.last_mut().unwrap();
        t.joined = true;
        // It opens at once: whatever it waited for before it started has been
        t.delayed = true;
        t.chain = Some((origin, 1));
        self.log(s, node, "back", &to.name);
        Ok(())
    }

    /// Skip deliberately bypasses all output mappings. Restart retires the old
    /// token so delayed tasks, messages and timer jobs cannot affect its replacement.
    pub fn repair(&self, s: &mut State, id: i64, action: &str, path: Option<i64>) -> R<()> {
        let t = s.tokens.iter().find(|t| t.id == id && t.state != "queued").cloned()
            .ok_or_else(|| ExprError::new("This step is no longer waiting"))?;
        let n = self.node(t.node)?;
        match action {
            "skip" => {
                if matches!(n.kind.as_str(), "core.3" | "core.4" | "core.5") {
                    let to = path.filter(|to| n.to.iter().any(|c| c.to == *to))
                        .ok_or_else(|| ExprError::new("Choose an outgoing flow"))?;
                    if n.kind == "core.5" && !t.joined {
                        s.join_times.get_mut(&n.id).and_then(VecDeque::pop_front);
                        if let Some(have) = s.arrived.get_mut(&n.id) {
                            for x in self.incoming(n.id).into_iter().filter(|x| *x != t.from) {
                                if let Some(i) = have.iter().position(|y| *y == x) { have.remove(i); }
                            }
                        }
                    }
                    s.tokens.retain(|x| x.id != id);
                    self.push(s, to, n.id);
                } else {
                    self.depart(s, &t, n, true)?;
                }
            }
            "resume" if t.state != "error" && t.state != "rule" => return Err(ExprError::new("Resume a failed step or a rule wait")),
            "resume" | "restart" => {
                let k = s.tokens.iter_mut().find(|x| x.id == id).unwrap();
                if action == "restart" || k.state == "rule" || (k.results.is_none() && n.kind == "internal.38") {
                    s.next += 1;
                    k.id = s.next;
                    k.alerted = false;
                    k.deadline = None;
                    k.exception_to = None;
                    k.correlation.clear();
                    k.results = None;
                    // Its escalations start over too
                    k.sent.clear();
                    k.priority = None;
                }
                k.state = "ready".into();
                k.message.clear();
            }
            _ => return Err(ExprError::new("Choose a repair action")),
        }
        self.event(s, &t, action, "");
        self.log(s, t.node, action, &n.name);
        Ok(())
    }

    fn depart(&self, s: &mut State, t: &Token, n: &Node, skipped: bool) -> R<bool> {
        let repeated = t.instance.is_some();
        s.tokens.retain(|x| x.id != t.id);
        if t.quick_by.is_some() {
            if !skipped { self.completed(s, n, t); }
            return Ok(false)
        }
        // Repeated steps leave together, once the last one finishes, unless the step moves on earlier
        if repeated {
            let mut left = 0;
            for x in s.tokens.iter_mut().filter(|x| x.node == t.node && x.batch == t.batch && x.instance.is_some()) {
                if left == 0 && x.state == "queued" { x.state = "ready".into() }
                left += 1;
            }
            let total = t.instance.map_or(1, |i| i.1);
            if !match t.quota { None => left == 0, Some(0) => true, Some(n) => total - left == n.min(total) } {
                if !skipped { self.event(s, t, "completed", ""); }
                return Ok(false)
            }
        }
        if skipped {
            for c in &n.to { self.push(s, c.to, n.id) }
            Ok(false)
        } else {
            self.leave(s, n, t)
        }
    }
    fn save(&self, pvs: &mut Fields, target: &str, v: Value, append: bool) -> R<()> {
        // Targets can be a variable, a field (pv!order.total) or an index (pv!order[field])
        let env = Env::root();
        for p in &self.model.pvs {
            let t = Target { scope: "pv".into(), name: p.name.clone(), path: vec![], ty: None };
            env.bind("pv", &p.name, Binding { value: pvs.get(&p.name).cloned().unwrap_or(Value::Null), target: Some(t), origin: None });
        }
        let t = Ctx::new(self.host).target_of(&papillon_expr::parse(target)?, &env)?;
        let t = t.ok_or_else(|| ExprError::new(format!("There is no process variable named {target}")))?;
        let p = self.model.pvs.iter().find(|p| p.name == t.name).expect("bound above");
        let cur = pvs.get(&p.name).cloned().unwrap_or(Value::Null);
        let new = if append && t.path.is_empty() && p.ty.ends_with("?list") { let mut l = cur.items(); l.extend(v.items()); Value::list(l) } else { papillon_expr::eval::set_path(&cur, &t.path, &v)? };
        let new = new.coerce(&p.ty)?;
        new.check_nesting()?;
        pvs.insert(p.name.clone(), new);
        Ok(())
    }
    fn leave(&self, s: &mut State, n: &Node, t: &Token) -> R<bool> {
        self.completed(s, n, t);
        for c in &n.to {
            if matches!(n.kind.as_str(), "core.2" | "core.5") {
                *s.paths.entry(n.id).or_default().entry(c.to).or_default() += 1;
            }
            self.follow(s, n, t, c.to, n.to.len() == 1)
        }
        Ok(false)
    }
    fn timeout(&self, s: &mut State, t: &Token, n: &Node, to: i64) {
        // An exception interrupts this execution of the activity, including queued instances.
        s.tokens.retain(|x| x.id != t.id);
        if t.instance.is_some() {
            self.interrupt(s, |x| x.node == t.node && x.batch == t.batch && x.instance.is_some(), "cancelled");
        }
        self.event(s, t, "timed out", "");
        self.log(s, n.id, "timed out", &n.name);
        self.push(s, to, n.id);
    }
    /// Something a step waited for has come: a timer, a message or a subprocess's results. A failure here must show on
    /// the step like any other. Failing the job instead would leave the process waiting for something that never comes again.
    pub fn arrive(&self, s: &mut State, pvs: &mut Fields, t: &Token, ac: Fields) -> R<()> {
        let n = self.node(t.node)?;
        let before = pvs.clone();
        if let Err(e) = self.host.run_node(&self.model.uuid, t.node, &mut || self.finish(s, pvs, t, ac.clone())) {
            *pvs = before;
            s.tokens.retain(|x| x.id != t.id);
            s.tokens.push(Token { state: "error".into(), message: e.message.clone(), results: Some(Value::map(ac).to_storage()), ..t.clone() });
            self.event(s, t, "error", &e.message);
            self.log(s, t.node, "error", &format!("{}: {}", n.name, e.message));
        }
        Ok(())
    }
    /// A timer fired. Returns false if its token has already moved on.
    pub fn timer(&self, s: &mut State, pvs: &mut Fields, token: i64) -> R<bool> {
        let Some(t) = s.tokens.iter().find(|t| t.id == token).cloned() else { return Ok(false) };
        let n = self.node(t.node)?;
        match t.state.as_str() {
            // Under a new number, so a wake-up that is delivered twice can't touch the step once it runs
            "timer" if n.kind != "core.7" => { s.next += 1; let id = s.next; if let Some(x) = s.tokens.iter_mut().find(|x| x.id == token) { x.id = id; x.state = "ready".into() } }
            "timer" => if let Some(to) = t.exception_to { self.timeout(s, &t, n, to) }
                else { self.arrive(s, pvs, &t, Fields::new())? },
            "rule" => if let Some(x) = s.tokens.iter_mut().find(|x| x.id == token) { x.state = "ready".into() },
            "task" => { // an exception timer replaces the task's normal exit
                // Existing waiting tasks predate saved exception destinations.
                let Some(to) = t.exception_to.or_else(|| n.exceptions.first()?.to) else { return Ok(false) };
                self.timeout(s, &t, n, to);
            }
            "message" | "sub" => { let Some(to) = t.exception_to else { return Ok(false) }; self.timeout(s, &t, n, to) }
            _ => return Ok(false),
        }
        Ok(true)
    }
    /// What a step waited for won't come any more. Returns false if it no longer waits.
    pub fn fail(&self, s: &mut State, token: i64, waiting: &str, why: &str) -> bool {
        let Some(t) = s.tokens.iter_mut().find(|t| t.id == token && t.state == waiting) else { return false };
        t.state = "error".into(); t.message = why.into();
        let node = t.node;
        let failed = t.clone();
        self.event(s, &failed, "error", why);
        self.log(s, node, "error", why);
        true
    }
    /// An escalation's time came. Does nothing if the task was finished meanwhile.
    pub fn escalate(&self, s: &mut State, pvs: &mut Fields, token: i64, index: usize) -> R<bool> {
        let Some(t) = s.tokens.iter().find(|t| t.id == token && t.state == "task").cloned() else { return Ok(false) };
        self.as_actor(t.node, |actor| actor.escalation(s, pvs, &t, index))
    }
    fn escalation(&self, s: &mut State, pvs: &Fields, t: &Token, index: usize) -> R<bool> {
        let n = self.node(t.node)?;
        if t.sent.contains(&index) { return Ok(false) }
        let Some(e) = n.escalations.get(index) else { return Ok(false) };
        let (ctx, env) = (Ctx::new(self.host), self.env(pvs, Some(t)));
        let people = |l: &[crate::model::Assignee]| -> R<Vec<Value>> { let mut v = vec![]; for a in l { match a.kind.as_str() { "expression" => v.extend(self.eval(&ctx, &a.value, &env)?.items()), k => v.push(Value::obj(k, &a.value)) } } v.retain(|x| !x.is_empty()); Ok(v) };
        let (reassign, email) = (people(&e.reassign)?, people(&e.email)?);
        let message = if e.message.trim_start().starts_with('=') { self.eval(&ctx, &e.message, &env)?.to_text() } else { e.message.clone() };
        let now = self.task_priority(n, t);
        let priority = match e.priority.as_str() { "raise" => Some((now - 1).max(0)), "lower" => Some((now + 1).min(2)), "high" => Some(0), "normal" => Some(1), "low" => Some(2), _ => None };
        // A message that can't be sent doesn't keep the task from moving on to someone else
        let sent = e.send.as_ref().map_or(Ok(()), |m| {
            let inputs = [("ProcessModel".into(), self.eval(&ctx, &m.process_model, &env)?),
                ("Correlation".into(), self.eval(&ctx, &m.correlation, &env)?),
                ("Body".into(), self.eval(&ctx, &m.body, &env)?)].into_iter().collect();
            self.host.smart_service("papillon.send-message", &inputs).map(|_| ())
        });
        self.host.escalate(t.id, reassign, email, message, priority)?;
        if let Some(x) = s.tokens.iter_mut().find(|x| x.id == t.id) {
            if priority.is_some() { x.priority = priority }
            if e.send.is_some() { x.sent.push(index) }
        }
        if let Err(e) = sent {
            let message = format!("{}: the escalation's message wasn't sent. {e}", n.name);
            self.event(s, t, "error", &message);
            self.log(s, n.id, "error", &message);
        }
        self.event(s, t, "escalated", "");
        self.log(s, n.id, "escalated", &n.name);
        Ok(true)
    }
    /// Puts failed steps back in line. A new subprocess gets a new wait, so the time limit of the last one can't end it.
    pub fn retry(&self, s: &mut State) { for t in &mut s.tokens { if t.state == "error" {
        t.state = "ready".into(); t.message.clear();
        if t.results.is_none() && self.node(t.node).is_ok_and(|n| n.kind == "internal.38") { s.next += 1; t.id = s.next; t.exception_to = None; }
    } } }
}

impl Model {
    /// Can any current path still supply the missing arrivals? Allow every future
    /// decision and exception, but never cross a join using its own blocked output.
    pub fn stuck_join(&self, arrived: &BTreeMap<i64, Vec<i64>>, live: &[i64]) -> Option<String> {
        use std::collections::{BTreeSet, HashMap, HashSet};
        if arrived.values().all(Vec::is_empty) { return None }
        let nodes: HashMap<_,_> = self.nodes.iter().map(|n| (n.id,n)).collect();
        let mut missing: HashMap<_,BTreeSet<_>> = self.nodes.iter()
            .filter(|n| n.join == Join::All || matches!(n.kind.as_str(),"core.2" | "core.5"))
            .map(|n| (n.id,BTreeSet::new())).collect();
        for n in &self.nodes {
            for c in &n.to {
                if let Some(need) = missing.get_mut(&c.to) { need.insert(n.id); }
            }
        }
        for (id,have) in arrived {
            if let Some(need) = missing.get_mut(id) { for from in have { need.remove(from); } }
        }
        let mut pending = live.to_vec();
        let mut seen = HashSet::new();
        while let Some(id) = pending.pop() {
            if !seen.insert(id) { continue }
            let n = nodes.get(&id)?;
            if n.kind == "core.1" {
                if n.terminate { return None }
                continue
            }
            for to in n.to.iter().map(|c| c.to).chain(n.exceptions.iter().chain(&n.timers).filter_map(|t| t.to)) {
                if let Some(need) = missing.get_mut(&to) {
                    need.remove(&id);
                    if !need.is_empty() { continue }
                }
                pending.push(to);
            }
        }
        let label = |id: &i64| nodes.get(id).map(|n| n.name.clone()).filter(|s| !s.is_empty()).unwrap_or_else(|| format!("Step {id}"));
        arrived.iter().find_map(|(id,have)| {
            let need = missing.get(id)?;
            if have.is_empty() || need.is_empty() { return None }
            Some(format!("{} is waiting for {}. No active path can supply the missing input.",
                label(id), need.iter().map(label).collect::<Vec<_>>().join(", ")))
        })
    }

    /// Static candidates only. Runtime navigation uses Token.chain to distinguish
    /// routes that converge on the same task.
    pub fn chained_tasks(&self, from: i64) -> Vec<i64> {
        let mut found = vec![];
        let mut seen = std::collections::HashSet::from([from]);
        let mut at = vec![from];
        // Appian's limit on the steps in one chain
        for _ in 0..50 {
            let mut next = vec![];
            for id in at {
                let Some(step) = self.nodes.iter().find(|n| n.id == id).filter(|n| n.multi.is_none()) else { continue };
                for to in step.to.iter().filter(|f| f.chained).map(|f| f.to) {
                    if !seen.insert(to) { continue }
                    let Some(n) = self.nodes.iter().find(|n| n.id == to).filter(|n| n.multi.is_none() && n.join == Join::Each) else { continue };
                    if n.kind == "internal.17" { found.push(to) } else { next.push(to) }
                }
            }
            at = next;
        }
        found
    }
}
