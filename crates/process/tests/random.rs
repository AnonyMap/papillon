//! Random process models, moved on in a random order. Whatever the model, the engine must not crash, must always leave
//! something that can move the process on, and must end with nothing left over. The models are the same on every run.
use papillon_expr::{value::Fields, ExprError, Host, Value};
use papillon_process::{model::*, *};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

#[derive(Default)]
struct H {
    tasks: RefCell<HashMap<i64, Option<chrono::NaiveDateTime>>>,
    messages: RefCell<HashSet<i64>>,
    timers: RefCell<HashSet<i64>>,
    subs: RefCell<HashSet<i64>>,
    services: RefCell<HashSet<i64>>,
    escalations: RefCell<HashSet<(i64, usize)>>,
    seed: RefCell<u64>,
}
impl Host for H { fn now(&self) -> chrono::NaiveDateTime { Default::default() } }
impl RecordCheck for H { fn check_update(&self, _: &RecordUpdate, _: &Fields) -> Result<bool, ExprError> { Ok(true) } }
impl ProcHost for H {
    fn create_task(&self, t: TaskSpec) -> Result<(), ExprError> { assert!(self.tasks.borrow_mut().insert(t.token, t.deadline).is_none()); Ok(()) }
    fn set_timer(&self, t: i64, _: chrono::NaiveDateTime) -> Result<(), ExprError> { assert!(self.timers.borrow_mut().insert(t), "duplicate wake-up"); Ok(()) }
    fn set_escalation(&self, token: i64, index: usize, _: chrono::NaiveDateTime) -> Result<(), ExprError> {
        assert!(self.escalations.borrow_mut().insert((token, index)), "duplicate escalation");
        Ok(())
    }
    fn start_sub(&self, _: &str, _: Fields, _: bool, token: i64) -> Result<Started, ExprError> {
        let done = pick(&mut self.seed.borrow_mut(), 2) == 0;
        assert!(self.subs.borrow_mut().insert(token), "duplicate subprocess");
        Ok(Started { id: 9, finished: done.then(Fields::new) })
    }
    fn smart_service(&self, kind: &str, inputs: &Fields) -> Result<Fields, ExprError> {
        if kind == "papillon.send-message" {
            assert!(self.messages.borrow_mut().insert(inputs["Body"].int().unwrap()), "duplicate message");
            return Ok(Fields::new())
        }
        if pick(&mut self.seed.borrow_mut(), 6) == 0 { return Err(ExprError::new("offline")) }
        assert!(self.services.borrow_mut().insert(inputs["Token"].int().unwrap()), "duplicate successful service");
        Ok(Fields::new())
    }
}
fn pick(seed: &mut u64, n: usize) -> usize {
    *seed ^= *seed << 13; *seed ^= *seed >> 7; *seed ^= *seed << 17;
    (*seed >> 11) as usize % n.max(1)
}
fn interval() -> Vec<(String, String)> { vec![("minutes".into(), "5".into())] }
fn soon() -> Vec<Timer> { vec![Timer { amounts: interval(), ..Default::default() }] }

