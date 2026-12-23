use super::{cancel_tree, fields, lock_tree, model, resume, with_types};
use crate::host::PHost;
use anyhow::{bail, Context, Result};
use papillon_expr::{value::Fields, Value};
use papillon_process::State;
use serde_json::Value as J;

pub fn can_repair(h: &PHost, uuid: &str) -> bool {
    h.user.admin() || h.reg.get(uuid).is_some_and(|o| o.kind == "processModel" && h.can(&o) >= crate::auth::Level::Admin)
}

fn repair_row(h: &PHost, id: i64) -> Result<postgres::Row> {
    let Some(r) =
        h.c.borrow_mut()
            .query_opt("select model,model_version,state,pvs,xmin::text,status,type_versions from pp_process where id=$1", &[&id])?
    else {
        return crate::http::deny(404, "No such process");
    };
    if !can_repair(h, r.get(0)) {
        return crate::http::deny(403, "Only process model or system administrators can repair this process");
    }
    if !matches!(r.get::<_, &str>(5), "active" | "paused") {
        return crate::http::deny(409, "This process has ended");
    }
    Ok(r)
}

/// The steps that are stopped on an error right after a repair, with their reasons.
pub fn still_stopped(h: &PHost, id: i64) -> Result<J> {
    // It may have run to its end
    let Ok(r) = repair_row(h, id) else { return Ok(serde_json::json!([])) };
    let m = model(h, r.get(0), r.get(1))?;
    let s: State = serde_json::from_value(r.get(2))?;
    Ok(s.tokens.iter().filter(|t| t.state == "error").map(|t| serde_json::json!({"error":t.message,
        "name":m.nodes.iter().find(|n| n.id == t.node).map(|n| &n.name)})).collect())
}

pub fn repair_view(h: &PHost, id: i64) -> Result<J> {
    use serde_json::json;
    let r = repair_row(h, id)?;
    let m = model(h, r.get(0), r.get(1))?;
    let s: State = serde_json::from_value(r.get(2))?;
    let vars = fields(&r.get(3));
    let name = |id: i64| m.nodes.iter().find(|n| n.id == id).map(|n| n.name.clone()).unwrap_or_else(|| id.to_string());
    let paths = |node| {
        m.nodes
            .iter()
            .filter(|n| n.id == node && matches!(n.kind.as_str(), "core.3" | "core.4" | "core.5"))
            .flat_map(|n| n.to.iter().map(|c| json!([c.to, name(c.to)])))
            .collect::<Vec<_>>()
    };
    let mut tokens: Vec<_> = s
        .tokens
        .iter()
        .filter(|t| t.state != "queued")
        .map(|t| json!({"id":t.id,"name":name(t.node),"state":t.state,"error":t.message,"paths":paths(t.node)}))
        .collect();
    for (&node, arrivals) in &s.arrived {
        if !arrivals.is_empty() && !s.tokens.iter().any(|t| t.node == node) {
            tokens.push(json!({"id":format!("join-{node}"),"joinNode":node,"name":name(node),"state":"join","paths":paths(node)}));
        }
    }
    let variables: Vec<_> = m
        .pvs
        .iter()
        .map(|p| json!({"name":p.name,"type":p.ty,"required":p.required,"value":vars.get(&p.name).map(Value::to_plain_json)}))
        .collect();
    let latest = h.reg.get(r.get(0)).filter(|o| o.data["published"] != false).map(|o| o.version);
    Ok(json!({"version":r.get::<_,i32>(1),"latest":latest,"revision":r.get::<_,&str>(4),"tokens":tokens,"variables":variables}))
}

