//! Random process models, moved on in a random order. Whatever the model, the engine must not crash, must always leave
//! something that can move the process on, and must end with nothing left over. The models are the same on every run.
use papillon_expr::{value::Fields, ExprError, Host};
use papillon_process::{model::*, *};
use std::cell::RefCell;

#[derive(Default)]
struct H { tasks: RefCell<Vec<i64>>, timers: RefCell<Vec<i64>>, subs: RefCell<Vec<i64>>, seed: RefCell<u64> }
impl Host for H {}
impl RecordCheck for H { fn check_update(&self, _: &RecordUpdate, _: &Fields) -> Result<bool, ExprError> { Ok(true) } }
impl ProcHost for H {
    fn create_task(&self, t: TaskSpec) -> Result<(), ExprError> { self.tasks.borrow_mut().push(t.token); Ok(()) }
    fn set_timer(&self, t: i64, _: chrono::NaiveDateTime) -> Result<(), ExprError> { self.timers.borrow_mut().push(t); Ok(()) }
    fn start_sub(&self, _: &str, _: Fields, _: bool, token: i64) -> Result<Started, ExprError> {
        let done = pick(&mut self.seed.borrow_mut(), 2) == 0;
        if !done { self.subs.borrow_mut().push(token) }
        Ok(Started { id: 9, finished: done.then(Fields::new) })
    }
    fn smart_service(&self, _: &str, _: &Fields) -> Result<Fields, ExprError> {
        if pick(&mut self.seed.borrow_mut(), 6) == 0 { Err(ExprError::new("offline")) } else { Ok(Fields::new()) }
    }
}
fn pick(seed: &mut u64, n: usize) -> usize {
    *seed ^= *seed << 13; *seed ^= *seed >> 7; *seed ^= *seed << 17;
    (*seed >> 11) as usize % n.max(1)
}
fn soon() -> Vec<Timer> { vec![Timer { amounts: vec![("minutes".into(), "5".into())], ..Default::default() }] }

fn model(r: &mut u64) -> Model {
    let count = 4 + pick(r, 8) as i64;
    let mut nodes = vec![];
    for id in 0..count {
        let last = id == count - 1;
        let kind = if id == 0 { "core.0" } else if last { "core.1" } else {
            ["internal.16", "internal.17", "internal.38", "core.2", "core.3", "core.4", "core.7", "papillon.receive-message", "service", "internal.17"][pick(r, 10)] };
        let mut n = Node { id, kind: kind.into(), name: format!("n{id}"), ..Default::default() };
        // Mostly forward, sometimes back, as in a rework loop
        let any = |r: &mut u64| if pick(r, 7) == 0 && id > 1 { 1 + pick(r, id as usize) as i64 } else { id + 1 + pick(r, (count - id - 1).min(3) as usize) as i64 };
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
            if pick(r, 4) == 0 { n.multi = Some(Multi { kind: 4, expr: pick(r, 4).to_string(), sequential: pick(r, 3) == 0, after: ["", "each", "first", "count"][pick(r, 4)].into(), count: "2".into() }) }
            n.reentry = ["", "", "keep", "replace"][pick(r, 4)].into();
        }
        if pick(r, 5) == 0 && kind != "core.2" { n.join = [Join::All, Join::First][pick(r, 2)] }
        match kind {
            "internal.17" => n.assignees = vec![Assignee { kind: "user".into(), value: "ana".into() }],
            "internal.38" => n.sub = Some(Sub { model: "child".into(), asynchronous: pick(r, 3) == 0, ..Default::default() }),
            "core.7" => n.timers = soon(),
            "papillon.receive-message" => n.params = vec![Param { name: "Correlation".into(), expr: "\"k\"".into(), ..Default::default() }],
            _ => {}
        }
        if matches!(kind, "internal.17" | "papillon.receive-message") && pick(r, 4) == 0 { n.exceptions = soon(); n.exceptions[0].to = Some(count - 1) }
        nodes.push(n);
    }
    Model { pvs: vec![Pv { name: "n".into(), ty: "Integer".into(), value: 1.into(), ..Default::default() }], nodes, ..Default::default() }
}

