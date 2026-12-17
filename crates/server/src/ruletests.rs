//! Runs an application's rule test cases on the server, the way Run All does in the browser, so a pipeline can run them.
use crate::auth::Level;
use crate::host::PHost;
use crate::studio::{given, need};
use anyhow::{Context, Result};
use papillon_expr::{refs, Ctx, Env};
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
    Ok(json!({ "passed": passed, "total": total, "ok": passed == total, "rules": rules }))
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
            if want.to_plain_json() == out.to_plain_json() { None } else { Some(format!("Expected {}, got {}", want.to_text(), out.to_text())) }
        }
        "expression" => {
            env.set("ri", "output", out);
            let v = ctx.run(&refs::to_stored(&check.replace("test!output", "ri!output"), "", &*h.reg)?, &env)?;
            if v.to_plain_json() == json!(true) { None } else { Some("The check wasn't true".into()) }
        }
        _ => None,
    })
}
