//! Design checks on an expression's text: variables nobody reads and queries that run once per item.

use crate::eval::sysrule;
use crate::parser::{parse, split_name, Expr, ExprKind};
use std::collections::HashSet;
use std::sync::Arc;

/// What a check found, with the place in the text it's about.
#[derive(Debug, Clone, PartialEq)]
pub struct Finding { pub text: String, pub span: (usize, usize) }

const QUERIES: &[&str] = &["a!queryrecordtype", "a!queryentity", "a!queryrecordbyidentifier", "a!queryprocessanalytics", "queryrecord", "queryprocessanalytics"];
const LOOPS: &[&str] = &["a!foreach", "apply", "reduce", "merge"];

/// The lower-case name a call goes by, with its domain, such as `a!foreach`.
fn called(e: &Expr) -> Option<String> {
    match &e.kind {
        ExprKind::Name(d, f) if d.is_empty() => Some(f.to_lowercase()),
        ExprKind::Name(d, f) => Some(format!("{d}!{}", f.to_lowercase())),
        ExprKind::Ref(id) => sysrule(id).map(|s| format!("a!{}", s.to_lowercase())),
        _ => None,
    }
}

fn kids(e: &Expr) -> Vec<&Arc<Expr>> {
    match &e.kind {
        ExprKind::List(l) => l.iter().collect(),
        ExprKind::Dict(d) => d.iter().map(|x| &x.1).collect(),
        ExprKind::Call(f, a) => std::iter::once(f).chain(a.iter().map(|a| &a.value)).collect(),
        ExprKind::Index(a, b) | ExprKind::Bin(_, a, b) => vec![a, b],
        ExprKind::Dot(a, _) | ExprKind::Neg(a) | ExprKind::Percent(a) => vec![a],
        _ => vec![],
    }
}

/// The names read in a domain, such as every `ri!` name, in lower case.
pub fn names(e: &Expr, domain: &str, out: &mut HashSet<String>) {
    if let ExprKind::Name(d, n) = &e.kind { if d == domain { out.insert(n.to_lowercase()); } }
    for k in kids(e) { names(k, domain, out) }
}

/// Every check on one expression. `slow` says whether a rule, by its stored reference, runs a query.
pub fn check(src: &str, slow: &dyn Fn(&str) -> bool) -> Vec<Finding> {
    let Ok(e) = parse(src) else { return vec![] };
    let mut out = vec![];
    walk(&e, false, slow, &mut out, &mut HashSet::new());
    out.sort_by_key(|f| f.span.0);
    out
}

/// Inspect calls, ignoring quoted text, comments and unrelated rule names.
pub fn uses_clock(e: &Expr) -> bool {
    if let ExprKind::Call(f, _) = &e.kind {
        if matches!(called(f).as_deref(), Some("today" | "now" | "fn!today" | "fn!now")) { return true }
    }
    kids(e).into_iter().any(|k| uses_clock(k))
}

#[test]
fn clock_calls() {
    for (src, want) in [("year(TODAY())", true), ("now ()", true), ("fn!today()", true), ("/* today() */ 1", false), ("\"now()\"", false), ("rule!today()", false)] {
        assert_eq!(uses_clock(&parse(src).unwrap()), want, "{src}");
    }
}

/// Check cached initializers, including projections like query(...).data and
/// calls through named or stored rules. Visit each rule body at most once.
pub(crate) fn may_query(e: &Arc<Expr>, host: &dyn crate::Host) -> bool {
    let mut pending = vec![e.clone()];
    let mut seen = HashSet::new();
    while let Some(expr) = pending.pop() {
        let mut found = false;
        crate::parser::walk(&expr, &mut |x| {
            if found { return }
            if called(x).is_some_and(|n| QUERIES.contains(&n.as_str())) { found = true; return }
            let rule = match &x.kind {
                ExprKind::Name(d, name) if d == "rule" || d == "cons" => host.rule_by_name(name),
                ExprKind::Ref(id) if sysrule(id).is_none() => host.rule_by_id(id),
                ExprKind::Call(f, _) => match &f.kind {
                    ExprKind::Name(d, name) if d.is_empty() && !crate::functions::known(&name.to_lowercase()) => host.rule_by_name(name),
                    _ => return,
                },
                _ => return,
            };
            match rule.as_deref() {
                Some(r) if seen.insert(r.uuid.clone()) => match &r.body {
                    crate::eval::Body::Expr(body) => pending.push(body.clone()),
                    crate::eval::Body::Native => found = true,
                    _ => {}
                },
                None if matches!(x.kind, ExprKind::Call(..)) => found = true,
                _ => {}
            }
        });
        if found { return true }
    }
    false
}

/// Whether an expression runs a query itself or through a rule.
pub fn queries(src: &str, slow: &dyn Fn(&str) -> bool) -> bool {
    fn any(e: &Expr, slow: &dyn Fn(&str) -> bool) -> bool {
        if let ExprKind::Call(f, _) = &e.kind {
            if called(f).is_some_and(|n| QUERIES.contains(&n.as_str())) { return true }
            if let ExprKind::Ref(id) = &f.kind { if sysrule(id).is_none() && slow(id) { return true } }
        }
        kids(e).into_iter().any(|k| any(k, slow))
    }
    parse(src).is_ok_and(|e| any(&e, slow))
}

