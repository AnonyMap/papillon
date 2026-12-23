use papillon_expr::{value::Fields, ExprError, Host, Value};
use papillon_process::{model::*, *};
use std::cell::RefCell;

#[derive(Default)] struct H { allow: RefCell<bool>, tasks: RefCell<Vec<(i64, String, String)>>, timers: RefCell<Vec<i64>>, subs: RefCell<Vec<(String, Fields)>>, services: RefCell<Vec<String>>, fail: RefCell<bool> }
impl Host for H {}
impl RecordCheck for H {
    fn check_update(&self, update: &RecordUpdate, _: &Fields) -> Result<bool, ExprError> {
        assert_eq!(update.original["title"], "Before");
        if *self.allow.borrow() { return Ok(true) }
        Err(ExprError::new("changed"))
    }
}
impl ProcHost for H {
    fn create_task(&self, t: TaskSpec) -> Result<(), ExprError> { self.tasks.borrow_mut().push((t.token, t.name, t.assignees[0].to_text())); Ok(()) }
    fn set_timer(&self, t: i64, _: chrono::NaiveDateTime) -> Result<(), ExprError> { self.timers.borrow_mut().push(t); Ok(()) }
    fn start_sub(&self, m: &str, i: Fields, _: bool, _: i64) -> Result<Started, ExprError> { self.subs.borrow_mut().push((m.into(), i)); Ok(Started { id: 9, finished: Some([("answer".to_string(), Value::Int(42))].into_iter().collect()) }) }
    fn smart_service(&self, k: &str, _: &Fields) -> Result<Fields, ExprError> { if *self.fail.borrow() {
        if k == "internal3.integration" { return Ok([("Success".into(), Value::Bool(false)),
            ("Error".into(), Value::map([("message".into(), Value::text("HTTP 503"))].into_iter().collect()))].into_iter().collect()) }
        return Err(ExprError::new("offline"))
    } self.services.borrow_mut().push(k.into()); Ok(Fields::new()) }
}
fn n(id: i64, kind: &str, to: &[i64]) -> Node { Node { id, kind: kind.into(), name: format!("n{id}"), to: to.iter().map(|t| Conn { to: *t, ..Default::default() }).collect(), ..Default::default() } }
fn out(t: &str, e: &str) -> Output { Output { target: t.into(), expr: e.into() } }
fn pv(name: &str, ty: &str) -> Pv { Pv { name: name.into(), ty: ty.into(), parameter: true, ..Default::default() } }
fn go(m: &Model, h: &H, given: &[(&str, Value)]) -> (State, Fields, Flow) {
    let e = eng(m, h); let g = given.iter().map(|(k, v)| (k.to_string(), v.clone())).collect();
    let mut p = Engine::initial_pvs(m, &g).unwrap(); let mut s = e.start(); let f = e.run(&mut s, &mut p); (s, p, f)
}
fn eng<'a>(m: &'a Model, h: &'a H) -> Engine<'a> { Engine { model: m, host: h, pid: 1, initiator: "ana".into(), started: Default::default(), name: String::new() } }

#[test] fn xor_takes_one_path_and_scripts_save() {
    let mut x = n(1, "core.4", &[2, 3]); x.rules = vec![Rule { expr: "=pv!amount>100".into(), to: 2 }]; x.default_to = Some(3);
    let mut a = n(2, "internal.16", &[4]); a.outputs = vec![out("level", "\"high\"")];
    let mut b = n(3, "internal.16", &[4]); b.outputs = vec![out("level", "\"low\"")];
    let m = Model { pvs: vec![pv("amount", "Integer"), pv("level", "Text")], nodes: vec![n(0, "core.0", &[1]), x, a, b, n(4, "core.1", &[])], ..Default::default() };
    for (v, want) in [(500, "high"), (5, "low")] { let (_, p, f) = go(&m, &H::default(), &[("amount", Value::Int(v))]); assert_eq!((p["level"].to_text().as_str(), f), (want, Flow::Completed)); }
}
#[test] fn unset_xor_branch_can_only_end() {
    let mut x = n(1, "core.4", &[2,3]);
    x.rules = vec![Rule { expr: "pv!stop".into(), to: -1 }];
    x.default_to = Some(2);
    let mut m = Model { pvs: vec![pv("stop","Boolean")], nodes: vec![n(0,"core.0",&[1]), x,
        n(2,"internal.16",&[3]), n(3,"core.1",&[])], ..Default::default() };
    for stop in [true,false] {
        let (s,_,flow) = go(&m, &H::default(), &[("stop",Value::Bool(stop))]);
        assert_eq!(flow, Flow::Completed);
        assert_eq!(s.done.contains_key(&2), !stop);
    }
    m.nodes[3] = n(3,"internal.16",&[]);
    assert_eq!(go(&m, &H::default(), &[("stop",Value::Bool(true))]).2, Flow::Failed);
}
#[test] fn complex_gateway_keeps_join_arrivals_for_retry() {
    let mut x = n(3, "core.5", &[4]); x.rules = vec![Rule { expr: "=pv!ok".into(), to: 4 }];
    let m = Model { pvs: vec![pv("ok", "Boolean")], nodes: vec![n(0, "core.0", &[1, 2]), n(1, "internal.16", &[3]), n(2, "internal.16", &[3]), x, n(4, "core.1", &[])], ..Default::default() };
    let h = H::default(); let (mut s, mut p, f) = go(&m, &h, &[("ok", Value::Bool(false))]);
    assert_eq!(f, Flow::Failed);
    let e = eng(&m, &h); e.retry(&mut s); p.insert("ok".into(), Value::Bool(true));
    assert_eq!(e.run(&mut s, &mut p), Flow::Completed);
    assert_eq!(s.done.get(&4), Some(&1)); assert!(s.arrived[&3].is_empty());
}
#[test]
fn stuck_join_requires_an_unreachable_input() {
    let mut m = Model { nodes:vec![n(0,"core.0",&[3]),n(1,"internal.17",&[2]),n(2,"internal.16",&[3]),
        n(3,"core.2",&[4]),n(4,"core.1",&[]),n(5,"internal.17",&[4])], ..Default::default() };
    let (s,_,f) = go(&m,&H::default(),&[]);
    assert_eq!(f,Flow::Active);
    assert_eq!(m.stuck_join(&s.arrived,&[1]),None);
    let msg = m.stuck_join(&s.arrived,&[]).unwrap();
    assert!(msg.contains("n3 is waiting for n2"));
    assert_eq!(m.stuck_join(&s.arrived,&[5]),Some(msg.clone()));
    m.nodes[5].exceptions.push(Timer {to:Some(1),..Default::default()});
    assert_eq!(m.stuck_join(&s.arrived,&[5]),None);
    m.nodes[3].kind = "internal.16".into();
    m.nodes[3].join = Join::All;
    assert_eq!(m.stuck_join(&s.arrived,&[]),Some(msg));
    m.nodes[3].join = Join::First;
    assert_eq!(m.stuck_join(&s.arrived,&[]),None);
}

#[test]
fn waiting_joins_cannot_supply_each_other() {
    let m = Model { nodes: vec![n(0,"core.0",&[1,2]),n(1,"core.2",&[2]),n(2,"core.5",&[1])], ..Default::default() };
    let (s,_,_) = go(&m,&H::default(),&[]);
    assert!(m.stuck_join(&s.arrived,&[]).unwrap().contains("n1 is waiting for n2"));
}

