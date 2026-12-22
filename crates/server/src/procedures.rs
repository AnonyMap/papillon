//! Only routines explicitly exposed for this operation in the appdata schema.
//! The host wraps the call in a savepoint so callbacks can recover after an error.
use crate::db::{ident, Conn};
use papillon_expr::{value::Fields, ExprError, Result, Value};
use serde_json::Value as J;

// Preserve the binary representation until validation, including in the browser
// client. PostgreSQL numeric uses groups of four decimal digits, most significant first.
struct BinaryOutput<'a>(&'a [u8]);
impl<'a> postgres::types::FromSql<'a> for BinaryOutput<'a> {
    fn accepts(t: &postgres::types::Type) -> bool {
        matches!(*t, postgres::types::Type::NUMERIC | postgres::types::Type::UUID | postgres::types::Type::REFCURSOR)
    }
    fn from_sql(_: &postgres::types::Type, raw: &'a [u8]) -> std::result::Result<Self, Box<dyn std::error::Error + Sync + Send>> {
        Ok(Self(raw))
    }
}

fn decimal(raw: &[u8]) -> Result<Value> {
    let bad = || ExprError::new("Numeric output is outside the decimal range");
    if raw.len() < 8 { return Err(bad()) }
    let count = u16::from_be_bytes([raw[0], raw[1]]) as usize;
    let weight = i16::from_be_bytes([raw[2], raw[3]]) as i32;
    let mut digits = match u16::from_be_bytes([raw[4], raw[5]]) {
        0 => String::new(), 0x4000 => "-".to_owned(), _ => return Err(bad()),
    };
    if raw.len() != 8 + 2 * count { return Err(bad()) }
    if count == 0 { return Ok(Value::Dec(0.0)) }
    for pair in raw[8..].chunks_exact(2) {
        let n = u16::from_be_bytes([pair[0], pair[1]]);
        if n >= 10000 { return Err(bad()) }
        digits.push_str(&format!("{n:04}"));
    }
    let power = 4 * (weight + 1 - count as i32);
    let value = format!("{digits}e{power}").parse::<f64>().map_err(|_| bad())?;
    if !value.is_finite() || value == 0.0 { return Err(bad()) }
    Ok(Value::Dec(value))
}

