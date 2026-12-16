//! Only routines explicitly exposed for this operation in the appdata schema.
//! The host wraps the call in a savepoint so callbacks can recover after an error.
use crate::db::{ident, Conn};
use papillon_expr::{value::Fields, ExprError, Result, Value};
use serde_json::Value as J;

pub fn execute(c: &mut Conn, allowed: &str, save: bool, args: &Fields, log: &crate::log::Log) -> Result<Value> {
    let error = |e: postgres::Error| {
        let detail = e.as_db_error().map_or_else(|| e.to_string(), |db| db.message().to_owned());
        log.warn(&format!("Stored procedure failed: {detail:?}"));
        ExprError::new("Stored procedure execution failed")
    };
    let arg = |k: &str| args.get(k).unwrap_or(&Value::Null);
    let name = arg("procedureName").to_text();
    if !matches!(arg("dataSource").to_text().as_str(), "jdbc/Papillon" | "appdata")
        || name.is_empty() || name.len() > 63 || !name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        || !allowed.split(',').any(|s| s.trim() == name) {
        return Err(ExprError::new("This routine is not enabled for this data source and operation"))
    }
    if arg("autoCommit").truthy() { return Err(ExprError::new("Stored procedures participate in the screen transaction")) }
    let timeout = if arg("timeout").is_null() { 30 } else { arg("timeout").int().unwrap_or(0) };
    if !(1..=30).contains(&timeout) { return Err(ExprError::new("Use a timeout from 1 to 30 seconds")) }

    // Reject overloads, variadics and unsupported argument types. Never interpolate
    // a caller-provided parameter name, value or type into the statement.
    let rows = c.query("select p.prokind::text, p.provolatile::text, p.provariadic <> 0,
        coalesce((select jsonb_agg(jsonb_build_array(p.proargnames[i], coalesce(p.proargmodes[i]::text,'i'), t.typname,
          t.typnamespace = 'pg_catalog'::regnamespace) order by i)
          from unnest(coalesce(p.proallargtypes,p.proargtypes::oid[])) with ordinality a(oid,i)
          join pg_type t on t.oid=a.oid), '[]'::jsonb)
        from pg_proc p where p.pronamespace='appdata'::regnamespace and p.proname=$1", &[&name]).map_err(error)?;
    let [routine] = rows.as_slice() else { return Err(ExprError::new("Choose a single non-overloaded routine")) };
    let kind: String = routine.get(0);
    let procedure = kind == "p";
    if !matches!(kind.as_str(), "p" | "f") || routine.get::<_, bool>(2)
        || (!save && (procedure || routine.get::<_, String>(1) == "v")) {
        return Err(ExprError::new("Queries require a stable or immutable function. Variadic routines are unsupported"))
    }
    let mut inputs = Fields::new();
    for input in arg("inputs").items() {
        let key = input.field("name").map(Value::to_text).unwrap_or_default();
        let value = input.field("value").ok_or_else(|| ExprError::new("Missing procedure value"))?;
        if key.is_empty() || inputs.insert(key.to_lowercase(), value.clone()).is_some() {
            return Err(ExprError::new("Each procedure input needs a unique name"))
        }
    }
    let mut values = Vec::new();
    let mut params = Vec::new();
    let mut outputs = Vec::new();
    let signature: J = routine.get(3);
    for p in signature.as_array().unwrap() {
        let key = p[0].as_str().unwrap_or("");
        let mode = p[1].as_str().unwrap_or("");
        if !procedure && matches!(mode, "t" | "o") { continue }
        let ty = p[2].as_str().unwrap_or("");
        if p[3] != true || !matches!(ty, "int2"|"int4"|"int8"|"float4"|"float8"|"numeric"|"bool"|"text"|"varchar"|"date"|"timestamp"|"uuid") {
            return Err(ExprError::new("Unsupported procedure parameter type"))
        }
        if procedure && matches!(mode, "o" | "b") {
            if !matches!(ty, "int4" | "int8" | "bool" | "text" | "varchar") {
                return Err(ExprError::new("Unsupported procedure output type"))
            }
            outputs.push((key, ty))
        }
        if mode == "o" { params.push(format!("null::pg_catalog.{ty}")); continue }
        let v = inputs.shift_remove(&key.to_lowercase()).ok_or_else(|| ExprError::new(format!("Missing procedure input {key}")))?;
        values.push((!v.is_null()).then(|| match v {
            Value::Bool(b) => b.to_string(), Value::Date(d) => d.to_string(),
            Value::DateTime(d) => d.to_string(), _ => v.to_text(),
        }));
        params.push(format!("${}::text::pg_catalog.{ty}", values.len()));
    }
    if !inputs.is_empty() { return Err(ExprError::new("Unexpected procedure input")) }
    let args: Vec<&(dyn postgres::types::ToSql + Sync)> = values.iter().map(|a| a as _).collect();
    let call = format!("appdata.{}({})", ident(&name), params.join(","));
    let old: String = c.query_one("select current_setting('statement_timeout')", &[]).map_err(error)?.get(0);
    let set = "select set_config('statement_timeout',$1,true)";
    // Preserve a stricter timeout set by the operator.
    c.query_one("select set_config('statement_timeout', least(nullif(setting::int,0),$1)::text,true)
        from pg_settings where name='statement_timeout'", &[&((timeout * 1000) as i32)]).map_err(error)?;
    let mut out = Fields::new();
    let mut sets = vec![];
    if procedure {
        let result = c.query(&format!("call {call}"), &args).map_err(error)?;
        if let Some(row) = result.first() {
            for (i, (key, ty)) in outputs.into_iter().enumerate() {
                let v = match ty {
                    "int4" => row.get::<_,Option<i32>>(i).map(|x| Value::Int(x.into())),
                    "int8" => row.get::<_,Option<i64>>(i).map(Value::Int),
                    "bool" => row.get::<_,Option<bool>>(i).map(Value::Bool),
                    "text" | "varchar" => row.get::<_,Option<String>>(i).map(Value::text),
                    _ => return Err(ExprError::new("Unsupported procedure output type")),
                };
                out.insert(key.into(), v.unwrap_or(Value::Null));
            }
        }
    } else {
        let rows = c.query(&format!("select to_jsonb(r) from (select * from {call} limit 10001) r"), &args).map_err(error)?;
        if rows.len() > 10000 { return Err(ExprError::new("Stored function returned more than 10000 rows")) }
        sets.push(Value::list(rows.iter().map(|r| Value::from_json(&r.get::<_,Option<J>>(0).unwrap_or(J::Null))).collect()));
    }
    c.query_one(set, &[&old]).map_err(error)?;
    Ok(Value::map([("success".into(), Value::Bool(true)), ((if save { "resultSets" } else { "results" }).into(), Value::list(sets)),
        ("parameters".into(), Value::map(out))].into()))
}