#[test] fn and_waits_for_both() {
    let mut t = n(2, "internal.17", &[4]); t.assignees = vec![Assignee { kind: "expression".into(), value: "pp!initiator".into() }]; t.params = vec![Param { name: "ok".into(), ty: "Boolean".into(), save_to: "ok".into(), custom: true, ..Default::default() }];
    let m = Model { pvs: vec![pv("ok", "Boolean")], nodes: vec![n(0, "core.0", &[1]), n(1, "core.2", &[2, 3]), t, n(3, "internal.16", &[4]), n(4, "core.2", &[5]), n(5, "core.1", &[])], ..Default::default() };
    let h = H::default(); let (mut s, mut p, f) = go(&m, &h, &[]);
    assert_eq!(f, Flow::Active); assert_eq!(h.tasks.borrow()[0].2, "ana");
    let e = eng(&m, &h);
    // Simulate a saved task and a parallel join waiting five seconds, then a node restart.
    let tk = s.tokens.iter_mut().find(|t| t.state == "task").unwrap();
    tk.entered = tk.entered.map(|t| t-5000);
    tk.waiting = tk.waiting.map(|t| t-5000);
    s.join_times.get_mut(&4).unwrap()[0] -= 5000;
    let mut s: State = serde_json::from_value(serde_json::to_value(&s).unwrap()).unwrap();
    let tk = s.tokens.iter().find(|t| t.state == "task").unwrap().clone();
    e.finish(&mut s, &mut p, &tk, [("ok".to_string(), Value::Bool(true))].into_iter().collect()).unwrap();
    assert_eq!(e.run(&mut s, &mut p), Flow::Completed); assert!(p["ok"].truthy());
    for node in [2,4] {
        let (_,elapsed,wait) = s.visits.iter().find(|v| v.0==node).unwrap();
        assert!(elapsed>=wait && *wait>=5000);
    }
    assert_eq!(s.paths[&1].len(),2);
    assert_eq!(s.paths[&4][&5],1);
}
#[test] fn repeated_step_count_is_not_truncated() {
    for count in [1000, 1001] {
        let mut x = n(1, "service", &[2]); x.multi = Some(Multi { kind: 4, expr: format!("={count}"), ..Default::default() });
        let m = Model { nodes: vec![n(0, "core.0", &[1]), x, n(2, "core.1", &[])], ..Default::default() };
        let h = H::default(); let (s, _, f) = go(&m, &h, &[]);
        if count == 1000 { assert_eq!(f, Flow::Completed); assert_eq!(h.services.borrow().len(), 1000); }
        else {
            assert_eq!(f, Flow::Failed); assert!(h.services.borrow().is_empty());
            assert_eq!(s.tokens[0].message, "A step can run at most 1,000 times at once");
        }
    }
}
#[test] fn subprocess_per_item_with_outputs() {
    let mut x = n(1, "internal.38", &[2]); x.multi = Some(Multi { kind: 2, expr: "=items".into(), ..Default::default() }); x.sub = Some(Sub { model: "child".into(), inputs: vec![out("one", "=pv!items")], outputs: vec![out("answers", "answer")], ..Default::default() });
    let m = Model { pvs: vec![pv("items", "Text?list"), pv("answers", "Integer?list")], nodes: vec![n(0, "core.0", &[1]), x, n(2, "core.1", &[])], ..Default::default() };
    let h = H::default(); let (_, p, f) = go(&m, &h, &[("items", Value::list(vec![Value::text("a"), Value::text("b")]))]);
    assert_eq!(f, Flow::Completed); assert_eq!(h.subs.borrow().iter().map(|s| s.1["one"].to_text()).collect::<Vec<_>>(), ["a", "b"]); assert_eq!(p["answers"].to_text(), "42; 42");
}
#[test] fn removed_child_output_warns_and_clears_previous_value() {
    let mut x = n(1, "internal.38", &[2]);
    x.sub = Some(Sub { model: "child".into(), outputs: vec![out("result", "pv!gone"), out("other", "PV!ANSWER")], ..Default::default() });
    let m = Model { pvs: vec![pv("result", "Integer"), pv("other", "Integer")], nodes: vec![n(0, "core.0", &[1]), x, n(2, "core.1", &[])], ..Default::default() };
    let (s, p, f) = go(&m, &H::default(), &[("result", Value::Int(8))]);
    assert_eq!(f, Flow::Completed);
    assert!(p["result"].is_null());
    assert_eq!(p["other"].int(), Some(42));
    assert!(s.log.iter().any(|(_, kind, msg)| kind == "warning" && msg.contains("gone")));
}
#[test] fn timers_pause_then_continue() {
    let mut t = n(1, "core.7", &[2]); t.timers = vec![Timer { amounts: vec![("minutes".into(), "=5".into())], ..Default::default() }];
    let m = Model { nodes: vec![n(0, "core.0", &[1]), t, n(2, "core.1", &[])], ..Default::default() };
    let h = H::default(); let (mut s, mut p, f) = go(&m, &h, &[]); assert_eq!(f, Flow::Active);
    let e = eng(&m, &h); let tk = h.timers.borrow()[0]; assert!(e.timer(&mut s, &mut p, tk).unwrap()); assert!(!e.timer(&mut s, &mut p, tk).unwrap()); assert_eq!(e.run(&mut s, &mut p), Flow::Completed);
}
#[test] fn bad_output_leaves_previous_variables_intact() {
    let mut x = n(1, "internal.16", &[2]); x.outputs = vec![out("amount", "10"), out("missing", "20")];
    let m = Model { pvs: vec![pv("amount", "Integer")], nodes: vec![n(0, "core.0", &[1]), x, n(2, "core.1", &[])], ..Default::default() };
    let (_, p, f) = go(&m, &H::default(), &[("amount", Value::Int(5))]);
    assert_eq!(f, Flow::Failed); assert_eq!(p["amount"].int(), Some(5));
}
#[test] fn failures_stop_then_retry() {
    let m = Model { nodes: vec![n(0, "core.0", &[1]), n(1, "internal.sendemail2", &[2]), n(2, "core.1", &[])], ..Default::default() };
    let h = H::default(); *h.fail.borrow_mut() = true; let (mut s, mut p, f) = go(&m, &h, &[]); assert_eq!(f, Flow::Failed); assert_eq!(s.tokens[0].message, "offline");
    *h.fail.borrow_mut() = false; let e = eng(&m, &h); e.retry(&mut s); assert_eq!(e.run(&mut s, &mut p), Flow::Completed); assert_eq!(h.services.borrow().len(), 1);
}
// Start + 4,999 script/gateway pairs put the final node at step 10,000.
fn at_step_limit(last: Node) -> Flow {
    let mut inc = n(1, "internal.16", &[2]); inc.outputs = vec![out("count", "=pv!count+1")];
    let mut route = n(2, "core.4", &[1, 3]); route.rules = vec![Rule { expr: "=pv!count<4999".into(), to: 1 }]; route.default_to = Some(3);
    let m = Model { pvs: vec![pv("count", "Integer")], nodes: vec![n(0, "core.0", &[1]), inc, route, last], ..Default::default() };
    go(&m, &H::default(), &[("count", Value::Int(0))]).2
}
#[test] fn step_limit_allows_completion() { assert_eq!(at_step_limit(n(3, "core.1", &[])), Flow::Completed); }
#[test] fn step_limit_allows_waiting() {
    let mut t = n(3, "core.7", &[]); t.timers = vec![Timer { amounts: vec![("minutes".into(), "=5".into())], ..Default::default() }];
    assert_eq!(at_step_limit(t), Flow::Active);
}
#[test] fn endless_loops_are_stopped() { let m = Model { nodes: vec![n(0, "core.0", &[1]), n(1, "internal.16", &[1])], ..Default::default() }; let (s,_,flow) = go(&m, &H::default(), &[]);
    assert_eq!(flow, Flow::Failed);
    assert_eq!(s.visits.len(),500);
    assert_eq!(s.done[&1],9999);
    assert_eq!(s.events[9999].round,9999);
    assert_eq!(s.events[10000].result,"error");
    assert_eq!(s.log.len(),500);
    assert!(serde_json::to_vec(&s).unwrap().len() < 50000);
}
#[test] fn terminate_ends_other_branches() {
    let mut e = n(2, "core.1", &[]); e.terminate = true; let mut t = n(1, "internal.17", &[2]); t.assignees = vec![Assignee { kind: "user".into(), value: "b".into() }];
    let m = Model { nodes: vec![n(0, "core.0", &[1, 2]), t, e], ..Default::default() }; let (s, _, f) = go(&m, &H::default(), &[]); assert_eq!(f, Flow::Completed); assert!(s.tokens.is_empty());
    assert!(s.events.iter().any(|x| x.node == 1 && x.result == "cancelled"));
}

/// Everything the modeler can set must survive being written and read again.
#[test] fn models_round_trip_through_xml() {
    let (_, x) = blank("Order & ship", "d", "f");
    let mut m = parse(&x).unwrap(); assert_eq!((m.name.as_str(), m.nodes.len()), ("Order & ship", 2)); assert_eq!(write(&x, &m).unwrap(), x);
    let mut g = n(2, "core.4", &[3, 4]); g.rules = vec![Rule { expr: "=pv!n<3".into(), to: 3 }]; g.default_to = Some(4);
    let mut u = n(3, "internal.17", &[1]); u.assignees = vec![Assignee { kind: "expression".into(), value: "=pp!initiator".into() }, Assignee { kind: "group".into(), value: "g1".into() }]; u.form = Some(Form { expression: "rule!F(a: ac!a)".into(), interface: Some("i1".into()), inputs: vec![("a".into(), "ac!a".into())] }); u.params = vec![Param { name: "a".into(), ty: "{http://www.w3.org/2001/XMLSchema}string".into(), expr: "=pv!n & \"<b>\"".into(), save_to: "t".into(), custom: true, ..Default::default() }];
    let mut sp = n(4, "internal.38", &[5]); sp.sub = Some(Sub { model: "m2".into(), asynchronous: true, inputs: vec![out("x", "=pv!n")], outputs: vec![out("n", "total")] }); sp.multi = Some(Multi { sequential: true, kind: 2, expr: "=pv!l".into(), ..Default::default() });
    let mut tm = n(5, "core.7", &[1]); tm.timers = vec![Timer { amounts: vec![("hours".into(), "2".into())], ..Default::default() }];
    m.nodes.extend([g, u, sp, tm]); m.nodes[0].to[0].to = 2; m.nodes[0].x = 5; m.pvs = vec![Pv { name: "n".into(), ty: "{http://www.w3.org/2001/XMLSchema}int".into(), parameter: true, value: serde_json::json!(7), ..Default::default() }, Pv { name: "c".into(), ty: "{urn:x}Thing?list".into(), ..Default::default() }];
    let y = write(&x, &m).unwrap(); let r = parse(&y).unwrap();
    for (a, b) in m.nodes.iter().zip(&r.nodes) { let mut b = b.clone(); if a.uuid.is_empty() { b.uuid.clear() } let (mut a, mut b) = (serde_json::to_value(a).unwrap(), serde_json::to_value(b).unwrap()); if a["params"].as_array().unwrap().is_empty() { a["params"] = serde_json::Value::Null; b["params"] = serde_json::Value::Null } assert_eq!(a, b) }
    assert_eq!(r.pvs[0].value, 7); assert_eq!(r.pvs[1].ty, "{urn:x}Thing?list"); assert_eq!(write(&y, &r).unwrap(), y);
    let mut d = r.clone(); d.nodes.retain(|n| n.id != 5); assert_eq!(parse(&write(&y, &d).unwrap()).unwrap().nodes.len(), 5);
}
#[test] fn real_models_parse_and_stay_identical() {
    let Ok(dir) = std::env::var("PAPILLON_CORPUS") else { return };
    fn walk(p: std::path::PathBuf, v: &mut Vec<std::path::PathBuf>) { for e in std::fs::read_dir(p).into_iter().flatten().flatten() { let p = e.path(); if p.is_dir() && !p.is_symlink() { walk(p, v) } else if p.to_string_lossy().contains("processModel/") && p.extension().is_some_and(|x| x == "xml") { v.push(p) } } }
    let mut v = vec![]; walk(dir.into(), &mut v); let (mut k, mut bad, mut ex) = (0, vec![], 0);
    for f in v { let s = std::fs::read_to_string(&f).unwrap(); let Ok(m) = parse(&s) else { continue }; if m.nodes.iter().any(|n| n.kind.is_empty()) { continue } k += 1; assert_eq!(write(&s, &m).unwrap(), s, "{f:?}");
        // Moving a step must change nothing but its position
        let mut mv = m.clone(); mv.nodes[0].x += 10; mv.nodes[0].name += "!"; let w = parse(&write(&s, &mv).unwrap()).unwrap(); assert_eq!(serde_json::to_value(&w).unwrap(), serde_json::to_value(&mv).unwrap(), "{f:?}");
        for n in &m.nodes { for e in n.params.iter().map(|p| &p.expr).chain(n.outputs.iter().map(|o| &o.expr)).chain(n.rules.iter().map(|r| &r.expr)).chain(n.form.iter().map(|f| &f.expression)) { if e.trim().is_empty() { continue } ex += 1; if let Err(x) = papillon_expr::parse(e) { bad.push(format!("{} / {}: {x}: {}", m.name, n.name, e.chars().take(120).collect::<String>())) } } } }
    println!("{k} models, {ex} expressions, {} unparsed", bad.len()); bad.iter().take(15).for_each(|b| println!("  {b}")); assert!(bad.len() * 100 <= ex);
}