pub fn execute(c: &mut Conn, allowed: &str, save: bool, args: &Fields, log: &crate::log::Log) -> Result<Value> {
    let error = |e: postgres::Error| {
        #[cfg(target_arch = "wasm32")]
        let detail = e.as_db_error().map_or("driver error", |db| db.code());
        #[cfg(not(target_arch = "wasm32"))]
        let detail = e.code().map_or("driver error", |code| code.code());
        log.warn(&format!("Stored procedure failed: {detail}"));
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

    // Resolve against the catalog before checking operation permissions. Never interpolate
    // a caller-provided parameter name, value or type into the statement.
    let rows = c.query("select p.prokind::text, p.provolatile::text, p.provariadic <> 0,
        coalesce((select jsonb_agg(jsonb_build_array(p.proargnames[i], coalesce(p.proargmodes[i]::text,'i'), t.typname,
          t.typnamespace = 'pg_catalog'::regnamespace) order by i)
          from unnest(coalesce(p.proallargtypes,p.proargtypes::oid[])) with ordinality a(oid,i)
          join pg_type t on t.oid=a.oid), '[]'::jsonb)
        from pg_proc p where p.pronamespace='appdata'::regnamespace and p.proname=$1", &[&name]).map_err(error)?;
    let mut inputs = Fields::new();
    for input in arg("inputs").items() {
        let key = input.field("name").map(Value::to_text).unwrap_or_default();
        let value = input.field("value").ok_or_else(|| ExprError::new("Missing procedure value"))?;
        // An elapsed time goes in as days, like everywhere else outside expressions
        let value = match value { Value::Interval(_) => Value::Dec(value.num().unwrap_or(0.0)), v => v.clone() };
        if key.is_empty() || inputs.insert(key.to_lowercase(), value).is_some() {
            return Err(ExprError::new("Each procedure input needs a unique name"))
        }
    }
    // Bind all arguments explicitly. A null gives no evidence for choosing
    // a type, and equally good signatures must never depend on catalog order.
    let mut candidates = vec![];
    for row in &rows {
        let signature: J = row.get(3);
        let mut names = std::collections::HashSet::new();
        let mut score = 0;
        let mut valid = true;
        for p in signature.as_array().unwrap() {
            if matches!(p[1].as_str(), Some("o" | "t")) { continue }
            let key = p[0].as_str().unwrap_or("").to_lowercase();
            let Some(value) = inputs.get(&key) else { valid = false; break };
            if !names.insert(key) { valid = false; break }
            let ty = p[2].as_str().unwrap_or("");
            score += match (value, ty) {
                (Value::Int(_), "int8") | (Value::Dec(_), "float8") | (Value::Text(_), "text")
                | (Value::Date(_), "date") | (Value::DateTime(_), "timestamp")
                | (Value::Time(_), "time") | (Value::Bool(_), "bool") => 2,
                (Value::Int(_), "int2"|"int4") | (Value::Dec(_), "float4"|"numeric")
                | (Value::Text(_), "varchar") => 1,
                _ => 0,
            };
        }
        if valid && names.len() == inputs.len() { candidates.push((score, row)); }
    }
    candidates.sort_by_key(|c| c.0);
    let Some((score, routine)) = candidates.pop() else { return Err(ExprError::new("No routine matches these input names")) };
    if candidates.last().is_some_and(|c| c.0 == score) { return Err(ExprError::new("Ambiguous procedure inputs")) }
    let kind: String = routine.get(0);
    let procedure = kind == "p";
    if !matches!(kind.as_str(), "p" | "f") || routine.get::<_, bool>(2)
        || (!save && (procedure || routine.get::<_, String>(1) == "v")) {
        return Err(ExprError::new("Queries require a stable or immutable function. Variadic routines are unsupported"))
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
        let cursor = procedure && mode == "o" && ty == "refcursor";
        if p[3] != true || !cursor && !matches!(ty, "int2"|"int4"|"int8"|"float4"|"float8"|"numeric"|"bool"|"text"|"varchar"|"date"|"time"|"timestamp"|"uuid") {
            return Err(ExprError::new("Unsupported procedure parameter type"))
        }
        if procedure && matches!(mode, "o" | "b") {
            if key.is_empty() || outputs.iter().any(|(name, _): &(&str, &str)| name.eq_ignore_ascii_case(key)) {
                return Err(ExprError::new("Procedure outputs need unique names"))
            }
            outputs.push((key, ty))
        }
        if mode == "o" { params.push(format!("null::pg_catalog.{ty}")); continue }
        let v = inputs.shift_remove(&key.to_lowercase()).ok_or_else(|| ExprError::new(format!("Missing procedure input {key}")))?;
        values.push((!v.is_null()).then(|| match v {
            Value::Bool(b) => b.to_string(), Value::Date(d) => d.to_string(),
            Value::DateTime(d) => d.to_string(), Value::Time(t) => t.to_string(), _ => v.to_text(),
        }));
        params.push(format!("${}::text::pg_catalog.{ty}", values.len()));
    }
    if !inputs.is_empty() { return Err(ExprError::new("Unexpected procedure input")) }
    let args: Vec<&(dyn postgres::types::ToSql + Sync)> = values.iter().map(|a| a as _).collect();
    let call = format!("appdata.{}({})", ident(&name), params.join(","));
    let old: String = c.query_one("select current_setting('statement_timeout')", &[]).map_err(error)?.get(0);
    let set = "select set_config('statement_timeout',$1,true)";
    // Host::step wraps this entire call in a savepoint. On any error
    // ROLLBACK TO closes its portals and undoes SET LOCAL, even after
    // a database error when CLOSE and set_config cannot run.
    // Preserve a stricter timeout set by the operator.
    c.query_one("select set_config('statement_timeout', least(nullif(setting::int,0),$1)::text,true)
        from pg_settings where name='statement_timeout'", &[&((timeout * 1000) as i32)]).map_err(error)?;
    let mut out = Fields::new();
    let mut sets = vec![];
    if procedure {
        // Even a procedure without OUT parameters can open portals.
        let portals = "select name from pg_catalog.pg_cursors";
        let mut keep = std::collections::HashSet::new();
        for row in c.query(portals, &[]).map_err(error)? {
            keep.insert(row.get::<_, String>(0));
        }
        let mut remaining = 10000usize;
        let mut bytes = 8 * 1024 * 1024usize;
        let result = c.query(&format!("call {call}"), &args).map_err(error)?;
        let mut cursors = vec![None; outputs.len()];
        if let Some(row) = result.first() {
            for (i, (_, ty)) in outputs.iter().enumerate() {
                if *ty != "refcursor" { continue }
                if let Some(raw) = row.try_get::<_,Option<BinaryOutput>>(i).map_err(error)? {
                    let cursor = std::str::from_utf8(raw.0).map_err(|_| ExprError::new("Invalid cursor name"))?;
                    if !keep.insert(cursor.to_owned()) { return Err(ExprError::new("Expected a new cursor from this procedure")) }
                    cursors[i] = Some(cursor_name(cursor)?);
                }
            }
        }
        // Drop unreturned portals before fetching any rows. Never touch the caller's.
        for row in c.query(portals, &[]).map_err(error)? {
            let cursor: String = row.get(0);
            if !keep.contains(&cursor) {
                c.batch_execute(&format!("close {}", cursor_name(&cursor)?)).map_err(error)?;
            }
        }
        if let Some(row) = result.first() {
            for (i, (key, ty)) in outputs.into_iter().enumerate() {
                if ty == "refcursor" {
                    let mut data = vec![];
                    if let Some(name) = &cursors[i] {
                        // A later row may be huge or raise an error. Check the budget
                        // before asking PostgreSQL to evaluate another one.
                        let fetch = format!("fetch next from {name}");
                        #[cfg(not(target_arch = "wasm32"))]
                        let fetch = c.prepare(&fetch).map_err(error)?;
                        while let Some(row) = c.query_opt(&fetch, &[]).map_err(error)? {
                            remaining = remaining.checked_sub(1).ok_or_else(|| ExprError::new("Cursor returned more than 10000 rows"))?;
                            let mut fields = Fields::new();
                            for (i, column) in row.columns().iter().enumerate() {
                                #[cfg(not(target_arch = "wasm32"))]
                                let (key, ty) = (column.name(), column.type_().name());
                                #[cfg(target_arch = "wasm32")]
                                let (key, ty) = (column.0.as_str(), column.1.name());
                                if fields.keys().any(|k| k.eq_ignore_ascii_case(key)) {
                                    return Err(ExprError::new("Cursor columns need distinct names"))
                                }
                                fields.insert(key.into(), output(&row, i, ty)?);
                            }
                            let item = Value::map(fields);
                            let size = item.to_json().to_string().len();
                            bytes = bytes.checked_sub(size).ok_or_else(|| ExprError::new("Cursor results exceed 8 MiB"))?;
                            data.push(item);
                        }
                        c.batch_execute(&format!("close {name}")).map_err(error)?;
                    }
                    sets.push(Value::list(data));
                } else {
                    out.insert(key.into(), output(row, i, ty)?);
                }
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

// FETCH and CLOSE use SQL identifiers. PostgreSQL truncates them at 63
// bytes, which could redirect the operation to an unrelated portal.
fn cursor_name(cursor: &str) -> Result<String> {
    if cursor.is_empty() || cursor.len() > 63 { return Err(ExprError::new("Expected a new cursor from this procedure")) }
    Ok(ident(cursor))
}

#[test]
fn quoted_cursor_names() {
    assert_eq!(cursor_name("a\"b").unwrap(), "\"a\"\"b\"");
    assert!(cursor_name(&"a".repeat(63)).is_ok());
    assert!(cursor_name(&"é".repeat(32)).is_err());
    assert!(cursor_name("").is_err());
}

fn output(row: &postgres::Row, i: usize, ty: &str) -> Result<Value> {
    // PostgreSQL dates can be outside the range of chrono.
    macro_rules! output {
        ($t:ty) => {
            row.try_get::<_, Option<$t>>(i).map_err(|_| ExprError::new("Unsupported procedure output value"))?
        };
    }
    let value = match ty {
        "numeric" => output!(BinaryOutput).map(|v| decimal(v.0)).transpose()?,
        "uuid" => output!(BinaryOutput).map(|v| uuid::Uuid::from_slice(v.0)
            .map(|id| Value::text(id.to_string())).map_err(|_| ExprError::new("Invalid UUID output"))).transpose()?,
        "int2" => output!(i16).map(|x| Value::Int(x.into())),
        "float4" => output!(f32).map(|x| Value::Dec(x.into())),
        "float8" => output!(f64).map(Value::Dec),
        "date" => output!(chrono::NaiveDate).map(Value::Date),
        "time" => output!(chrono::NaiveTime).map(Value::Time),
        "timestamp" => output!(chrono::NaiveDateTime).map(Value::DateTime),
        "int4" => output!(i32).map(|x| Value::Int(x.into())),
        "int8" => output!(i64).map(Value::Int),
        "bool" => output!(bool).map(Value::Bool),
        "text" | "varchar" => output!(String).map(Value::text),
        _ => return Err(ExprError::new("Unsupported procedure output type")),
    };
    Ok(value.unwrap_or(Value::Null))
}
