//! Static query costs in saved expressions. A grid evaluates its value and
//! background color for every row, even without an explicit loop.
use crate::store::Registry;
use papillon_expr::{eval::{sysrule, Body}, lint, parser::walk, Expr, ExprKind};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

// A button in a cell can query on click. Skip deferred saves when
// deciding what is run during rendering, including inside a called rule.
fn rendering(root: &Arc<Expr>, mut visit: impl FnMut(&Expr)) {
    let mut deferred = HashSet::new();
    let mut until = 0;
    // The parser walks in source order, parent first.
    walk(root, &mut |e| {
        if e.span.0 < until { return }
        if deferred.remove(&e.id) { until = e.span.1; return }
        if let ExprKind::Call(_, args) = &e.kind {
            for a in args {
                if a.name.as_deref().is_some_and(|n| ["saveInto", "onSuccess", "onError"].iter().any(|k| n.eq_ignore_ascii_case(k))) {
                    deferred.insert(a.value.id);
                }
            }
        }
        visit(e);
    });
}

fn platform(f: &Expr) -> Option<&str> {
    match &f.kind {
        ExprKind::Name(d, n) if d == "a" => Some(n),
        ExprKind::Ref(id) => sysrule(id),
        _ => None,
    }
}

fn query(f: &Expr) -> Option<&'static str> {
    if let Some(name) = platform(f) {
        return ["queryRecordType", "queryEntity", "queryRecordByIdentifier", "queryProcessAnalytics"]
            .into_iter().find(|n| n.eq_ignore_ascii_case(name))
    }
    if let ExprKind::Name(d, name) = &f.kind {
        if d.is_empty() { return ["queryrecord", "queryprocessanalytics"].into_iter().find(|n| n.eq_ignore_ascii_case(name)) }
    }
    None
}

fn rule(f: &Expr, reg: &Registry) -> Option<String> {
    match &f.kind {
        ExprKind::Ref(id) if sysrule(id).is_none() => Some(id.clone()),
        ExprKind::Name(d, n) if d == "rule" => reg.named("rule", n).map(|o| o.uuid.clone()),
        _ => None,
    }
}

// Walk the reverse call graph once. Cycles terminate even with no query
// and long chains don't require reparsing each definition for every hop.
/// Whether an expression writes or deletes records itself, now or when someone presses something.
pub(super) fn writes(src: &str) -> bool {
    let Ok(e) = papillon_expr::parse(src) else { return false };
    let mut found = false;
    walk(&e, &mut |e| {
        if let ExprKind::Call(f, _) = &e.kind { found |= platform(f).is_some_and(|n| ["writeRecords", "deleteRecords"].iter().any(|w| n.eq_ignore_ascii_case(w))) }
    });
    found
}

pub(super) fn slow_rules(reg: &Registry) -> HashSet<String> {
    let mut callers = HashMap::<String, Vec<String>>::new();
    let mut pending = vec![];
    for o in reg.all().filter(|o| matches!(o.kind.as_str(), "rule" | "interface")) {
        let Some(r) = o.rule() else { continue };
        let Body::Expr(body) = &r.body else { continue };
        rendering(body, |e| {
            let ExprKind::Call(f, _) = &e.kind else { return };
            if query(f).is_some() { pending.push(o.uuid.clone()); }
            else if let Some(id) = rule(f, reg) { callers.entry(id).or_default().push(o.uuid.clone()); }
        });
    }
    let mut slow = HashSet::new();
    while let Some(id) = pending.pop() {
        if slow.insert(id.clone()) { pending.extend(callers.remove(&id).unwrap_or_default()); }
    }
    slow
}