#[test]
fn time_limits_survive_editing_a_saved_task() {
    use papillon_process::model::{blank, parse, write, Assignee, Deadline, Escalation, Timer};
    let (_, x) = blank("Limits", "", "");
    let mut m = parse(&x).unwrap();
    m.nodes.push(Node { id: 2, kind: "internal.17".into(), name: "Approve".into(), assignees: vec![Assignee { kind: "user".into(), value: "ben".into() }], ..Default::default() });
    let x = write(&x, &m).unwrap();
    // Now change the saved task: every limit is written into its existing elements
    let mut m = parse(&x).unwrap();
    let t = m.nodes.iter_mut().find(|n| n.id == 2).unwrap();
    t.notify = true;
    t.deadline = Some(Deadline { amount: "3".into(), unit: "hours".into(), absolute: String::new() });
    t.escalations = vec![Escalation { amounts: vec![("days".into(), "pv!wait".into())], reassign: vec![Assignee { kind: "group".into(), value: "g-1".into() }], email: vec![], message: "Late & lost".into(), ..Default::default() }];
    t.exceptions = vec![Timer { amounts: vec![("days".into(), "7".into())], to: Some(1), absolute: String::new() }];
    let y = parse(&write(&x, &m).unwrap()).unwrap();
    let t = y.nodes.iter().find(|n| n.id == 2).unwrap();
    assert!(t.notify);
    assert_eq!(t.deadline, Some(Deadline { amount: "3".into(), unit: "hours".into(), absolute: String::new() }));
    assert_eq!((t.escalations[0].amounts.clone(), t.escalations[0].reassign[0].value.as_str(), t.escalations[0].message.as_str()), (vec![("days".into(), "pv!wait".into())], "g-1", "Late & lost"));
    assert_eq!((t.exceptions[0].to, t.exceptions[0].amounts.clone()), (Some(1), vec![("days".into(), "7".into())]));
}

#[test]
fn a_lane_gives_its_tasks_to_its_people() {
    use papillon_process::model::{blank, parse, write, Assignee, Lane};
    let who = |v: &str| Assignee { kind: "user".into(), value: v.into() };
    let lane = Lane { label: "Managers".into(), size: 200, color: "#3B82F6".into(), assign: true, assignees: vec![who("mia")] };
    let mut task = n(1, "internal.17", &[2]);
    task.lane = Some(0);
    let mut own = n(2, "internal.17", &[3]);
    own.lane = Some(0); own.assignees = vec![who("ola")]; own.own_assignees = true;
    let m = Model { nodes: vec![n(0, "core.0", &[1]), task, own, n(3, "core.1", &[])], lanes: vec![lane.clone()], ..Default::default() };
    let h = H::default();
    let (mut s, mut pvs, _) = go(&m, &h, &[]);
    assert_eq!(h.tasks.borrow()[0].2, "mia", "a task with no assignees of its own goes to its lane's people");
    let t = s.tokens[0].clone();
    eng(&m, &h).finish(&mut s, &mut pvs, &t, Default::default()).unwrap();
    eng(&m, &h).run(&mut s, &mut pvs);
    assert_eq!(h.tasks.borrow()[1].2, "ola", "a task that keeps its own assignees ignores the lane");
    // Lanes survive saving
    let (_, x) = blank("Lanes", "", "");
    let mut b = parse(&x).unwrap();
    b.lanes = vec![lane.clone(), Lane { label: "Staff".into(), size: 160, ..Default::default() }];
    b.nodes[1].lane = Some(1);
    let y = parse(&write(&x, &b).unwrap()).unwrap();
    assert_eq!((y.lanes[0].clone(), y.lanes[1].label.as_str(), y.lanes[1].size, y.nodes[1].lane), (lane, "Staff", 160, Some(1)));
}

#[test]
fn joins_on_services_and_or_gateways_survive_a_delayed_path() {
    for kind in ["core.3", "service"] {
        for join in [Join::Each, Join::First, Join::All] {
            let mut gate = n(3, kind, &[4]);
            gate.join = join;
            gate.default_to = Some(4);
            let mut late = n(2, "core.7", &[3]);
            late.timers.push(Timer { amounts: vec![("minutes".into(), "1".into())], ..Default::default() });
            let m = Model { nodes: vec![n(0,"core.0",&[1,2]), n(1,"internal.16",&[3]), late, gate, n(4,"core.1",&[])], ..Default::default() };
            let h = H::default();
            let (s, mut p, f) = go(&m, &h, &[]);
            assert_eq!(f, Flow::Active);
            assert_eq!(s.done.contains_key(&4), join != Join::All);
            let mut s: State = serde_json::from_value(serde_json::to_value(s).unwrap()).unwrap();
            let e = eng(&m,&h);
            e.timer(&mut s,&mut p,h.timers.borrow()[0]).unwrap();
            assert_eq!(e.run(&mut s,&mut p),Flow::Completed);
            assert_eq!(s.done[&4], if join == Join::Each { 2 } else { 1 });
        }
    }
}

#[test]
fn join_waits_even_if_no_other_tokens_remain_and_retries_once() {
    let mut service = n(3,"service",&[4]);
    service.join = Join::All;
    let mut m = Model { nodes: vec![n(0,"core.0",&[1]), n(1,"internal.16",&[3]), n(2,"internal.16",&[3]), service, n(4,"core.1",&[])], ..Default::default() };
    let h = H::default();
    assert_eq!(go(&m,&h,&[]).2,Flow::Active);
    m.nodes[0] = n(0,"core.0",&[1,2]);
    h.fail.replace(true);
    let (mut s,mut p,f) = go(&m,&h,&[]);
    assert_eq!(f, Flow::Failed);
    h.fail.replace(false);
    let e = eng(&m,&h);
    e.retry(&mut s);
    assert_eq!(e.run(&mut s,&mut p), Flow::Completed);
    assert_eq!(h.services.borrow().len(),1);
}

#[test]
fn designer_is_explicit_and_survives_model_edits() {
    let (_, mut xml) = blank("Actors", "", "");
    let mut m = parse(&xml).unwrap();
    assert!(!m.nodes[0].run_as_designer);
    m.nodes.push(n(2, "internal.16", &[1]));
    for designer in [true, false, true] {
        m.nodes[2].run_as_designer = designer;
        xml = write(&xml, &m).unwrap();
        m = parse(&xml).unwrap();
        assert_eq!(m.nodes[2].run_as_designer, designer);
    }
    m.nodes[0].run_as_designer = true;
    assert_eq!(go(&m, &H::default(), &[]).2, Flow::Failed);
}

#[test]
fn who_can_get_a_task_survives_model_edits() {
    let (_, mut xml) = blank("Handoff", "", "");
    let mut m = parse(&xml).unwrap();
    m.nodes.push(n(2, "internal.17", &[1]));
    for (disabled, handoff) in [(true, "pool"), (true, ""), (true, "none"), (false, ""), (true, "pool"), (false, "")] {
        (m.nodes[2].disable_reassignment, m.nodes[2].handoff) = (disabled, handoff.into());
        xml = write(&xml, &m).unwrap();
        m = parse(&xml).unwrap();
        assert_eq!((m.nodes[2].disable_reassignment, m.nodes[2].handoff.as_str()), (disabled, handoff));
    }
}

#[test]
fn join_on_new_and_saved_nodes_round_trips() {
    let (_,mut xml) = blank("Join","","");
    let mut m = parse(&xml).unwrap();
    m.nodes.push(n(2, "core.3", &[1]));
    for join in [Join::All,Join::First,Join::Each] {
        m.nodes[2].join = join;
        xml = write(&xml,&m).unwrap();
        m = parse(&xml).unwrap();
        assert_eq!(m.nodes[2].join,join);
    }
}

#[test]
fn a_subprocess_never_runs_as_the_designer() {
    // The test host has no designer: a node that ran as one would fail
    let mut sp = n(1, "internal.38", &[2]);
    sp.sub = Some(Sub { model: "child".into(), asynchronous: true, ..Default::default() });
    sp.run_as_designer = true;
    let m = Model { nodes: vec![n(0, "core.0", &[1]), sp, n(2, "core.1", &[])], ..Default::default() };
    let h = H::default();
    assert_eq!(go(&m, &h, &[]).2, Flow::Completed);
    assert_eq!(h.subs.borrow().len(), 1);
}

