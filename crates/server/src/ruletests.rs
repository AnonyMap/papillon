//! Runs an application's rule test cases on the server, the way Run All does in the browser, so a pipeline can run them.
use crate::auth::Level;
use crate::host::PHost;
use crate::studio::{given, need};
use anyhow::{Context, Result};
use papillon_expr::{refs, Ctx, Env, Value};
use serde_json::{json, Value as J};

/// Every test case of every expression rule and decision in the application. Database changes are undone.
pub fn run(h: &PHost, app: &str) -> Result<J> {
    let mut rules = vec![];
    let (mut passed, mut total) = (0, 0);
    for id in crate::design::members(h, app)? {
        let Ok(o) = need(h, &id, Level::Viewer) else { continue };
        if !matches!(o.kind.as_str(), "rule" | "decision") { continue }
        let cases = h.c.borrow_mut().query_opt("select data from pp_test where uuid=$1", &[&id])?.map_or(json!({ "cases": [] }), |r| r.get(0));
        let cases = cases["cases"].as_array().cloned().unwrap_or_default();
        if cases.is_empty() { continue }
        let results: Vec<J> = cases.iter().map(|c| {
            let (status, message) = match one(h, &o, c) { Ok(None) => ("pass", String::new()), Ok(Some(m)) => ("fail", m), Err(e) => ("error", format!("{e:#}")) };
            json!({ "name": c["name"], "status": status, "message": message })
        }).collect();
        total += results.len();
        passed += results.iter().filter(|r| r["status"] == "pass").count();
        rules.push(json!({ "uuid": o.uuid, "name": o.name, "kind": o.kind, "cases": results }));
    }
    Ok(json!({ "passed": passed, "total": total, "status": if total == 0 { "empty" } else if passed == total { "passed" } else { "failed" }, "ok": total > 0 && passed == total, "rules": rules }))
}

fn sensitive(v: &Value) -> bool {
    match v {
        Value::Encrypted(_) => true,
        Value::List(l) => l.iter().any(sensitive),
        Value::Map(m) | Value::Typed(_, m) => m.values().any(sensitive),
        _ => false,
    }
}

// Display JSON hides differences between secrets. Compare only scalar secrets
// with expression equality, since "=" broadcasts a scalar over a list.
fn same_output(ctx: &Ctx, a: &Value, b: &Value) -> Result<bool> {
    match (a, b) {
        (Value::List(x), Value::List(y)) => {
            if x.len() != y.len() { return Ok(false) }
            for (left, right) in x.iter().zip(y.iter()) {
                if !same_output(ctx, left, right)? { return Ok(false) }
            }
        }
        (Value::List(_), _) | (_, Value::List(_)) => return Ok(false),
        (Value::Map(x) | Value::Typed(_, x), Value::Map(y) | Value::Typed(_, y)) => {
            if x.len() != y.len() { return Ok(false) }
            for (key, left) in x.iter() {
                let Some(right) = y.get(key) else { return Ok(false) };
                if !same_output(ctx, left, right)? { return Ok(false) }
            }
        }
        (Value::Encrypted(_), _) | (_, Value::Encrypted(_)) => return Ok(ctx.binary("=", a, b)?.truthy()),
        _ => return Ok(a.to_plain_json() == b.to_plain_json()),
    }
    Ok(true)
}

/// None when the case passes, or why it didn't.
fn one(h: &PHost, o: &crate::store::Obj, c: &J) -> Result<Option<String>> {
    let params = o.data["params"].as_array().cloned().unwrap_or_default();
    let inputs = json!(params.iter().filter_map(|p| p["name"].as_str().map(|n| (n.to_string(), json!({ "expr": c["inputs"][n]["expr"].as_str().unwrap_or(""), "type": p["type"] })))).collect::<serde_json::Map<_, _>>());
    let args = given(h, &inputs)?;
    let env = Env::root();
    for (k, v) in &args { env.set("ri", k, v.clone()) }
    let ctx = Ctx::new(h);
    let out = ctx.run(o.data["definition"].as_str().or(o.data["expression"].as_str()).context("This object can't be run")?, &env)?;
    let check = c["assert"]["value"].as_str().unwrap_or("");
    Ok(match c["assert"]["kind"].as_str().unwrap_or("runs") {
        "output" => {
            let want = ctx.run(&refs::to_stored(check, "", &*h.reg)?, &Env::root())?;
            if same_output(&ctx, &want, &out)? { None }
            else if sensitive(&want) || sensitive(&out) { Some("Encrypted Text does not match".into()) }
            else { Some(format!("Expected {}, got {}", want.to_text(), out.to_text())) }
        }
        "expression" => {
            env.set("ri", "output", out);
            let v = ctx.run(&refs::to_stored(&check.replace("test!output", "ri!output"), "", &*h.reg)?, &env)?;
            if v.to_plain_json() == json!(true) { None } else { Some("The check wasn't true".into()) }
        }
        _ => None,
    })
}

/// One suite per application. The rule name groups its cases in CI viewers.
pub fn junit(app: &str, report: &J) -> String {
    use std::fmt::Write;
    let escape = |s: &str| papillon_package::xml::esc_attr(&s.replace(
        |c: char| matches!(c, '\0'..='\x08' | '\x0b' | '\x0c' | '\x0e'..='\x1f' | '\u{fffe}' | '\u{ffff}'), "�"));
    let mut cases = String::new();
    let (mut tests, mut failures, mut errors) = (0, 0, 0);
    for rule in report["rules"].as_array().into_iter().flatten() {
        let class = escape(rule["name"].as_str().unwrap_or_default());
        for case in rule["cases"].as_array().into_iter().flatten() {
            tests += 1;
            let name = escape(case["name"].as_str().unwrap_or_default());
            write!(cases, "  <testcase classname=\"{class}\" name=\"{name}\">").unwrap();
            let tag = match case["status"].as_str() {
                Some("pass") => None,
                Some("fail") => { failures += 1; Some("failure") }
                _ => { errors += 1; Some("error") }
            };
            if let Some(tag) = tag {
                let why = escape(case["message"].as_str().unwrap_or_default());
                write!(cases, "<{tag} message=\"{why}\">{why}</{tag}>").unwrap();
            }
            cases.push_str("</testcase>\n");
        }
    }
    format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<testsuite name=\"{}\" tests=\"{tests}\" failures=\"{failures}\" errors=\"{errors}\">\n{cases}</testsuite>\n", escape(app))
}