pub(super) fn findings(src: &str, reg: &Registry, slow: &HashSet<String>) -> Vec<lint::Finding> {
    let mut out = vec![];
    let mut found = BTreeMap::new();
    for f in lint::check(src, &|id| slow.contains(id)) {
        if f.text.contains("never used") { out.push(f); }
        else { found.insert(f.span, f.text); }
    }
    let Ok(root) = papillon_expr::parse(src) else { return vec![] };
    // A loop inside a grid has two sources of repetition. Report the
    // call once, keeping the more specific grid advice.
    let mut cells = HashSet::new();
    let mut until = 0;
    rendering(&root, |e| {
        if cells.remove(&e.id) { until = until.max(e.span.1); }
        let ExprKind::Call(f, args) = &e.kind else { return };
        if let Some(name) = platform(f).filter(|n| ["gridColumn", "gridTextColumn", "gridImageColumn"].iter().any(|c| n.eq_ignore_ascii_case(c))) {
            // Only a!gridColumn takes its per-row value third. The older columns take a list once
            let positional = name.eq_ignore_ascii_case("gridColumn");
            for (i, arg) in args.iter().enumerate() {
                if arg.name.as_deref().map_or(positional && i == 2, |n| n.eq_ignore_ascii_case("value") || n.eq_ignore_ascii_case("backgroundColor")) {
                    cells.insert(arg.value.id);
                }
            }
        }
        if e.span.0 >= until { return }
        let what = if let Some(q) = query(f) { format!("{q}()") }
            else if rule(f, reg).is_some_and(|id| slow.contains(&id)) { "A rule that queries data".to_owned() }
            else { return };
        let frequency = if found.contains_key(&e.span) { "inside a loop for each grid row" } else { "for each grid row" };
        found.insert(e.span, format!("{what} runs {frequency}. Query once before the grid and look up each row in the result"));
    });
    let (mut at, mut line) = (0, 1);
    for (span, mut text) in found {
        line += src[at..span.0].bytes().filter(|b| *b == b'\n').count();
        at = span.0;
        text.push_str(&format!(" (line {line})"));
        out.push(lint::Finding { span, text });
    }
    out.sort_by_key(|f| f.span.0);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::ObjInner;
    use serde_json::json;

    #[test]
    fn writes_records() {
        assert!(writes("a!buttonWidget(saveInto: a!writeRecords(records: ri!r))"));
        assert!(writes("if(true, a!DELETERECORDS(ri!r), null)"));
        assert!(!writes("\"a!writeRecords()\" /* a!deleteRecords() */"));
        assert!(!writes("a!queryRecordType()"));
    }

    #[test]
    fn only_repeated_grid_arguments() {
        let reg = Registry::default();
        let src = r#"
a!gridField(data: a!queryRecordType(), columns: {
  a!gridColumn(label: "a!queryEntity()", showWhen: a!queryEntity(),
    value: a!forEach(items: a!queryRecordType(),
      expression: a!queryEntity().data)),
  #"SYSTEM_SYSRULES_gridColumn_v1"("x", null,
    #"urn:appian:function:v1:a:queryRecordByIdentifier"()),
  a!gridColumn(label: a!queryEntity(), value: /* a!queryEntity() */ a!buttonWidget(saveInto: a!queryEntity()),
    backgroundColor: a!queryProcessAnalytics())
})"#;
        let warnings = findings(src, &reg, &HashSet::new());
        assert_eq!(warnings.len(), 4, "{warnings:?}");
        for (warning, line) in warnings.iter().zip([4,5,7,9]) {
            assert!(warning.text.ends_with(&format!("(line {line})")));
        }
        assert!(warnings[1].text.contains("inside a loop"));
    }

    #[test]
    fn transitive_and_recursive_calls() {
        let make = |id: &str, src: &str| ObjInner::test(id, "rule", None, json!({"definition":src}));
        let mut rules = vec![make("last", "a!queryEntity()"), make("cycle", "rule!cycle()")];
        let mut name = "last".to_owned();
        for i in 0..9 {
            let next = format!("lookup{i}");
            rules.push(make(&next, &format!(r##"#"{name}"()"##)));
            name = next;
        }
        let reg = Registry::test(rules);
        let slow = slow_rules(&reg);
        assert_eq!(slow.len(), 10);
        let warnings = findings("a!gridColumn(value: {rule!cycle(),\n rule!lookup8(),\n #\"last\"()})", &reg, &slow);
        assert_eq!(warnings.len(), 2);
        assert!(warnings[0].text.ends_with("(line 2)"));
        assert!(warnings[1].text.ends_with("(line 3)"));
    }
}