#[test]
fn sequential_tasks_keep_the_snapshot_across_waits() {
    let mut task = n(1, "internal.17", &[2]);
    task.multi = Some(Multi { sequential: true, kind: 2, expr: r#"={"ana","ben"}"#.into(), ..Default::default() });
    task.assignees.push(Assignee { kind: "expression".into(), value: "=tp!instanceItem".into() });
    task.outputs.push(out("owners", "tp!instanceItem"));
    let m = Model { pvs: vec![pv("owners", "Text?list")], nodes: vec![n(0,"core.0",&[1]),task,n(2,"core.1",&[])], ..Default::default() };
    let h = H::default();
    let (mut s, mut p, f) = go(&m, &h, &[]);
    assert_eq!(f, Flow::Active);
    let e = eng(&m, &h);
    for (i, name) in ["ana", "ben"].iter().enumerate() {
        assert_eq!(h.tasks.borrow().len(), i+1);
        assert_eq!(h.tasks.borrow()[i].2, *name);
        s = serde_json::from_value(serde_json::to_value(&s).unwrap()).unwrap();
        let task = s.tokens.iter().find(|t| t.state == "task").unwrap().clone();
        e.finish(&mut s, &mut p, &task, Fields::new()).unwrap();
        assert_eq!(e.run(&mut s,&mut p), if i == 0 { Flow::Active } else { Flow::Completed });
    }
    assert_eq!(p["owners"].to_text(),"ana; ben");
    assert_eq!(s.done[&2],1);
}

#[test]
fn earliest_exception_interrupts_one_activity_and_stale_timers_do_nothing() {
    let limit = |seconds: i64, to| Timer { amounts: vec![("seconds".into(),seconds.to_string())], to, ..Default::default() };
    for kind in ["internal.17", "core.7"] {
        let mut x = n(1,kind,&[2]);
        x.assignees.push(Assignee { kind:"user".into(),value:"ana".into() });
        if kind == "internal.17" { x.multi = Some(Multi { kind:4,expr:"3".into(), ..Default::default() }); }
        else { x.timers.push(limit(90,None)); }
        x.exceptions = vec![limit(60,Some(3)),limit(30,Some(4))];
        let m = Model { nodes: vec![n(0,"core.0",&[1]),x,n(2,"core.1",&[]),n(3,"core.1",&[]),n(4,"core.1",&[])], ..Default::default() };
        let h = H::default();
        let (mut s,mut p,f) = go(&m,&h,&[]);
        assert_eq!(f,Flow::Active);
        let e = eng(&m,&h);
        let timers = h.timers.borrow().clone();
        assert_eq!(timers.len(),if kind == "internal.17" { 3 } else { 1 });
        assert!(e.timer(&mut s,&mut p,timers[0]).unwrap());
        for token in timers { assert!(!e.timer(&mut s,&mut p,token).unwrap()) }
        assert_eq!(e.run(&mut s,&mut p), Flow::Completed);
        assert_eq!(s.done.get(&4),Some(&1));
        assert!(!s.done.contains_key(&2) && !s.done.contains_key(&3));
    }
}

#[test]
fn chain_uses_only_the_selected_gateway_edges() {
    for kind in ["core.3","core.4"] {
        let mut m = Model { nodes: vec![n(0,"core.0",&[1]),n(1,kind,&[2,3]),n(2,"internal.16",&[4]),
            n(3,"internal.16",&[4]),n(4,"internal.17",&[])], ..Default::default() };
        m.nodes[4].assignees.push(Assignee { kind:"user".into(), value:"ana".into() });
        for node in &mut m.nodes { for c in &mut node.to { c.chained = true; } }
        m.nodes[1].rules = vec![Rule { expr:"false".into(), to:2 }];
        m.nodes[1].default_to = Some(3);
        m.nodes[1].to[1].chained = false;
        assert_eq!(go(&m,&H::default(),&[]).0.tokens[0].chain,None);
        m.nodes[1].rules[0].expr = "true".into();
        assert_eq!(go(&m,&H::default(),&[]).0.tokens[0].chain,Some((0,3)));
        m.nodes[1].rules.push(Rule {expr:"true".into(),to:3});
        let s = go(&m,&H::default(),&[]).0;
        assert_eq!(s.tokens[0].chain.is_some(),kind=="core.4");
    }
}

#[test]
fn runtime_chain_limit_counts_gateways_and_scripts() {
    for last in [50,51] {
        let mut m = Model::default();
        for id in 0..last {
            let kind = match id { 0 => "core.0", 1 => "core.4", _ => "internal.16" };
            let mut x = n(id,kind,&[id+1]);
            x.to[0].chained = true;
            m.nodes.push(x);
        }
        let mut task = n(last,"internal.17",&[]);
        task.assignees.push(Assignee {kind:"user".into(),value:"ana".into()});
        m.nodes.push(task);
        let (s,_,f) = go(&m,&H::default(),&[]);
        assert_eq!(f,Flow::Active);
        assert_eq!(s.tokens[0].chain,(last == 50).then_some((0,50)));
    }
}

#[test]
fn chaining_stops_at_the_limit_and_follows_every_branch() {
    let mut m = Model::default();
    for id in 0..=51 {
        let mut x = n(id, if id == 0 || id == 51 { "internal.17" } else { "internal.16" }, &[id+1]);
        x.to[0].chained = true;
        m.nodes.push(x);
    }
    assert_eq!(m.chained_tasks(0),Vec::<i64>::new());
    m.nodes[50].kind = "internal.17".into();
    assert_eq!(m.chained_tasks(0),vec![50]);
    m.nodes[2].to[0].chained = false;
    assert_eq!(m.chained_tasks(0),Vec::<i64>::new());
    m.nodes[2].to[0].chained = true;
    m.nodes[2].to.push(Conn { to:51, chained:true, ..Default::default() });
    assert_eq!(m.chained_tasks(0),vec![51,50]);
}

#[test]
fn scheduled_model_and_recipients_round_trip() {
    let (_, xml) = blank("Nightly", "", "");
    let mut m = parse(&xml).unwrap();
    m.nodes[0].schedule = Some(schedule::Schedule { at:"2027-01-01T10:15".into(), zone:"Europe/Paris".into(), repeat:"weekly".into(), days:vec![1,4], calendar:"Sales & support".into(), ..Default::default() });
    m.alerts = vec![Assignee { kind:"expression".into(), value:"pp!initiator".into() }, Assignee { kind:"group".into(), value:"staff".into() }];
    let saved = write(&xml,&m).unwrap();
    let mut read = parse(&saved).unwrap();
    assert_eq!(read.nodes[0].schedule,m.nodes[0].schedule);
    assert_eq!(read.alerts,m.alerts);
    assert!(eng(&read,&H::default()).start().tokens.is_empty());
    read.nodes[0].schedule = None;
    read.alerts.clear();
    let cleared = parse(&write(&saved,&read).unwrap()).unwrap();
    assert!(cleared.alerts.is_empty());
    assert_eq!(eng(&cleared,&H::default()).start().tokens.len(),1);
}

#[test]
fn restart_and_skip_are_scoped_to_one_wait() {
    let mut wait = n(1,"core.7",&[2]);
    wait.timers = vec![Timer { amounts:vec![("minutes".into(),"5".into())], ..Default::default() }];
    wait.outputs = vec![out("x","999")];
    let m=Model { pvs:vec![pv("x","Integer")],nodes:vec![n(0,"core.0",&[1,1]),wait,n(2,"core.1",&[])], ..Default::default() };
    let h=H::default();
    let (mut s,mut p,_)=go(&m,&h,&[("x",Value::Int(3))]);
    let e=eng(&m,&h);
    let first=s.tokens[0].id;
    let other=s.tokens[1].clone();
    e.repair(&mut s,first,"restart",None).unwrap();
    assert_eq!(e.run(&mut s,&mut p),Flow::Active);
    assert!(!e.timer(&mut s,&mut p,first).unwrap());
    let new=s.tokens[0].id;
    e.repair(&mut s,new,"skip",None).unwrap();
    assert_eq!(e.run(&mut s,&mut p),Flow::Active);
    assert_eq!(p["x"],Value::Int(3));
    assert_eq!(s.tokens,vec![other]);
}

#[test]
fn release_one_incomplete_join() {
    for kind in ["core.2","service"] {
        for action in ["restart","skip"] {
            let mut join = n(3,kind,&[4]);
            if kind=="service" { join.join = Join::All; }
            let m = Model { nodes:vec![n(0,"core.0",&[1]),n(1,"internal.16",&[3]),n(2,"internal.16",&[3]),join,n(4,"core.1",&[])], ..Default::default() };
            let h=H::default();
            let (mut s,mut p,f)=go(&m,&h,&[]);
            assert_eq!(f,Flow::Active);
            let e=eng(&m,&h);
            e.repair_join(&mut s,3,action,None).unwrap();
            assert_eq!(e.run(&mut s,&mut p),Flow::Completed);
            assert_eq!(h.services.borrow().len(),usize::from(action=="restart" && kind=="service"));
            assert!(e.repair_join(&mut s,3,action,None).is_err());
        }
    }
}

#[test]
fn integration_failure_carries_on_and_is_logged() {
    let mut m = Model { pvs: vec![pv("ok", "Boolean")], nodes: vec![
        n(0, "core.0", &[1]), n(1, "internal3.integration", &[2]), n(2, "core.1", &[])
    ], ..Default::default() };
    let host = H::default();
    *host.fail.borrow_mut() = true;
    m.nodes[1].outputs.push(out("ok", "=AC!Success"));
    let (state, vars, flow) = go(&m, &host, &[]);
    assert_eq!(flow, Flow::Completed);
    assert_eq!(vars["ok"], Value::Bool(false));
    assert!(state.log.iter().any(|(_, kind, msg)| kind == "warning" && msg.contains("503")));
}

#[test]
fn editing_a_gateway_preserves_edge_and_rule_metadata() {
    let (_, xml) = blank("Sort", "", "");
    let mut m = parse(&xml).unwrap();
    m.nodes.push(Node { id: 2, kind: "core.4".into(), rules: vec![Rule { expr: "=true()".into(), to: 1 }], ..Default::default() });
    let xml = write(&xml, &m).unwrap().replace("<fromAnchor/>", "<fromAnchor>west</fromAnchor>")
        .replace("name=\"label\"", "name=\"label\" note=\"keep\"");
    let mut model = parse(&xml).unwrap();
    model.nodes[0].to[0].to = 2;
    model.nodes[2].rules[0].expr = "=false()".into();
    assert_eq!(write(&xml, &model).unwrap(), xml.replace("<to>1</to>", "<to>2</to>").replace("=true()", "=false()"));
}

#[test]
fn gateway_rule_lists_survive_structural_edits_and_export() {
    let (uuid, xml) = blank("Route", "", "");
    let mut m = parse(&xml).unwrap();
    let rule = |expr: &str, to| Rule { expr: expr.into(), to };
    m.nodes.push(Node { id: 2, kind: "core.3".into(), rules: vec![rule("=1", 1), rule("=2", 0)], ..Default::default() });
    let xml = write(&xml, &m).unwrap()
        .replace("<acp name=\"rules\">", "<acp name=\"rules\" keep=\"outer\"><note/>")
        .replacen("<acp name=\"rule\">", "<acp name=\"rule\" remove=\"first\">", 1)
        .replace("<acp name=\"rule\">", "<!--boundary--><setting/><acp name=\"rule\" keep=\"second\">")
        .replace("<acp name=\"label\">", "<acp name=\"label\" keep=\"label\"><extra/>");
    let mut m = parse(&xml).unwrap();
    let rules = &mut m.nodes[2].rules;
    rules.remove(0);
    rules[0].expr = "=4 < 8".into();
    let shrunk = write(&xml, &m).unwrap();
    assert!(shrunk.contains("keep=\"second\"") && !shrunk.contains("remove=\"first\""));
    let mut m = parse(&shrunk).unwrap();
    m.nodes[2].rules.insert(0, rule("=3", 1));
    let grown = write(&shrunk, &m).unwrap();
    let zip = papillon_package::write(&[(format!("processModel/{uuid}.xml"), grown.clone())], &Default::default()).unwrap();
    let saved = papillon_package::read(&zip).unwrap().objects.remove(0);
    assert_eq!(saved.xml, grown);
    for marker in ["keep=\"outer\"><note/>", "<!--boundary--><setting/>", "keep=\"label\"><extra/>", "keep=\"second\""] {
        assert_eq!(saved.xml.matches(marker).count(), 1, "{marker}");
    }
    assert!(grown.find("=3").unwrap() < grown.find("keep=\"second\"").unwrap());
    let mut m = parse(&grown).unwrap();
    assert_eq!(m.nodes[2].rules[1].expr, "=4 < 8");
    m.nodes[2].rules.clear();
    let empty = write(&grown, &m).unwrap();
    assert!(empty.contains("<setting/>") && !empty.contains("keep=\"second\""));
    assert!(parse(&empty).unwrap().nodes[2].rules.is_empty());
}

#[test]
fn workbench_moves_duplicate_gateway_rules_by_source_and_rejects_reuse() {
    let (_, xml) = blank("Route", "", "");
    let mut m = parse(&xml).unwrap();
    m.nodes.push(Node { id: 2, kind: "core.5".into(), rules: vec![Rule { expr: "=true()".into(), to: 1 }; 2], ..Default::default() });
    let xml = write(&xml, &m).unwrap().replacen("<acp name=\"rule\">", "<acp name=\"rule\" note=\"original\">", 1);
    let mut request = serde_json::to_value(parse(&xml).unwrap()).unwrap();
    let node = &mut request["nodes"][2];
    node["ruleSources"] = serde_json::json!([1, 0]);
    let mut m: Model = serde_json::from_value(request).unwrap();
    let moved = write(&xml, &m).unwrap();
    assert!(moved.find("=true()").unwrap() < moved.find("note=\"original\"").unwrap());
    m.nodes[2].rules[1].to = 0;
    m.nodes[2].rules[1].expr = "=false()".into();
    m.nodes[2].rules.remove(0);
    m.nodes[2].rule_sources = vec![Some(0)];
    let edited = write(&xml, &m).unwrap();
    assert!(edited.contains("note=\"original\"") && edited.contains("=false()"));
    assert_eq!(parse(&edited).unwrap().nodes[2].rules[0].to, 0);
    m.nodes[2].rule_sources = vec![Some(9)];
    assert!(write(&xml, &m).is_err());
    m.nodes[2].rules.push(Rule::default());
    m.nodes[2].rule_sources = vec![Some(0), Some(0)];
    assert!(write(&xml, &m).is_err());
}

#[test]
fn first_gateway_rule_keeps_the_empty_list_settings() {
    let (_, xml) = blank("Route", "", "");
    let mut m = parse(&xml).unwrap();
    m.nodes.push(Node { id: 2, kind: "core.4".into(), ..Default::default() });
    let xml = write(&xml, &m).unwrap().replace("name=\"rules\">", "name=\"rules\"><note/>")
        .replace("xsi:type=\"a:Bean?list\"", "keep=\"list\" xsi:type=\"a:Bean?list\"");
    let mut m = parse(&xml).unwrap();
    m.nodes[2].rules.push(Rule { expr: "=true()".into(), to: 1 });
    let saved = write(&xml, &m).unwrap();
    assert!(saved.contains("<note/>") && saved.contains("keep=\"list\""));
    assert!(!saved.contains("Bean?list\" xsi:nil=\"true\""));
    assert_eq!(parse(&saved).unwrap().nodes[2].rules[0].expr, "=true()");
}

#[test] fn update_rechecks_after_timer_and_retry() {
    let mut timer = n(1, "core.7", &[2]);
    timer.timers.push(Timer { amounts: vec![("minutes".into(), "1".into())], ..Default::default() });
    let m = Model { nodes: vec![n(0,"core.0",&[1]), timer, n(2,"internal3.write_records_to_source",&[3]), n(3,"core.1",&[])], ..Default::default() };
    let h = H::default();
    let e = eng(&m, &h);
    let mut s = e.start();
    s.update = Some(RecordUpdate { record_type: "car".into(), key: 1.into(), original: serde_json::json!({"title":"Before"}) });
    let mut p = Fields::new();
    assert_eq!(e.run(&mut s, &mut p), Flow::Active);
    let mut s: State = serde_json::from_value(serde_json::to_value(s).unwrap()).unwrap();
    e.timer(&mut s, &mut p, h.timers.borrow()[0]).unwrap();
    for _ in 0..2 {
        assert_eq!(e.run(&mut s, &mut p), Flow::Failed);
        assert_eq!(s.tokens[0].message, "changed");
        assert!(h.services.borrow().is_empty());
        e.retry(&mut s);
    }
}

#[test] fn timing_rollover_starts_at_visit_501() {
    let h = H::default();
    let m = Model { nodes: vec![n(0,"core.0",&[1]), n(1,"core.1",&[])], ..Default::default() };
    for (prior, trimmed) in [(498, false), (499, true)] {
        let e = eng(&m, &h);
        let mut s = e.start();
        s.visits.extend((0..prior).map(|i| (2, i, 0)));
        s.done.insert(2, prior);
        assert_eq!(e.run(&mut s, &mut Fields::new()), Flow::Completed);
        let s: State = serde_json::from_value(serde_json::to_value(s).unwrap()).unwrap();
        assert_eq!(s.visits_trimmed, Some(trimmed));
        assert_eq!(s.visits.len(), 500);
        assert_eq!(s.visits[0].1, i64::from(trimmed));
        assert_eq!(s.done.values().sum::<i64>(), prior + 2);
    }
}