fn checked_value(host: Option<&PHost>, ty: &str, j: &J) -> Result<Value> {
    if j.is_null() {
        return Ok(Value::Null);
    }
    if let Some(item) = ty.strip_suffix("?list").or_else(|| ty.strip_suffix("[]")) {
        return Ok(Value::list(
            j.as_array().context("Enter a JSON list")?.iter().map(|v| checked_value(host, item, v)).collect::<Result<Vec<_>>>()?,
        ));
    }
    // Process XML wraps unqualified data type IDs in the platform namespace.
    let id = ty.strip_prefix("{http://www.appian.com/ae/types/2009}").unwrap_or(ty);
    let fields = if let Some(h) = host {
        use papillon_expr::Host;
        if let Some(uuid) = ty.strip_prefix("{urn:com:appian:recordtype:datatype}") {
            let o = h
                .reg
                .get(uuid)
                .filter(|o| o.kind == "recordType" && h.can(o) >= crate::auth::Level::Viewer)
                .context("Cannot read this record type")?;
            crate::records::Table::shape(&h.reg, &o)?.cols.into_iter().map(|c| (c.name, c.ty)).collect()
        } else if id.starts_with('{') || h.reg.get(id).is_some_and(|o| o.kind == "datatype") {
            h.type_fields(id)
        } else {
            Vec::new()
        }
    } else {
        Vec::new()
    };
    if !fields.is_empty() {
        let mut out = Fields::new();
        for (k, v) in j.as_object().context("Enter a JSON object")? {
            let (_, kind) = fields.iter().find(|(name, _)| name == k).with_context(|| format!("Unknown field {k}"))?;
            out.insert(k.clone(), checked_value(host, kind, v)?);
        }
        let runtime_id = id.strip_prefix("{urn:com:appian:recordtype:datatype}").unwrap_or(id);
        return Ok(Value::Typed(runtime_id.into(), out.into()));
    }
    let kind = crate::records::short(ty).to_ascii_lowercase();
    let valid = match kind.as_str() {
        "integer" | "int" | "long" | "number (integer)" => j.is_i64(),
        "decimal" | "double" | "float" | "number (decimal)" => j.is_number(),
        "boolean" => j.is_boolean(),
        "date" | "datetime" | "timestamp" | "date and time" | "time" | "text" | "string" => j.is_string(),
        "user" | "username" | "group" | "folder" | "collaborationfolder" | "document" | "collaborationdocument" => j.as_str().is_some_and(|s| !s.trim().is_empty()),
        "map" | "dictionary" => j.is_object(),
        "anytype" | "any type" | "variant" => true,
        _ => bail!("Editing {ty} values is unsupported"),
    };
    if !valid {
        bail!("Expected a {ty} value")
    }
    if let (Some(h), Some(name)) = (host, j.as_str()) {
        use papillon_expr::Host;
        match kind.as_str() {
            "user" | "username" => {
                let user = crate::auth::load(&mut h.c.borrow_mut(), name)?.context("Choose an active user")?;
                return Ok(Value::obj("user", user.username));
            }
            "group" if !h.reg.get(name).is_some_and(|g| g.kind == "group") => bail!("Choose an existing group ID"),
            "folder" | "collaborationfolder" if !crate::plugins::visible_folder(h, name)? => bail!("Choose a folder you can read"),
            "document" | "collaborationdocument" => {
                // Check existence as well as access, even for system administrators.
                let exists = h.system("a!doesdocumentexist", &[Value::text(name)]).context("Cannot check documents")??;
                if !exists.truthy() {
                    bail!("Choose a document you can read")
                }
            }
            _ => (),
        }
    }
    // Plain JSON only. Do not accept internal object or function markers.
    fn plain(v: &J) -> bool {
        match v {
            J::Object(o) => o.iter().all(|(k, x)| !k.starts_with('$') && plain(x)),
            J::Array(l) => l.iter().all(plain),
            _ => true,
        }
    }
    if !plain(j) {
        bail!("Use plain JSON without internal markers")
    }
    let value = Value::from_json(j).cast(ty)?;
    if value.is_null() {
        bail!("Expected a {ty} value")
    }
    Ok(value)
}

