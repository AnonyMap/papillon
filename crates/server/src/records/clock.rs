//! Find fields that need the query clock, without evaluating any rules.
use super::{Col, Obj, Registry, Value};
use papillon_expr::{eval::Body, Expr, ExprKind};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

// Fields blocked by a live cycle retain this rank. They keep the value from the last save.
pub(super) const UNRESOLVED: usize = usize::MAX;

/// What a live field is worked out from: other live fields, by name, and whether a measure is among its inputs.
#[derive(Debug, Default)]
pub(super) struct Uses { pub live: Vec<String>, pub measured: bool }

pub(super) fn columns(reg: &Registry, record: &Obj) -> Vec<Col> {
    let mut cols: Vec<_> = record.data["fields"].as_array().into_iter().flatten().map(|f| {
        let s = |k: &str| f[k].as_str().unwrap_or("").to_string();
        let calc = (f["custom"] == true).then(|| s("expr"));
        let column = if calc.is_some() { format!("cf_{}", s("name").to_lowercase()) } else { s("column").to_lowercase() };
        Col { name: s("name"), column, ty: s("type"), key: f["key"] == true && calc.is_none(),
            uuid: s("uuid"), calc, live: None, measure: None }
    }).collect();
    if !cols.iter().any(|c| c.calc.is_some()) { return cols }

    let names: HashMap<_, _> = cols.iter().enumerate().filter(|(_, c)| c.calc.is_some())
        .map(|(i, c)| (c.name.to_lowercase(), i)).collect();
    let mut users = vec![vec![]; cols.len()];
    let mut needs = vec![vec![]; cols.len()];
    let mut queue = VecDeque::new();
    for (i, col) in cols.iter_mut().enumerate() {
        let Some(expr) = col.calc.as_ref().and_then(|s| papillon_expr::parse(s).ok()) else { continue };
        if papillon_expr::eval::is_measure(&expr) { col.measure = Some(expr); continue }
        let mut deps = HashSet::new();
        if dependencies(reg, record, &expr, &mut deps) { queue.push_back(i) }
        for name in deps {
            if let Some(&j) = names.get(&name) { users[j].push(i); needs[i].push(j) }
        }
        col.live = Some((UNRESOLVED, expr, Default::default()));
    }

    // Propagate first. A cycle with no path to the clock keeps its saved values.
    let mut live = vec![false; cols.len()];
    while let Some(i) = queue.pop_front() {
        if live[i] { continue }
        live[i] = true;
        queue.extend(&users[i]);
    }
    // Count only live inputs. Evaluate them first even when the designer lists them last.
    let mut inputs = vec![0; cols.len()];
    for (i, col) in cols.iter_mut().enumerate() {
        if !live[i] { col.live = None; continue }
        for &j in &users[i] { inputs[j] += 1 }
    }
    queue.extend((0..cols.len()).filter(|&i| live[i] && inputs[i] == 0));
    let mut rank = 0;
    while let Some(i) = queue.pop_front() {
        // Its inputs came first, so theirs are known
        let live_inputs: Vec<_> = needs[i].iter().filter_map(|&j| Some((cols[j].name.clone(), cols[j].live.as_ref()?.2.measured))).collect();
        let measured = needs[i].iter().any(|&j| cols[j].measure.is_some()) || live_inputs.iter().any(|x| x.1);
        if let Some((order, _, uses)) = &mut cols[i].live { *order = rank; rank += 1; *uses = Arc::new(Uses { live: live_inputs.into_iter().map(|x| x.0).collect(), measured }) }
        for &j in &users[i] {
            inputs[j] -= 1;
            if inputs[j] == 0 { queue.push_back(j) }
        }
    }
    cols
}

fn dependencies(reg: &Registry, record: &Obj, expr: &Arc<Expr>, deps: &mut HashSet<String>) -> bool {
    let mut seen = HashSet::new();
    let mut pending = vec![expr.clone()];
    let mut clock = false;
    while let Some(e) = pending.pop() {
        clock |= papillon_expr::lint::uses_clock(&e);
        papillon_expr::parser::walk(&e, &mut |x| {
            let row = |e: &Expr| matches!(&e.kind, ExprKind::Name(d, n) if d == "rv" && n.eq_ignore_ascii_case("record") || d == "ri");
            let rule = match &x.kind {
                ExprKind::Dot(base, name) if row(base) => { deps.insert(name.to_lowercase()); return }
                ExprKind::Index(base, key) if row(base) => {
                    if let ExprKind::Lit(Value::Text(s)) = &key.kind { deps.insert(s.to_lowercase()); }
                    return
                }
                ExprKind::Call(f, args) if matches!(&f.kind, ExprKind::Name(d, n) if (d.is_empty() || d == "fn") && (n.eq_ignore_ascii_case("index") || n.eq_ignore_ascii_case("property"))) => {
                    let arg = |name: &str, i| args.iter().find(|a| a.name.as_ref().is_some_and(|n| n.eq_ignore_ascii_case(name))).or_else(|| args.get(i));
                    if arg("data", 0).is_some_and(|a| row(&a.value)) {
                        if let Some(ExprKind::Lit(Value::Text(s))) = arg("index", 1).map(|a| &a.value.kind) { deps.insert(s.to_lowercase()); }
                    }
                    return
                }
                ExprKind::Name(d, n) if d == "recordtype" => {
                    if let Some(Value::Obj(o)) = reg.record_name(n) { field(record, &o.id, deps) }
                    return
                }
                ExprKind::Ref(id) => {
                    if let Some(path) = id.strip_prefix(crate::store::FIELD) { field(record, path, deps); return }
                    reg.get(id)
                }
                ExprKind::Name(d, n) if d == "rule" || d.is_empty() && !papillon_expr::functions::known(&n.to_lowercase()) => reg.named("rule", n),
                _ => return,
            };
            if let Some(rule) = rule.filter(|o| seen.insert(o.uuid.clone())).and_then(|o| o.rule()) {
                if let Body::Expr(body) = &rule.body { pending.push(body.clone()) }
            }
        });
    }
    clock
}

fn field(record: &Obj, path: &str, deps: &mut HashSet<String>) {
    if let Some((id, uuid)) = path.split_once('/') {
        if id != record.uuid { return }
        if let Some(f) = super::list(&record.data["fields"], "uuid", uuid) {
            if let Some(name) = f["name"].as_str() { deps.insert(name.to_lowercase()); }
        }
    }
}