#[test] fn a_timer_whose_output_fails_shows_the_error_on_the_step() {
    let mut t = n(1, "core.7", &[2]); t.outputs = vec![out("left", "1/pv!zero"), out("left", "error(\"no\")")];
    t.timers = vec![Timer { amounts: vec![("days".into(), "1".into())], ..Default::default() }];
    let m = Model { pvs: vec![pv("zero", "Integer"), pv("left", "Integer")], nodes: vec![n(0, "core.0", &[1]), t, n(2, "core.1", &[])], ..Default::default() };
    let h = H::default(); let (mut s, mut p, f) = go(&m, &h, &[]);
    assert_eq!((f, s.tokens[0].state.as_str()), (Flow::Active, "timer"));
    let e = eng(&m, &h); let id = s.tokens[0].id;
    assert!(e.timer(&mut s, &mut p, id).unwrap());
    assert_eq!((s.tokens.len(), s.tokens[0].state.as_str()), (1, "error"));
    assert!(s.tokens[0].message.contains("no"), "{}", s.tokens[0].message);
    assert!(p["left"].is_null());
    assert_eq!(e.run(&mut s, &mut p), Flow::Failed);
}
#[test] fn a_failed_output_keeps_the_check_on_the_record() {
    let mut w = n(1, "internal3.write_records_to_source", &[2]); w.outputs = vec![out("left", "error(\"no\")")];
    let m = Model { pvs: vec![pv("left", "Integer")], nodes: vec![n(0, "core.0", &[1]), w, n(2, "core.1", &[])], ..Default::default() };
    let h = H::default(); let e = eng(&m, &h); let mut s = e.start(); let mut p = Fields::new();
    s.update = Some(RecordUpdate { record_type: "car".into(), key: 1.into(), original: serde_json::json!({"title":"Before"}) });
    *h.allow.borrow_mut() = true;
    assert_eq!(e.run(&mut s, &mut p), Flow::Failed);
    // Someone else edits the record before the retry
    *h.allow.borrow_mut() = false; e.retry(&mut s);
    assert_eq!(e.run(&mut s, &mut p), Flow::Failed);
    assert_eq!(s.tokens[0].message, "changed");
}
#[test] fn a_message_whose_output_fails_shows_the_error_on_the_step() {
    let mut t = n(1, "core.7", &[2]); t.outputs = vec![out("left", "ac!Body.total")];
    t.timers = vec![Timer { amounts: vec![("days".into(), "1".into())], ..Default::default() }];
    let m = Model { pvs: vec![pv("left", "Integer")], nodes: vec![n(0, "core.0", &[1]), t, n(2, "core.1", &[])], ..Default::default() };
    let h = H::default(); let (mut s, mut p, _) = go(&m, &h, &[]);
    let (e, t) = (eng(&m, &h), s.tokens[0].clone());
    let body = |k: &str| Fields::from([("Body".into(), Value::map(Fields::from([(k.into(), Value::Int(3))])))]);
    let mut good = (s.clone(), p.clone());
    e.arrive(&mut good.0, &mut good.1, &t, body("total")).unwrap();
    assert_eq!((e.run(&mut good.0, &mut good.1), good.1["left"].clone()), (Flow::Completed, Value::Int(3)));
    e.arrive(&mut s, &mut p, &t, body("other")).unwrap();
    assert_eq!((s.tokens.len(), s.tokens[0].state.as_str()), (1, "error"));
    assert_eq!(e.run(&mut s, &mut p), Flow::Failed);
}
#[test] fn retrying_failed_outputs_uses_what_already_came() {
    // The wait is over: a retry must not wait for a second message, and a restart must
    let mut t = n(1, "core.7", &[2]); t.outputs = vec![out("left", "if(pv!ok, ac!Body.total, error(\"not yet\"))")];
    t.timers = vec![Timer { amounts: vec![("days".into(), "1".into())], ..Default::default() }];
    let m = Model { pvs: vec![pv("left", "Integer"), pv("ok", "Boolean")], nodes: vec![n(0, "core.0", &[1]), t, n(2, "core.1", &[])], ..Default::default() };
    let h = H::default(); let (mut s, mut p, _) = go(&m, &h, &[("ok", Value::Bool(false))]);
    let e = eng(&m, &h); let t = s.tokens[0].clone(); let waits = h.timers.borrow().len();
    e.arrive(&mut s, &mut p, &t, Fields::from([("Body".into(), Value::map(Fields::from([("total".into(), Value::Int(3))])))])).unwrap();
    s = serde_json::from_value(serde_json::to_value(&s).unwrap()).unwrap();
    e.retry(&mut s);
    assert_eq!((e.run(&mut s, &mut p), s.tokens.len()), (Flow::Failed, 1));
    let mut again = s.clone();
    p.insert("ok".into(), Value::Bool(true)); e.retry(&mut s);
    assert_eq!((e.run(&mut s, &mut p), p["left"].clone(), h.timers.borrow().len()), (Flow::Completed, Value::Int(3), waits));
    let id = again.tokens[0].id; e.repair(&mut again, id, "restart", None).unwrap();
    assert_eq!((e.run(&mut again, &mut p), h.timers.borrow().len()), (Flow::Active, waits + 1));
}
#[test] fn retrying_failed_subprocess_outputs_never_starts_it_again() {
    let mut sub = n(1, "internal.38", &[2]);
    sub.sub = Some(Sub { model: "child".into(), ..Default::default() });
    sub.outputs = vec![out("small", "error(\"not yet\")")];
    let m = Model { pvs: vec![pv("small", "Integer")], nodes: vec![n(0, "core.0", &[1]), sub, n(2, "core.1", &[])], ..Default::default() };
    let h = H::default(); let e = eng(&m, &h);
    let mut s = e.start(); let mut p = Engine::initial_pvs(&m, &Fields::new()).unwrap();
    s.tokens[0].node = 1; s.tokens[0].state = "sub".into(); let t = s.tokens[0].clone();
    e.arrive(&mut s, &mut p, &t, Fields::from([("answer".into(), Value::Int(4))])).unwrap();
    assert_eq!(s.tokens[0].state, "error");
    e.retry(&mut s); e.run(&mut s, &mut p);
    assert!(h.subs.borrow().is_empty());
}
#[test] fn settings_missing_from_an_imported_step_are_saved() {
    let (_, xml) = blank("Bare", "", "");
    let mut m = parse(&xml).unwrap();
    m.nodes.push(Node { id: 7, kind: "internal.17".into(), name: "Ask".into(), ..Default::default() });
    let mut xml = write(&xml, &m).unwrap();
    for tag in ["deadline", "escalations", "exception-flow", "event-producers", "multiple-instance"] {
        for (open, close) in [(format!("<{tag}/>"), String::new()), (format!("<{tag}>"), format!("</{tag}>"))] {
            while let Some(i) = xml.find(&open) { let j = if close.is_empty() { i + open.len() } else { i + xml[i..].find(&close).unwrap() + close.len() }; xml.replace_range(i..j, ""); }
        }
    }
    let mut m = parse(&xml).unwrap();
    let n = m.nodes.iter_mut().find(|n| n.id == 7).unwrap();
    n.deadline = Some(Deadline { unit: "days".into(), amount: "2".into(), ..Default::default() });
    n.multi = Some(Multi { kind: 4, expr: "3".into(), ..Default::default() });
    let back = parse(&write(&xml, &m).unwrap()).unwrap();
    let n = back.nodes.iter().find(|n| n.id == 7).unwrap();
    assert_eq!(n.deadline.as_ref().map(|d| d.amount.as_str()), Some("2"));
    assert!(n.multi.is_some());
}