fn walk(e: &Expr, looping: bool, slow: &dyn Fn(&str) -> bool, out: &mut Vec<Finding>, free: &mut HashSet<String>) {
    if let ExprKind::Name(d, n) = &e.kind { if d == "local" { free.insert(n.to_lowercase()); } }
    if let ExprKind::Call(f, args) = &e.kind {
        let n = called(f).unwrap_or_default();
        if looping {
            if QUERIES.contains(&n.as_str()) { out.push(Finding { text: format!("{} runs once for every item of a loop. Query once before the loop and look items up in the result", display(&n)), span: e.span }) }
            else if let ExprKind::Ref(id) = &f.kind { if sysrule(id).is_none() && slow(id) { out.push(Finding { text: "A rule that queries data runs once for every item of a loop. Query once before the loop and look items up in the result".into(), span: e.span }) } }
        }
        if matches!(n.as_str(), "a!localvariables" | "load" | "with") {
            let Some((body, decls)) = args.split_last() else { return };
            // Walk backwards. A binding covers later declarations and the body,
            // but its own initializer can still refer to the outer binding.
            let mut used = HashSet::new();
            walk(&body.value, looping, slow, out, &mut used);
            for a in decls.iter().rev() {
                let name = match (&a.name, &a.value.kind) {
                    (Some(k), _) => split_name(k).1,
                    (None, ExprKind::Name(d, k)) if d == "local" => k.clone(),
                    _ => continue,
                };
                if !used.remove(&name.to_lowercase()) {
                    out.push(Finding { text: format!("local!{name} is never used"), span: a.value.span });
                }
                if a.name.is_some() { walk(&a.value, looping, slow, out, &mut used) }
            }
            free.extend(used);
            return
        }
        let inner = looping || LOOPS.contains(&n.as_str());
        walk(f, looping, slow, out, free);
        for (i, a) in args.iter().enumerate() {
            // A loop's list is worked out once; only what it does for each item repeats
            let each = inner && !(LOOPS.contains(&n.as_str()) && !looping && (i == 0 && a.name.is_none() || a.name.as_deref().is_some_and(|k| k.eq_ignore_ascii_case("items"))));
            walk(&a.value, each, slow, out, free);
        }
        return
    }
    for k in kids(e) { walk(k, looping, slow, out, free) }
}

fn display(n: &str) -> String {
    match n { "a!queryrecordtype" => "a!queryRecordType()".into(), "a!queryentity" => "a!queryEntity()".into(), "a!queryrecordbyidentifier" => "a!queryRecordByIdentifier()".into(), "a!queryprocessanalytics" => "a!queryProcessAnalytics()".into(), n => format!("{n}()") }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn texts(s: &str) -> Vec<String> { check(s, &|id| id == "slowrule").into_iter().map(|f| f.text).collect() }

    #[test]
    fn finds_locals_nobody_reads() {
        assert_eq!(texts("a!localVariables(local!a: 1, local!b: local!a + 1, local!b)"), Vec::<String>::new());
        assert_eq!(texts("a!localVariables(local!a: 1, local!b: 2, local!b)"), vec!["local!a is never used"]);
        // Saving into a variable is using it
        assert!(texts("a!localVariables(local!x, local!y: 1, a!buttonWidget(saveInto: local!y))").iter().all(|t| !t.contains("local!y")));
    }

    #[test]
    fn unused_locals_respect_scope_and_declaration_order() {
        assert_eq!(texts("a!localVariables(local!empty, 1)"), ["local!empty is never used"]);
        assert_eq!(texts("a!localVariables(local!x: 0, with(local!X: 1, local!x))"), ["local!x is never used"]);
        assert_eq!(texts("load(local!x: 0, with(local!X, local!x))"), ["local!x is never used"]);
        assert!(texts("a!localVariables(local!x: 1, with(local!X: local!x + 1, local!x))").is_empty());
        assert!(texts(r##"#"SYSTEM_SYSRULES_localVariables"(local!x, a!textField(saveInto: local!X))"##).is_empty());
        assert_eq!(texts(r#"a!localVariables(local!x, /* local!x */ "local!x")"#), ["local!x is never used"]);
        assert_eq!(texts("a!localVariables(local!x: 1, {with(local!X: 2, 0), local!x})"), ["local!X is never used"]);
    }

    #[test]
    fn finds_queries_in_loops() {
        assert!(texts(r#"a!forEach(items: a!queryEntity(entity: 1, query: 2), expression: fv!item)"#).is_empty());
        assert_eq!(texts(r#"a!forEach(items: {1, 2}, expression: a!queryRecordType(recordType: 1, fields: 2))"#).len(), 1);
        assert_eq!(texts(r#"a!forEach({1, 2}, #"slowrule"(fv!item))"#).len(), 1);
        assert!(texts(r#"a!forEach({1, 2}, #"quickrule"(fv!item))"#).is_empty());
        assert!(queries(r#"if(true, #"slowrule"(), 1)"#, &|id| id == "slowrule"));
    }
}