#[test]
fn random_models_always_have_a_way_on() {
    let (mut ended, mut moves) = (0, 0);
    for case in 0..std::env::var("RANDOM_MODELS").map_or(1500u64, |v| v.parse().unwrap()) {
        let r = &mut (0x9E37_79B9_7F4A_7C15u64.wrapping_mul(case + 1) | 1);
        let m = model(r);
        let h = H { seed: RefCell::new(*r), ..Default::default() };
        let e = Engine { model: &m, host: &h, pid: 1, initiator: "ana".into(), started: Default::default(), name: String::new() };
        let mut p = Engine::initial_pvs(&m, &Fields::new()).unwrap();
        let mut s = e.start();
        let mut flow = e.run(&mut s, &mut p);
        for _ in 0..60 {
            let show = || format!("case {case}: {flow:?}\n{:#?}\n{:#?}", s, m.nodes);
            let ids: std::collections::HashSet<_> = s.tokens.iter().map(|t| t.id).collect();
            assert_eq!(ids.len(), s.tokens.len(), "two places with one number, {}", show());
            assert!(s.tokens.iter().all(|t| t.state != "ready"), "a step was left behind, {}", show());
            // Queued instances need one that runs
            for t in s.tokens.iter().filter(|t| t.state == "queued") { assert!(s.tokens.iter().any(|x| x.batch == t.batch && x.node == t.node && x.state != "queued"), "a queue nobody moves, {}", show()) }
            for t in &s.tokens {
                let known = match t.state.as_str() { "task" => h.tasks.borrow().contains(&t.id), "timer" => h.timers.borrow().contains(&t.id), "sub" => h.subs.borrow().contains(&t.id), _ => true };
                assert!(known, "nothing will wake {t:?}, {}", show());
            }
            match flow {
                Flow::Completed => { assert!(m.nodes.last().unwrap().terminate || s.tokens.is_empty(), "{}", show()); ended += 1; break }
                Flow::Failed => assert!(s.tokens.iter().any(|t| t.state == "error"), "{}", show()),
                Flow::Active => {}
            }
            // A loop that never pauses is stopped, and trying again would only run it once more
            if s.tokens.iter().any(|t| t.message.starts_with("Stopped after")) { break }
            // What has to do with a join nobody can satisfy any more shows in Monitor. Nothing else may stand still
            let open: Vec<_> = s.tokens.iter().filter(|t| t.state != "queued").cloned().collect();
            if open.is_empty() { assert!(s.arrived.values().any(|a| !a.is_empty()), "stuck, {}", show()); break }
            let t = open[pick(r, open.len())].clone();
            moves += 1;
            // The state goes through the database between any two moves
            s = serde_json::from_value(serde_json::to_value(&s).unwrap()).unwrap();
            match t.state.as_str() {
                "task" if pick(r, 4) > 0 => { e.finish(&mut s, &mut p, &t, Fields::new()).unwrap(); }
                "task" => { let id = t.id; e.timer(&mut s, &mut p, id).unwrap(); }
                "message" | "sub" => e.arrive(&mut s, &mut p, &t, Fields::new()).unwrap(),
                "error" if pick(r, 2) == 0 => e.retry(&mut s),
                "error" => { let to = m.nodes[t.node as usize].to.first().map(|c| c.to); e.repair(&mut s, t.id, ["skip", "restart"][pick(r, 2)], to).unwrap() }
                _ => { let id = t.id; assert!(e.timer(&mut s, &mut p, id).unwrap(), "a timer without effect: {t:?}"); }
            }
            flow = e.run(&mut s, &mut p);
        }
    }
    assert!(ended > 300 && moves > 1500, "only {ended} ended in {moves} moves");
}