#[test] fn a_message_wait_can_time_out_or_fail() {
    let mut wait = n(1, "papillon.receive-message", &[2]);
    wait.params = vec![Param { name: "Correlation".into(), expr: "\"A\"".into(), ..Default::default() }];
    wait.exceptions = vec![Timer { amounts: vec![("days".into(), "1".into())], to: Some(3), ..Default::default() }];
    let mut late = n(3, "internal.16", &[2]); late.outputs = vec![out("how", "\"late\"")];
    let m = Model { pvs: vec![pv("how", "Text")], nodes: vec![n(0, "core.0", &[1]), wait, n(2, "core.1", &[]), late], ..Default::default() };
    let h = H::default(); let e = eng(&m, &h);
    let (mut s, mut p, f) = go(&m, &h, &[]);
    assert_eq!((f, h.timers.borrow().len()), (Flow::Active, 1));
    let token = s.tokens[0].id;
    // Whatever else it waited for, only a wait of that kind can fail this way
    assert!(!e.fail(&mut s, token, "sub", "gone"));
    assert!(e.timer(&mut s, &mut p, token).unwrap());
    assert_eq!((e.run(&mut s, &mut p), p["how"].to_text().as_str()), (Flow::Completed, "late"));
    let (mut s, mut p, _) = go(&m, &h, &[]);
    let token = s.tokens[0].id;
    assert!(e.fail(&mut s, token, "message", "gone"));
    assert_eq!((e.run(&mut s, &mut p), s.tokens[0].message.as_str()), (Flow::Failed, "gone"));
    assert!(!e.timer(&mut s, &mut p, token).unwrap());
}
#[test] fn a_step_can_wait_before_it_starts() {
    let mut late = n(1, "internal.16", &[2]); late.timers = vec![Timer { amounts: vec![("hours".into(), "2".into())], ..Default::default() }];
    late.outputs = vec![out("done", "\"yes\"")];
    let m = Model { pvs: vec![pv("done", "Text")], nodes: vec![n(0, "core.0", &[1]), late, n(2, "core.1", &[])], ..Default::default() };
    let h = H::default(); let (mut s, mut p, f) = go(&m, &h, &[]);
    assert_eq!((f, s.tokens[0].state.as_str(), h.timers.borrow().len()), (Flow::Active, "timer", 1));
    assert!(p["done"].is_null());
    let (e, id) = (eng(&m, &h), s.tokens[0].id);
    assert!(e.timer(&mut s, &mut p, id).unwrap());
    assert_eq!(e.run(&mut s, &mut p), Flow::Completed);
    assert_eq!((p["done"].to_text().as_str(), h.timers.borrow().len()), ("yes", 1), "it waits once");
    // Starting it by hand doesn't wait again
    let (mut s, mut p, _) = go(&m, &h, &[]);
    let id = s.tokens[0].id;
    e.repair(&mut s, id, "restart", None).unwrap();
    assert_eq!(e.run(&mut s, &mut p), Flow::Completed);
    assert!(!e.timer(&mut s, &mut p, id).unwrap());
}
#[test] fn a_repeated_step_moves_on_when_enough_instances_are_done() {
    // How often the next step ran after each of three instances finished
    for (after, count, want) in [("", "", [0, 0, 1]), ("first", "", [1, 1, 1]), ("count", "1 + 1", [0, 1, 1]), ("count", "9", [0, 0, 1]), ("each", "", [1, 2, 3])] {
        let mut vote = n(1, "internal.17", &[2]);
        vote.assignees = vec![Assignee { kind: "user".into(), value: "ana".into() }];
        vote.multi = Some(Multi { kind: 4, expr: "3".into(), after: after.into(), count: count.into(), ..Default::default() });
        let m = Model { nodes: vec![n(0, "core.0", &[1]), vote, n(2, "internal.16", &[3]), n(3, "core.1", &[])], ..Default::default() };
        let h = H::default(); let (mut s, mut p, _) = go(&m, &h, &[]); let e = eng(&m, &h);
        for (i, want) in want.into_iter().enumerate() {
            let t = s.tokens.iter().find(|t| t.state == "task").unwrap().clone();
            e.finish(&mut s, &mut p, &t, Fields::new()).unwrap();
            let flow = e.run(&mut s, &mut p);
            assert_eq!(s.done.get(&2).copied().unwrap_or(0), want, "{after} {count}, instance {}", i + 1);
            assert_eq!(flow, if i == 2 { Flow::Completed } else { Flow::Active });
        }
    }
    let mut bad = n(1, "internal.16", &[]); bad.multi = Some(Multi { kind: 4, expr: "3".into(), after: "count".into(), ..Default::default() });
    let m = Model { nodes: vec![n(0, "core.0", &[1]), bad], ..Default::default() };
    assert_eq!(go(&m, &H::default(), &[]).2, Flow::Failed);
}
#[test] fn priorities_change_one_level_at_a_time() {
    let mut t = n(1, "internal.17", &[]); t.assignees = vec![Assignee { kind: "user".into(), value: "ana".into() }];
    t.escalations = ["raise", "raise", "low", "lower", ""].map(|p| Escalation { priority: p.into(), ..Default::default() }).into();
    let m = Model { nodes: vec![n(0, "core.0", &[1]), t], ..Default::default() };
    let h = H::default(); let (mut s, mut p, _) = go(&m, &h, &[]); let (e, id) = (eng(&m, &h), s.tokens[0].id);
    for (i, want) in [0, 0, 2, 2, 2].into_iter().enumerate() { assert!(e.escalate(&mut s, &mut p, id, i).unwrap()); assert_eq!(s.tokens[0].priority, Some(want)); }
}
#[test] fn start_repeat_and_priority_settings_round_trip() {
    let (_, xml) = blank("Rota", "", "");
    let mut m = parse(&xml).unwrap();
    let mut t = n(5, "internal.17", &[]);
    t.assignees = vec![Assignee { kind: "user".into(), value: "ana".into() }];
    t.priority = Some(0);
    t.timers = vec![Timer { amounts: vec![("days".into(), "2".into())], ..Default::default() }];
    t.multi = Some(Multi { kind: 4, expr: "5".into(), after: "count".into(), count: "pv!need < 3".into(), ..Default::default() });
    t.escalations = vec![Escalation { amounts: vec![("hours".into(), "1".into())], priority: "raise".into(), ..Default::default() }];
    m.nodes.push(t);
    let xml = write(&xml, &m).unwrap();
    let mut m = parse(&xml).unwrap();
    let t = m.nodes.last_mut().unwrap();
    assert_eq!((t.priority, t.timers[0].amounts[0].1.as_str(), t.escalations[0].priority.as_str()), (Some(0), "2", "raise"));
    let mu = t.multi.as_mut().unwrap();
    assert_eq!((mu.after.as_str(), mu.count.as_str()), ("count", "pv!need < 3"));
    mu.after = "each".into(); t.priority = None; t.timers.clear();
    let again = parse(&write(&xml, &m).unwrap()).unwrap();
    let t = again.nodes.last().unwrap();
    assert_eq!((t.priority, t.timers.len(), t.multi.as_ref().unwrap().after.as_str()), (None, 0, "each"));
}
#[test] fn a_step_scheduled_to_start_again_is_noticed() {
    let (_, xml) = blank("Rota", "", "");
    let mut m = parse(&xml).unwrap();
    let mut t = n(5, "internal.16", &[]); t.timers = vec![Timer { amounts: vec![("days".into(), "2".into())], ..Default::default() }];
    m.nodes.push(t);
    let xml = write(&xml, &m).unwrap();
    assert!(!parse(&xml).unwrap().nodes.last().unwrap().recurring);
    assert!(parse(&xml.replace("isRecurring=\"false\"", "isRecurring=\"true\"")).unwrap().nodes.last().is_some_and(|n| n.recurring && n.repeat.is_none()), "It might never end");
}
#[test] fn a_step_reached_again_while_open() {
    // The first task's two paths both lead to the review, one after the other
    for (how, open, tasks) in [("", 2, 2), ("keep", 1, 1), ("replace", 1, 2)] {
        let ana = || vec![Assignee { kind: "user".into(), value: "ana".into() }];
        let (mut review, mut ask) = (n(2, "internal.17", &[3]), n(1, "internal.17", &[2]));
        review.assignees = ana(); review.reentry = how.into(); ask.assignees = ana();
        let m = Model { nodes: vec![n(0, "core.0", &[1, 2]), ask, review, n(3, "core.1", &[])], ..Default::default() };
        let h = H::default(); let (mut s, mut p, _) = go(&m, &h, &[]); let e = eng(&m, &h);
        let first = s.tokens.iter().find(|t| t.node == 2).unwrap().id;
        let t = s.tokens.iter().find(|t| t.node == 1).unwrap().clone();
        e.finish(&mut s, &mut p, &t, Fields::new()).unwrap();
        assert_eq!(e.run(&mut s, &mut p), Flow::Active);
        assert_eq!(s.tokens.iter().filter(|t| t.node == 2).count(), open, "{how}");
        assert_eq!(h.tasks.borrow().len() - 1, tasks, "{how}");
        assert_eq!(s.tokens.iter().any(|t| t.id == first), how != "replace");
    }
    let (_, xml) = blank("Rota", "", ""); let mut m = parse(&xml).unwrap();
    let mut t = n(5, "internal.17", &[]); t.reentry = "keep".into(); t.refresh = true; m.nodes.push(t);
    let xml = write(&xml, &m).unwrap(); let mut m = parse(&xml).unwrap();
    assert_eq!(m.nodes.last().unwrap().reentry, "keep");
    assert!(m.nodes.last().unwrap().refresh);
    m.nodes.last_mut().unwrap().reentry = "replace".into();
    assert_eq!(parse(&write(&xml, &m).unwrap()).unwrap().nodes.last().unwrap().reentry, "replace");
}