fn model(r: &mut u64) -> Model {
    let count = 4 + pick(r, 8) as i64;
    let mut nodes = vec![];
    for id in 0..count {
        let last = id == count - 1;
        let kind = if id == 0 { "core.0" } else if last { "core.1" } else {
            ["internal.16", "internal.17", "internal.38", "core.2", "core.3", "core.4", "core.7", "papillon.receive-message", "service", "internal.17"][pick(r, 10)] };
        let mut n = Node { id, kind: kind.into(), name: format!("n{id}"), ..Default::default() };
        // Mostly forward, sometimes back, through a wait so tight loops do not dominate the test
        let any = |r: &mut u64| if matches!(kind, "core.7" | "papillon.receive-message") && pick(r, 3) == 0 && id > 1 { 1 + pick(r, id as usize) as i64 } else { id + 1 + pick(r, (count - id - 1).min(3) as usize) as i64 };
        if !last {
            let mut to = vec![any(r)];
            if pick(r, 3) == 0 { let x = any(r); if !to.contains(&x) { to.push(x) } }
            if matches!(kind, "core.3" | "core.4") {
                let end = count - 1;
                if !to.contains(&end) { to.push(end) }
                n.rules = to.iter().take(to.len() - 1).map(|t| Rule { expr: ["true", "false", "pv!n > 3"][pick(r, 3)].into(), to: *t }).collect();
                n.default_to = Some(end);
            }
            n.to = to.into_iter().map(|to| Conn { to, chained: pick(r, 3) == 0, ..Default::default() }).collect();
        } else { n.terminate = pick(r, 4) == 0 }
        n.outputs = if kind == "internal.16" { vec![Output { target: "n".into(), expr: "pv!n + 1".into() }] } else { vec![] };
        if !kind.starts_with("core.") {
            if pick(r, 4) == 0 { n.timers = soon() }
            if n.to.iter().all(|c| c.to > id) && pick(r, 4) == 0 { n.multi = Some(Multi { kind: 4, expr: pick(r, 4).to_string(), sequential: pick(r, 3) == 0, after: ["", "each", "first", "count"][pick(r, 4)].into(), count: "2".into() }) }
            n.reentry = ["", "", "keep", "replace"][pick(r, 4)].into();
        }
        if pick(r, 5) == 0 && kind != "core.2" { n.join = [Join::All, Join::First][pick(r, 2)] }
        match kind {
            "internal.17" => n.assignees = vec![Assignee { kind: "user".into(), value: "ana".into() }],
            "internal.38" => n.sub = Some(Sub { model: "child".into(), asynchronous: pick(r, 3) == 0, ..Default::default() }),
            "core.7" => n.timers = soon(),
            "service" => n.params = vec![Param { name: "Token".into(), expr: "tp!id".into(), ..Default::default() }],
            "papillon.receive-message" => n.params = vec![Param { name: "Correlation".into(), expr: "\"k\"".into(), ..Default::default() }],
            _ => {}
        }
        if kind == "internal.17" {
            n.allows_back = n.multi.is_none();
            n.quick_task = n.multi.is_none() && n.timers.is_empty() && pick(r, 4) == 0;
            if n.quick_task { n.reentry.clear(); n.allows_back = false; }
            n.deadline = Some(Deadline { amount: "2".into(), unit: "hours".into(), ..Default::default() });
            n.escalations.push(Escalation { amounts: interval(), priority: "raise".into(),
                send: Some(SendMessage { process_model: r#""inbox""#.into(), correlation: "pp!id".into(), body: "tp!id".into() }), ..Default::default() });
        }
        if n.delays() && pick(r, 2) == 0 {
            n.repeat = Some(Repeat { amounts: interval(), end: "count".into(), value: "3".into() });
        }
        if matches!(kind, "internal.17" | "papillon.receive-message" | "internal.38" | "core.7") && pick(r, 3) == 0 { n.exceptions = soon(); n.exceptions[0].to = Some(count - 1) }
        nodes.push(n);
    }
    // Give some walks a pair of chained forms with a real way back.
    if pick(r, 10) == 0 {
        for id in 1..=2 {
            nodes[id] = Node { id: id as i64, kind: "internal.17".into(), allows_back: true,
                assignees: vec![Assignee { kind: "user".into(), value: "ana".into() }],
                deadline: Some(Deadline { amount: "2".into(), unit: "hours".into(), ..Default::default() }),
                to: vec![Conn { to: id as i64 + 1, chained: true, ..Default::default() }], ..Default::default() };
        }
        nodes[0].to = vec![Conn { to: 1, ..Default::default() }];
    }
    Model { pvs: vec![Pv { name: "n".into(), ty: "Integer".into(), value: 1.into(), ..Default::default() }], nodes, ..Default::default() }
}

#[test]
fn random_models_always_have_a_way_on() {
    let (mut ended, mut moves) = (0, 0);
    let (mut quick, mut repeats, mut sent, mut exceptions, mut back, mut cancelled) = (0,0,0,0,0,0);
    let cases = std::env::var("RANDOM_MODELS").map_or(1500u64, |v| v.parse().unwrap());
    for case in 0..cases {
        let r = &mut (0x9E37_79B9_7F4A_7C15u64.wrapping_mul(case + 1) | 1);
        let m = model(r);
        let h = H { seed: RefCell::new(*r), ..Default::default() };
        let e = Engine { model: &m, host: &h, pid: 1, initiator: "ana".into(), started: Default::default(), name: String::new() };
        let mut p = Engine::initial_pvs(&m, &Fields::new()).unwrap();
        let mut s = e.start();
        let mut flow = e.run(&mut s, &mut p);
        let mut finished = HashMap::new();
        for step in 0..=60 {
            s = serde_json::from_value(serde_json::to_value(&s).unwrap()).unwrap();
            let vars = Value::map(p).to_storage();
            p = Value::from_storage(&vars).fields().unwrap().clone();
            let show = || format!("case {case}: {flow:?}\n{:#?}\n{:#?}", s, m.nodes);
            let ids: HashSet<_> = s.tokens.iter().map(|t| t.id).collect();
            assert_eq!(ids.len(), s.tokens.len(), "two places with one number, {}", show());
            assert!(s.tokens.iter().all(|t| t.state != "ready"), "a step was left behind, {}", show());
            // Queued instances need one that runs
            for t in s.tokens.iter().filter(|t| t.state == "queued") { assert!(s.tokens.iter().any(|x| x.batch == t.batch && x.node == t.node && x.state != "queued"), "a queue nobody moves, {}", show()) }
            for t in &s.tokens {
                if t.exception_to.is_some() { assert!(h.timers.borrow().contains(&t.id), "missing exception, {}", show()) }
                let known = match t.state.as_str() {
                    "task" => h.tasks.borrow().get(&t.id) == Some(&Some(e.started + chrono::Duration::hours(2))),
                    "timer" => h.timers.borrow().contains(&t.id),
                    "sub" => h.subs.borrow().contains(&t.id),
                    _ => true,
                };
                assert!(known, "nothing will wake {t:?}, {}", show());
            }
            match flow {
                Flow::Completed => {
                    assert!(s.tokens.is_empty() && s.quick.is_empty() && s.arrived.values().all(Vec::is_empty) && s.join_times.values().all(|q| q.is_empty()), "{}", show());
                    let saved = serde_json::to_value(&s).unwrap();
                    for &id in h.timers.borrow().iter() { assert!(!e.timer(&mut s, &mut p, id).unwrap()); }
                    for &(id, index) in h.escalations.borrow().iter() { assert!(!e.escalate(&mut s, &mut p, id, index).unwrap()); }
                    for n in m.nodes.iter().filter(|n| n.quick_task) { assert!(e.start_quick(&mut s, n.id, "ana").is_err()); }
                    assert_eq!(e.run(&mut s, &mut p), Flow::Completed);
                    assert_eq!(serde_json::to_value(&s).unwrap(), saved);
                    assert_eq!(Value::map(p).to_storage(), vars);
                    ended += 1;
                    break
                }
                Flow::Failed => assert!(s.tokens.iter().any(|t| t.state == "error"), "{}", show()),
                Flow::Active => {}
            }
            // A loop that never pauses is stopped, and trying again would only run it once more
            if s.tokens.iter().any(|t| t.message.starts_with("Stopped after")) { s.cancel(); flow = e.run(&mut s, &mut p); continue }
            // What has to do with a join nobody can satisfy any more shows in Monitor. Nothing else may stand still
            let open: Vec<_> = s.tokens.iter().filter(|t| t.state != "queued").cloned().collect();
            if open.is_empty() { assert!(s.arrived.values().any(|a| !a.is_empty()), "stuck, {}", show()); }
            if open.is_empty() || step == 59 || pick(r, 20) == 0 {
                s.cancel();
                cancelled += 1;
                flow = e.run(&mut s, &mut p);
                assert_eq!(flow, Flow::Completed);
                continue
            }
            if !s.quick.is_empty() && pick(r, 3) == 0 {
                let node = s.quick[pick(r, s.quick.len())];
                e.start_quick(&mut s, node, "ana").unwrap();
                quick += 1;
                flow = e.run(&mut s, &mut p);
                continue
            }
            let t = &open[pick(r, open.len())];
            moves += 1;
            let previous = t.chain.and_then(|(from, _)| finished.get(&from).map(|&node| (from, node)));
            match t.state.as_str() {
                _ if t.exception_to.is_some() && pick(r, 3) == 0 => {
                    assert!(e.timer(&mut s, &mut p, t.id).unwrap());
                    exceptions += 1;
                }
                "task" if !m.nodes[t.node as usize].escalations.is_empty() && t.sent.is_empty() && pick(r, 2) == 0 => {
                    assert!(h.escalations.borrow().contains(&(t.id, 0)), "unscheduled escalation in case {case}");
                    assert!(e.escalate(&mut s, &mut p, t.id, 0).unwrap());
                    assert!(h.messages.borrow().contains(&t.id));
                    s = serde_json::from_value(serde_json::to_value(&s).unwrap()).unwrap();
                    assert!(!e.escalate(&mut s, &mut p, t.id, 0).unwrap());
                    sent += 1;
                }
                "task" if previous.is_some() && !t.merged && pick(r, 2) == 0 => {
                    let (from, node) = previous.unwrap();
                    e.back(&mut s, t.id, node, from).unwrap();
                    back += 1;
                }
                "task" => {
                    e.finish(&mut s, &mut p, t, Fields::new()).unwrap();
                    if m.nodes[t.node as usize].allows_back { finished.insert(t.id, t.node); }
                }
                "message" | "sub" => e.arrive(&mut s, &mut p, t, Fields::new()).unwrap(),
                "error" if pick(r, 2) == 0 => e.retry(&mut s),
                "error" => { let to = m.nodes[t.node as usize].to.first().map(|c| c.to); e.repair(&mut s, t.id, ["skip", "restart"][pick(r, 2)], to).unwrap() }
                _ => { if t.occurrence.is_some() { repeats += 1; } let id = t.id; assert!(e.timer(&mut s, &mut p, id).unwrap(), "a timer without effect: {t:?}"); }
            }
            flow = e.run(&mut s, &mut p);
            if !s.tokens.iter().any(|x| x.id == t.id) {
                let after = serde_json::to_value(&s).unwrap();
                s = serde_json::from_value(after.clone()).unwrap();
                let values = p.clone();
                assert!(!e.timer(&mut s, &mut p, t.id).unwrap());
                assert!(!e.escalate(&mut s, &mut p, t.id, 0).unwrap());
                if t.state == "task" { e.finish(&mut s, &mut p, t, Fields::new()).unwrap(); }
                if matches!(t.state.as_str(), "message" | "sub") { e.arrive(&mut s, &mut p, t, Fields::new()).unwrap(); }
                assert_eq!(after, serde_json::to_value(&s).unwrap(), "replayed token in case {case}");
                assert_eq!(values, p);
            }
        }
    }
    eprintln!("{ended} ended in {moves} moves, {quick} quick tasks, {repeats} repeats, {sent} messages, {exceptions} exceptions, {back} back, {cancelled} cancelled");
    assert!([quick, repeats, sent, exceptions, back, cancelled].into_iter().all(|n| n > 0));
    assert_eq!(ended, cases);
    assert!(ended - cancelled > 300 && moves > 1500, "only {ended} ended in {moves} moves");
}