pub fn repair(h: &PHost, id: i64, j: &J) -> Result<()> {
    lock_tree(h, id)?;
    let r = repair_row(h, id)?;
    if j["revision"].as_str() != Some(r.get(4)) {
        return crate::http::deny(409, "This process changed. Reopen Repair and check its current values");
    }
    let action = j["action"].as_str().context("Choose a repair action")?;
    let token = j["token"].as_i64();
    let join = j["joinNode"].as_i64();
    let edits = j["variables"].as_object().context("Supply the changed variables")?;
    if action == "edit" && edits.is_empty() {
        bail!("Change a variable first")
    }
    let pinned = with_types(h, &r.get(6))?;
    // Users, groups, documents and folders can carry access, so the audit names the ones set
    let granted = std::cell::RefCell::new(serde_json::Map::new());
    resume(h, id, &|e, s, vars| {
        for (key, j) in edits {
            let p = e.model.pvs.iter().find(|p| p.name == *key).context("Unknown process variable")?;
            let v = checked_value(Some(&pinned), &p.ty, j).with_context(|| format!("Invalid {} value for {key}", p.ty))?;
            if p.required && v.is_empty() {
                bail!("{key} is required")
            }
            let mut ids = vec![];
            references(&v, &mut ids, 0);
            if !ids.is_empty() { granted.borrow_mut().insert(key.clone(), serde_json::json!(ids)); }
            vars.insert(key.clone(), v);
        }
        if action != "edit" {
            if let Some(node) = join {
                if token.is_some() {
                    bail!("Choose one waiting step")
                }
                e.repair_join(s, node, action, j["path"].as_i64())?;
                return Ok(true);
            }
            let t = token.context("Choose a waiting step")?;
            if s.tokens.iter().any(|k| k.id == t && k.state == "sub") {
                let children = h.c.borrow_mut().query(
                    "select id,model from pp_process where parent=$1 and parent_token=$2 and status in ('active','paused')",
                    &[&id, &t],
                )?;
                for child in children {
                    if !can_repair(h, child.get(1)) {
                        bail!("Ask an administrator of the waiting subprocess to repair it")
                    }
                    cancel_tree(h, child.get(0))?;
                }
            }
            e.repair(s, t, action, j["path"].as_i64())?;
        }
        Ok(true)
    })?;
    let before: State = serde_json::from_value(r.get(2))?;
    let node = before.tokens.iter().find(|t| Some(t.id) == token).map(|t| t.node).or(join);
    let detail = serde_json::json!({"node":node,"token":token,"path":j["path"].as_i64(),"variables":edits.keys().collect::<Vec<_>>(),"references":granted.into_inner()});
    crate::store::audit(&mut **h.c.borrow_mut(), &h.user.username, &format!("process-{action}"), &id.to_string(), &detail.to_string())
}

/// Users, groups, documents and folders anywhere in a value, including inside maps and lists.
fn references(v: &Value, out: &mut Vec<String>, depth: u32) {
    if depth > 100 || out.len() >= 1000 { return }
    match v {
        Value::Obj(o) => out.push(format!("{} {}", o.kind, o.id)),
        Value::List(l) => for x in l.iter() { references(x, out, depth + 1) },
        Value::Map(m) | Value::Typed(_, m) => for x in m.values() { references(x, out, depth + 1) },
        _ => {}
    }
}

#[test]
fn special_process_edits() {
    use serde_json::json;
    for (ty, kind) in [("User","user"), ("Group","group"), ("CollaborationFolder","folder"), ("Document","document")] {
        let ty = format!("{{http://www.appian.com/ae/types/2009}}{ty}");
        assert_eq!(checked_value(None, &ty, &json!("abc")).unwrap(), Value::obj(kind, "abc"));
        for bad in [json!(" "), json!(42), json!({"$obj":kind,"id":"abc"}), json!(["abc"])] {
            assert!(checked_value(None, &ty, &bad).is_err());
        }
    }
    let docs = checked_value(None, "CollaborationDocument?list", &json!(["a","b"])).unwrap();
    assert_eq!(docs, Value::list(vec![Value::obj("document","a"), Value::obj("document","b")]));
    assert!(checked_value(None, "Document[]", &json!(["a", false])).is_err());
}

#[test]
fn strict_process_edits() {
    use serde_json::json;
    assert!(checked_value(None, "Integer", &json!(2.1)).is_err());
    assert!(checked_value(None, "Boolean", &json!("false")).is_err());
    assert!(checked_value(None, "Integer?list", &json!([1, "2"])).is_err());
    assert!(checked_value(None, "Date", &json!("2025-02-29")).is_err());
    assert!(checked_value(None, "Map", &json!({"x":{"$obj":"document","id":"1"}})).is_err());
    assert_eq!(checked_value(None, "Integer?list", &json!([1, 2])).unwrap().to_json(), json!([1, 2]));
}