#[test]
fn process_name_and_priority_reach_steps_and_exports() {
    let (_, xml) = model::blank("Orders", "", "folder");
    let mut m = model::parse(&xml).unwrap();
    assert_eq!(m.priority, None);
    m.priority = Some(0);
    let edited = model::write(&xml, &m).unwrap();
    assert!(edited.contains("<priority id=\"0\"/><form-map/>"), "{edited}");
    let m = model::parse(&edited).unwrap();
    let h = H::default();
    let mut e = eng(&m, &h);
    let shown = |e: &Engine| ["name", "priority"].map(|k| e.env(&Fields::new(), None).get("pp", k).unwrap().value.to_text());
    assert_eq!(shown(&e), ["Orders", "High"]);
    e.name = "Order 7".into();
    assert_eq!(shown(&e), ["Order 7", "High"]);
}

#[test]
fn someone_can_step_back_in_a_chain() {
    let mut m = Model { nodes: vec![n(0, "core.0", &[1]), n(1, "internal.17", &[2]), n(2, "internal.16", &[3]), n(3, "internal.17", &[4]), n(4, "core.1", &[])], ..Default::default() };
    for x in &mut m.nodes { for c in &mut x.to { c.chained = true } }
    for i in [1, 3] { m.nodes[i].assignees = vec![Assignee { kind: "user".into(), value: "ana".into() }]; }
    let h = H::default();
    let (mut s, mut p, _) = go(&m, &h, &[]);
    let first = s.tokens[0].clone();
    { let e = eng(&m, &h); e.finish(&mut s, &mut p, &first, Fields::new()).unwrap(); e.run(&mut s, &mut p); }
    let second = s.tokens[0].clone();
    assert_eq!((second.node, second.chain.map(|c| c.0)), (3, Some(first.id)));
    assert!(eng(&m, &h).back(&mut s, second.id, 1, 0).is_err(), "only where the step allows it");
    m.nodes[1].allows_back = true;
    let e = eng(&m, &h);
    assert!(e.back(&mut s, first.id, 1, 0).is_err(), "a finished task");
    e.back(&mut s, second.id, 1, 0).unwrap();
    e.run(&mut s, &mut p);
    let again = s.tokens[0].clone();
    assert_eq!((s.tokens.len(), again.node, again.state.as_str(), again.chain), (1, 1, "task", Some((0, 1))));
    assert!(again.id > second.id);
    e.finish(&mut s, &mut p, &again, Fields::new()).unwrap();
    e.run(&mut s, &mut p);
    assert_eq!((s.tokens[0].node, s.done.get(&2).copied()), (3, Some(2)), "the step between runs again");
    m.nodes[1].multi = Some(Multi { expr: "2".into(), ..Default::default() });
    let id = s.tokens[0].id;
    assert!(eng(&m, &h).back(&mut s, id, 1, 0).is_err(), "repeated tasks");
}

#[test]
fn no_step_back_past_a_join_that_used_other_arrivals() {
    // start, split: a task and a script; both meet, then the next task
    let mut m = Model { nodes: vec![n(0, "core.0", &[1]), n(1, "core.2", &[2, 3]), n(2, "internal.17", &[4]), n(3, "internal.16", &[4]), n(4, "core.2", &[5]), n(5, "internal.16", &[6]), n(6, "internal.17", &[7]), n(7, "core.1", &[])], ..Default::default() };
    for x in &mut m.nodes { for c in &mut x.to { c.chained = true } }
    for i in [2, 6] { m.nodes[i].assignees = vec![Assignee { kind: "user".into(), value: "ana".into() }]; m.nodes[i].allows_back = true; }
    let h = H::default();
    let (mut s, mut p, _) = go(&m, &h, &[]);
    let e = eng(&m, &h);
    let first = s.tokens[0].clone();
    e.finish(&mut s, &mut p, &first, Fields::new()).unwrap(); e.run(&mut s, &mut p);
    let second = s.tokens[0].clone();
    assert_eq!((second.node, second.chain.map(|c| c.0), second.merged), (6, Some(first.id), true), "the chain goes on");
    assert!(e.back(&mut s, second.id, 2, 0).is_err());
    assert_eq!(s.tokens[0].id, second.id, "and nothing changed");
}

#[test]
fn a_repeated_step_reached_twice_counts_as_open_before_it_runs() {
    for (reentry, sequential, tasks) in [("keep", false, 2), ("replace", false, 2), ("keep", true, 1), ("replace", true, 1)] {
        let mut m = Model { nodes: vec![n(0, "core.0", &[1]), n(1, "core.2", &[2, 3]), n(2, "internal.16", &[4]), n(3, "internal.16", &[4]), n(4, "internal.17", &[5]), n(5, "internal.16", &[6]), n(6, "core.1", &[])], ..Default::default() };
        m.nodes[4].assignees = vec![Assignee { kind: "user".into(), value: "ana".into() }];
        m.nodes[4].multi = Some(Multi { kind: 4, expr: "2".into(), sequential, ..Default::default() });
        m.nodes[4].reentry = reentry.into();
        let h = H::default();
        let (mut s, mut p, _) = go(&m, &h, &[]);
        let e = eng(&m, &h);
        assert_eq!(s.tokens.iter().filter(|t| t.state == "task").count(), tasks, "{reentry} {sequential} {:?}", s.tokens);
        assert_eq!(s.tokens.len(), 2, "{reentry} {sequential} {:?}", s.tokens);
        for _ in 0..2 { let t = s.tokens.iter().find(|t| t.state == "task").unwrap().clone(); e.finish(&mut s, &mut p, &t, Fields::new()).unwrap(); e.run(&mut s, &mut p); }
        assert_eq!((s.done.get(&5).copied(), s.tokens.len()), (Some(1), 0), "{reentry} {sequential} moves on once");
    }
}

#[test]
fn a_delay_that_wakes_twice_starts_the_step_once() {
    let mut m = Model { nodes: vec![n(0, "core.0", &[1]), n(1, "internal.17", &[2]), n(2, "core.1", &[])], ..Default::default() };
    m.nodes[1].assignees = vec![Assignee { kind: "user".into(), value: "ana".into() }];
    let timer = || Timer { amounts: vec![("minutes".into(), "5".into())], ..Default::default() };
    m.nodes[1].timers = vec![timer()];
    m.nodes[1].exceptions = vec![Timer { to: Some(2), ..timer() }];
    let h = H::default();
    let (mut s, mut p, _) = go(&m, &h, &[]);
    let e = eng(&m, &h);
    let waiting = s.tokens[0].id;
    assert!(e.timer(&mut s, &mut p, waiting).unwrap());
    e.run(&mut s, &mut p);
    assert_eq!(s.tokens[0].state, "task");
    assert!(!e.timer(&mut s, &mut p, waiting).unwrap());
    assert_eq!(s.tokens[0].state, "task");
}

#[test]
fn recurring_steps_resume_once_and_observe_limits() {
    for (end, value, runs, wakes) in [("count", "3", 3, 3), ("date", "today()-1", 0, 0), ("condition", "pv!ran>=2", 2, 3)] {
        let (_, xml) = blank("Tick", "", "");
        let mut m = parse(&xml).unwrap();
        m.pvs = vec![pv("ran", "Integer")];
        m.nodes = vec![n(0, "core.0", &[1]), n(1, "internal.16", &[2]), n(2, "core.1", &[])];
        m.nodes[1].outputs = vec![out("ran", "pv!ran+1")];
        m.nodes[1].timers = vec![Timer { amounts: vec![("hours".into(), "1".into())], ..Default::default() }];
        m.nodes[1].repeat = Some(Repeat { amounts: vec![("minutes".into(), "5".into())], end: end.into(), value: value.into() });
        let m = parse(&write(&xml, &m).unwrap()).unwrap();
        let h = H::default();
        let (mut s, mut p, _) = go(&m, &h, &[("ran", Value::Int(0))]);
        let e = eng(&m, &h);
        for i in 0..wakes {
            s = serde_json::from_value(serde_json::to_value(s).unwrap()).unwrap();
            let id = h.timers.borrow()[i];
            assert!(e.timer(&mut s, &mut p, id).unwrap());
            e.run(&mut s, &mut p);
            assert!(!e.timer(&mut s, &mut p, id).unwrap());
        }
        assert_eq!(p["ran"].int(), Some(runs));
        assert_eq!(s.done.get(&2).copied().unwrap_or_default(), runs);
        assert!(s.tokens.is_empty());
    }
}

#[test]
fn a_repeat_without_an_end_stops_with_the_process_and_older_waits_fire_once() {
    let (_, xml) = blank("Ticks", "", "");
    let mut m = parse(&xml).unwrap();
    m.nodes = vec![n(0, "core.0", &[1]), n(1, "internal.16", &[2]), n(2, "core.1", &[])];
    m.nodes[1].timers = vec![Timer { amounts: vec![("days".into(), "1".into())], ..Default::default() }];
    m.nodes[1].repeat = Some(Repeat { amounts: vec![("days".into(), "1".into())], ..Default::default() });
    let xml = write(&xml, &m).unwrap();
    for legacy in [false, true] {
        let mut m = parse(&xml).unwrap();
        m.nodes[2].terminate = !legacy;
        let h = H::default();
        let (mut s, mut p, _) = go(&m, &h, &[]);
        if legacy { s.tokens[0].occurrence = None; }
        let e = eng(&m, &h);
        let token = s.tokens[0].id;
        e.timer(&mut s, &mut p, token).unwrap();
        assert_eq!(e.run(&mut s, &mut p), Flow::Completed);
        assert_eq!(h.timers.borrow().len(), if legacy { 1 } else { 2 });
        assert!(!e.timer(&mut s, &mut p, *h.timers.borrow().last().unwrap()).unwrap());
    }
}

#[test]
fn escalation_sends_once_after_success() {
    let mut task = n(1, "internal.17", &[]);
    task.assignees = vec![Assignee { kind: "user".into(), value: "ana".into() }];
    task.escalations.push(Escalation { priority: "high".into(), send: Some(SendMessage {
        process_model: "\"destination\"".into(), correlation: "pp!id".into(), body: "\"A & B\"".into(),
    }), ..Default::default() });
    let m = Model { nodes: vec![n(0, "core.0", &[1]), task], ..Default::default() };
    let h = H::default();
    let (mut s, mut p, _) = go(&m, &h, &[]);
    let (e, id) = (eng(&m, &h), s.tokens[0].id);
    assert!(e.escalate(&mut s, &mut p, id, 0).unwrap());
    assert_eq!(s.tokens[0].priority, Some(0));
    assert!(!e.escalate(&mut s, &mut p, id, 0).unwrap());
    assert_eq!(*h.services.borrow(), ["papillon.send-message"]);
    // Started over, the task escalates again
    e.repair(&mut s, id, "restart", None).unwrap();
    e.run(&mut s, &mut p);
    let id = s.tokens[0].id;
    assert_eq!(s.tokens[0].priority, None);
    // A message that can't go out is noted, and the rest of the escalation still happens
    *h.fail.borrow_mut() = true;
    assert!(e.escalate(&mut s, &mut p, id, 0).unwrap());
    assert_eq!(s.tokens[0].priority, Some(0));
    assert!(s.log.iter().any(|(_, what, why)| what == "error" && why.contains("wasn't sent. offline")), "{:?}", s.log);
}

#[test]
fn a_repeating_task_nobody_finishes_keeps_its_reentry_rule_and_a_limit() {
    for (rule, wakes, open) in [("keep", 5, 1), ("replace", 5, 1), ("", 1003, 1001)] {
        let mut task = n(1, "internal.17", &[]);
        task.assignees = vec![Assignee { kind: "user".into(), value: "ana".into() }];
        task.timers = vec![Timer { amounts: vec![("hours".into(), "1".into())], ..Default::default() }];
        task.repeat = Some(Repeat { amounts: vec![("minutes".into(), "5".into())], ..Default::default() });
        task.reentry = rule.into();
        let m = Model { nodes: vec![n(0, "core.0", &[1]), task], ..Default::default() };
        let h = H::default();
        let (mut s, mut p, _) = go(&m, &h, &[]);
        let e = eng(&m, &h);
        for _ in 0..wakes {
            let Some(id) = s.tokens.iter().find(|t| t.state == "timer").map(|t| t.id) else { break };
            e.timer(&mut s, &mut p, id).unwrap();
            e.run(&mut s, &mut p);
        }
        // The one past the limit waits as a failed step, and no further run is due
        assert_eq!(s.tokens.iter().filter(|t| t.state != "timer").count(), open, "{rule}");
        assert_eq!(s.tokens.iter().any(|t| t.state == "timer"), !rule.is_empty());
        assert_eq!(h.tasks.borrow().len(), if rule == "replace" { 5 } else { open.min(1000) });
    }
}

#[test]
fn quick_tasks_use_the_lane_and_never_hold_the_process_open() {
    let (_, xml) = blank("Notes", "", "");
    let mut m = parse(&xml).unwrap();
    m.nodes = vec![n(0, "core.0", &[1]), n(1, "internal.17", &[2]), n(2, "internal.17", &[3]), n(3, "core.1", &[])];
    m.lanes.push(Lane { assign: true, assignees: vec![Assignee { kind: "group".into(), value: "team".into() }], ..Default::default() });
    m.nodes[1].quick_task = true;
    m.nodes[1].lane = Some(0);
    m.nodes[2].assignees = vec![Assignee { kind: "user".into(), value: "ana".into() }];
    let xml = write(&xml, &m).unwrap();
    let mut m = parse(&xml).unwrap();
    let h = H::default();
    let (mut s, mut p, flow) = go(&m, &h, &[]);
    assert_eq!(flow, Flow::Active);
    assert_eq!(h.tasks.borrow().len(), 1);
    let e = eng(&m, &h);
    assert_eq!(e.quick_offer(&s, &p, 1).unwrap().1[0].to_text(), "team");
    assert!(e.start_quick(&mut s, 2, "ben").is_err());
    let main = s.tokens[0].clone();
    for _ in 0..2 {
        e.start_quick(&mut s, 1, "ben").unwrap();
        assert_eq!(e.run(&mut s, &mut p), Flow::Active);
        assert_eq!(h.tasks.borrow().last().unwrap().2, "ben");
    }
    e.finish(&mut s, &mut p, &main, Fields::new()).unwrap();
    assert_eq!(e.run(&mut s, &mut p), Flow::Completed);
    assert!(s.tokens.is_empty() && s.quick.is_empty());
    m.nodes[1].quick_task = false;
    assert!(!parse(&write(&xml, &m).unwrap()).unwrap().nodes[1].quick_task);
}

#[test]
fn inherited_priority_survives_edits_without_changing_legacy_tasks() {
    let (_, xml) = blank("Priority", "", "");
    let mut m = parse(&xml).unwrap();
    m.priority = Some(2);
    m.nodes = vec![n(0, "core.0", &[1, 2]), n(1, "internal.17", &[]), n(2, "internal.17", &[])];
    for t in &mut m.nodes[1..] {
        t.assignees.push(Assignee { kind: "user".into(), value: "ana".into() });
        t.escalations.push(Escalation { priority: "raise".into(), ..Default::default() });
    }
    let xml = write(&xml, &m).unwrap();
    let m = parse(&xml).unwrap();
    let h = H::default();
    let (mut s, mut p, _) = go(&m, &h, &[]);
    let e = eng(&m, &h);
    assert_eq!(e.env(&p, Some(&s.tokens[0])).get("tp", "priority").unwrap().value.to_text(), "Low");
    let id = s.tokens[0].id;
    assert!(e.escalate(&mut s, &mut p, id, 0).unwrap());
    assert_eq!(s.tokens[0].priority, Some(NORMAL));

    let old = xml.replace("<papillonInheritPriority>true</papillonInheritPriority>", "");
    let mut m = parse(&old).unwrap();
    assert!(m.nodes[1..].iter().all(|t| t.priority == Some(NORMAL)));
    assert_eq!(write(&old, &m).unwrap(), old);
    m.nodes[1].priority = None;
    let edited = write(&old, &m).unwrap();
    let mut m = parse(&edited).unwrap();
    assert_eq!((m.nodes[1].priority, m.nodes[2].priority), (None, Some(NORMAL)));
    m.nodes[2].priority = None;
    assert_eq!(parse(&write(&edited, &m).unwrap()).unwrap().nodes[2].priority, None);
    m.priority = Some(3);
    assert!(write(&edited, &m).is_err());
}

#[test]
fn history_records_every_copy_without_changing_routing_or_saved_log() {
    let mut x = n(1, "service", &[2]);
    x.multi = Some(Multi { kind: 4, expr: "3".into(), ..Default::default() });
    let m = Model { nodes:vec![n(0,"core.0",&[1]),x,n(2,"core.1",&[])], ..Default::default() };
    let (s,_,flow) = go(&m,&H::default(),&[]);
    assert_eq!(flow, Flow::Completed);
    let copies: Vec<_> = s.events.iter().filter(|e| e.node == 1).collect();
    assert_eq!(copies.iter().map(|e| e.instance.unwrap()).collect::<Vec<_>>(), [(1,3),(2,3),(3,3)]);
    assert!(copies.iter().all(|e| e.actor == "system" && e.finished >= e.started.unwrap()));
    assert_eq!(s.done[&1], 1);
    let old = serde_json::to_value(&s).unwrap();
    assert!(old.get("events").is_none());
    assert_eq!(old["log"][1], serde_json::json!([1,"completed","n1"]));
    assert!(serde_json::from_value::<State>(old).unwrap().events.is_empty());
}

#[test]
fn history_preserves_failure_and_retry_of_the_same_round() {
    let m = Model { nodes:vec![n(0,"core.0",&[1]),n(1,"service",&[])], ..Default::default() };
    let h = H::default();
    h.fail.replace(true);
    let (mut s,mut p,flow) = go(&m,&h,&[]);
    assert_eq!(flow, Flow::Failed);
    h.fail.replace(false);
    let e = eng(&m,&h);
    e.retry(&mut s);
    assert_eq!(e.run(&mut s,&mut p), Flow::Completed);
    assert_eq!(s.events[1].detail, "offline");
    assert_eq!(s.events[2].result, "completed");
    assert_eq!((s.events[1].round,s.events[2].round), (1,1));
}
