//! Only routines explicitly exposed for this operation in the appdata schema.
//! The host wraps the call in a savepoint so callbacks can recover after an error.
use crate::db::{ident, Conn};
use papillon_expr::{value::Fields, ExprError, Result, Value};
use postgres::types::{FromSql, Kind, Type};
use serde_json::Value as J;
use std::collections::HashSet;

// PostgreSQL numeric uses groups of four decimal digits, most significant first.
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

fn supported(ty: &str) -> bool {
    matches!(ty.strip_prefix('_').unwrap_or(ty), "int2"|"int4"|"int8"|"float4"|"float8"|"numeric"|"bool"|
        "text"|"varchar"|"date"|"time"|"timetz"|"timestamp"|"timestamptz"|"uuid"|"json"|"jsonb")
}

fn preference(value: &Value, ty: &str) -> i32 {
    if let (Value::List(items), Some(element)) = (value, ty.strip_prefix('_')) {
        // Count an array as one argument. Empty and all-null lists give no element type.
        fn best(items: &[Value], element: &str, depth: usize) -> Option<i32> {
            items.iter().filter(|v| !v.is_null()).filter_map(|v| match v {
                Value::List(xs) if depth < 6 && !matches!(element, "json"|"jsonb") => best(xs, element, depth+1),
                _ => Some(preference(v, element)),
            }).min()
        }
        return best(items, element, 1).unwrap_or(0) + 1
    }
    match (value, ty) {
        (Value::Int(_), "int8") | (Value::Dec(_), "float8") | (Value::Text(_), "text")
        | (Value::Date(_), "date") | (Value::DateTime(_), "timestamp")
        | (Value::Time(_), "time") | (Value::Bool(_), "bool")
        | (Value::Map(_) | Value::Typed(..), "json"|"jsonb") => 2,
        (Value::Int(_), "int2"|"int4") | (Value::Dec(_), "float4"|"numeric")
        | (Value::DateTime(_), "timestamptz") | (Value::Time(_), "timetz")
        | (Value::Text(_), "varchar") | (Value::List(_), "json"|"jsonb") => 1,
        _ => 0,
    }
}

// Catalog types only. In particular a user type named like a built-in
// must never inherit its binary decoder.
fn usable(ty: &Type, depth: usize) -> bool {
    if depth > 12 { return false }
    match ty.kind() {
        Kind::Array(element) => ty.name().starts_with('_') && usable(element, depth+1),
        Kind::Composite(fields) if ty.schema() == "appdata" => {
            let mut names = HashSet::new();
            fields.iter().all(|f| names.insert(f.name().to_ascii_lowercase()) && usable(f.type_(), depth+1))
        }
        _ => Type::from_oid(ty.oid()).is_some() && supported(ty.name()),
    }
}

// Bind one text parameter. Quote each value at its own level of the
// PostgreSQL array or record literal, including empty strings and "NULL".
fn quoted(s: String) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

fn input(key: &str, ty: &Type, v: &Value) -> Result<Option<String>> {
    if v.is_null() { return Ok(None) }
    match ty.kind() {
        Kind::Array(element) => return array(key, element, v, 0).map(Some),
        Kind::Composite(fields) => {
            let bad = || ExprError::new(format!("Expected a map with matching fields for {key}"));
            let map = v.fields().ok_or_else(bad)?;
            let mut seen = HashSet::new();
            for name in map.keys() {
                if !seen.insert(name.to_ascii_lowercase()) || !fields.iter().any(|f| f.name().eq_ignore_ascii_case(name)) {
                    return Err(bad())
                }
            }
            let mut values = vec![];
            for f in fields {
                let item = v.field(f.name()).unwrap_or(&Value::Null);
                values.push(input(key, f.type_(), item)?.map(quoted).unwrap_or_default());
            }
            return Ok(Some(format!("({})", values.join(","))))
        }
        _ => {}
    }
    let ty = ty.name();
    let text = match (v, ty) {
        (Value::Text(s), "json"|"jsonb") => s.to_string(),
        (_, "json"|"jsonb") => v.to_plain_json().to_string(),
        (Value::List(_) | Value::Map(_) | Value::Typed(..), _) =>
            return Err(ExprError::new(format!("Expected a single {ty} value for {key}"))),
        (Value::Bool(b), _) => b.to_string(),
        (Value::Date(d), _) => d.to_string(),
        (Value::DateTime(d), "timestamptz") => format!("{d}+00"),
        (Value::Time(t), "timetz") => format!("{t}+00"),
        (Value::DateTime(d), _) => d.to_string(),
        (Value::Time(t), _) => t.to_string(),
        (Value::Dec(d), _) => d.to_string(),
        (Value::Interval(_), _) => v.num().unwrap_or(0.0).to_string(),
        _ => v.to_text(),
    };
    if text.contains('\0') { return Err(ExprError::new(format!("Invalid text for {key}"))) }
    Ok(Some(text))
}

fn array(key: &str, element: &Type, v: &Value, depth: usize) -> Result<String> {
    let bad = || ExprError::new(format!("Expected a rectangular list for {key}"));
    let Value::List(items) = v else { return Err(bad()) };
    if depth >= 6 || depth > 0 && items.is_empty() { return Err(bad()) }
    let mut parts = vec![];
    for item in items.iter() {
        // Preserve lists used as individual JSON documents in json[].
        if matches!(item, Value::List(_)) && !matches!(*element, Type::JSON | Type::JSONB) {
            parts.push(array(key, element, item, depth+1)?);
        } else {
            parts.push(input(key, element, item)?.map(quoted).unwrap_or_else(|| "NULL".into()));
        }
    }
    // PostgreSQL checks equal dimensions in the preflight cast.
    Ok(format!("{{{}}}",parts.join(",")))
}

fn sqlstate(e: &postgres::Error) -> &str {
    #[cfg(target_arch = "wasm32")]
    return e.as_db_error().map_or("driver error", |db| db.code());
    #[cfg(not(target_arch = "wasm32"))]
    return e.code().map_or("driver error", |code| code.code());
}

pub fn execute(c: &mut Conn, allowed: &str, save: bool, args: &Fields, log: &crate::log::Log) -> Result<Value> {
    let error = |e: postgres::Error| {
        log.warn(&format!("Stored procedure failed: {}", sqlstate(&e)));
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

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(timeout as u64);
    // Resolve against the catalog before checking operation permissions. Never interpolate
    // a caller-provided parameter name, value or type into the statement.
    let rows = c.query("select p.prokind::text, p.provolatile::text, p.provariadic <> 0,
        coalesce((select jsonb_agg(jsonb_build_array(p.proargnames[i], coalesce(p.proargmodes[i]::text,'i'), t.typname,
          t.typnamespace = 'pg_catalog'::regnamespace, t.oid::bigint,
          t.typnamespace = 'appdata'::regnamespace and (t.typtype='c' or e.typtype='c')) order by i)
          from unnest(coalesce(p.proallargtypes,p.proargtypes::oid[])) with ordinality a(oid,i)
          join pg_type t on t.oid=a.oid left join pg_type e on e.oid=t.typelem), '[]'::jsonb),
        case when r.typnamespace='pg_catalog'::regnamespace then r.typname::text end,
        r.typnamespace='appdata'::regnamespace and exists(select 1 from pg_type e where e.oid=r.typelem and e.typtype='c'),
        case when r.typtype='c' and r.typnamespace='appdata'::regnamespace then
          (select jsonb_agg(a.atttypid='pg_catalog.refcursor'::regtype) from pg_attribute a
            where a.attrelid=r.typrelid and a.attnum>0 and not a.attisdropped) end
        from pg_proc p join pg_type r on r.oid=p.prorettype where p.pronamespace='appdata'::regnamespace and p.proname=$1", &[&name]).map_err(error)?;
    let mut inputs = Fields::new();
    for input in arg("inputs").items() {
        let key = input.field("name").map(Value::to_text).unwrap_or_default();
        let value = input.field("value").ok_or_else(|| ExprError::new(format!("Missing value for procedure input {key}")))?;
        // An elapsed time goes in as days, like everywhere else outside expressions
        let value = match value { Value::Interval(_) => Value::Dec(value.num().unwrap_or(0.0)), v => v.clone() };
        if key.is_empty() { return Err(ExprError::new("Each procedure input needs a name")) }
        if inputs.insert(key.to_lowercase(), value).is_some() {
            return Err(ExprError::new(format!("Repeated procedure input {key}")))
        }
    }
    // Bind all arguments explicitly. A null gives no evidence for choosing
    // a type, and equally good signatures must never depend on catalog order.
    let mut candidates = vec![];
    for row in &rows {
        let signature: J = row.get(3);
        let mut names = HashSet::new();
        let mut score = 0;
        let mut valid = true;
        for p in signature.as_array().unwrap() {
            if matches!(p[1].as_str(), Some("o" | "t")) { continue }
            let key = p[0].as_str().unwrap_or("").to_lowercase();
            let Some(value) = inputs.get(&key) else {
                if rows.len() == 1 && !key.is_empty() { return Err(ExprError::new(format!("Missing procedure input {key}"))) }
                valid = false;
                break
            };
            if !names.insert(key) { valid = false; break }
            let ty = p[2].as_str().unwrap_or("");
            score += preference(value, ty);
        }
        if valid && names.len() == inputs.len() { candidates.push((score, row)); }
        else if valid && rows.len() == 1 {
            if let Some(key) = inputs.keys().find(|k| !names.contains(*k)) {
                return Err(ExprError::new(format!("Unexpected procedure input {key}")))
            }
        }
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
    let signature: J = routine.get(3);
    let result_type: Option<String> = routine.get(4);
    let outputs: Vec<_> = signature.as_array().unwrap().iter()
        .filter(|p| matches!(p[1].as_str(), Some("o"|"b"|"t"))).collect();
    // OUT/TABLE columns live in pg_proc. A named composite result
    // expands into columns too, even when the function returns no rows.
    let composite: Option<J> = routine.get(6);
    let mut kinds: Vec<bool> = outputs.iter().map(|p| p[3] == true && p[2] == "refcursor").collect();
    if kinds.is_empty() {
        if let Some(J::Array(columns)) = &composite { kinds.extend(columns.iter().map(|c| c == true)); }
    }
    let cursor_function = !procedure && (result_type.as_deref() == Some("refcursor") || kinds.contains(&true));
    let mixed = cursor_function && kinds.contains(&false);
    let typed = if outputs.is_empty() { result_type.as_deref().is_some_and(supported) || routine.get::<_,bool>(5) }
        else { outputs.iter().all(|p| p[3] == true && p[2].as_str().is_some_and(supported) || p[5] == true) };
    // The driver remembers the shape of a composite type, which someone may have altered since
    #[cfg(not(target_arch = "wasm32"))]
    if composite.is_some() || routine.get::<_, bool>(5) || signature.as_array().into_iter().flatten().any(|p| p[5] == true) { c.clear_type_cache() }
    let mut output_names = HashSet::new();
    for p in signature.as_array().unwrap() {
        let key = p[0].as_str().unwrap_or("");
        let mode = p[1].as_str().unwrap_or("");
        if !procedure && matches!(mode, "t" | "o") { continue }
        let ty = p[2].as_str().unwrap_or("");
        let cursor = p[3] == true && matches!(mode, "o"|"b") && ty == "refcursor";
        let unsupported = || ExprError::new(format!("Unsupported type for procedure parameter {key}"));
        let oid = p[4].as_u64().ok_or_else(unsupported)? as u32;
        let (sql_type, datatype) = if p[3] == true {
            (format!("pg_catalog.{}", ident(ty)), Type::from_oid(oid).ok_or_else(unsupported)?)
        } else {
            #[cfg(target_arch = "wasm32")]
            return Err(unsupported());
            #[cfg(not(target_arch = "wasm32"))]
            {
                if p[5] != true { return Err(unsupported()) }
                let sql = format!("appdata.{}", ident(ty));
                let stmt = c.prepare(&format!("select null::{sql}")).map_err(error)?;
                let dt = stmt.columns()[0].type_().clone();
                if dt.oid() != oid { return Err(unsupported()) }
                (sql, dt)
            }
        };
        if !cursor && !usable(&datatype, 0) { return Err(unsupported()) }
        if procedure && matches!(mode, "o" | "b") {
            if key.is_empty() || !output_names.insert(key.to_ascii_lowercase()) {
                return Err(ExprError::new("Procedure outputs need unique names"))
            }
        }
        if mode == "o" { params.push(format!("null::{sql_type}")); continue }
        let v = inputs.shift_remove(&key.to_lowercase()).ok_or_else(|| ExprError::new(format!("Missing procedure input {key}")))?;
        if cursor && !matches!(v, Value::Null | Value::Text(_)) {
            return Err(ExprError::new(format!("Use null or a new cursor name for {key}")))
        }
        let value = input(key, &datatype, &v)?;
        params.push(format!("${}::text::{sql_type}", values.len() + 1));
        values.push((key, sql_type, datatype, value));
    }
    let call = format!("appdata.{}({})", ident(&name), params.join(","));
    let old: String = c.query_one("select current_setting('statement_timeout')", &[]).map_err(error)?.get(0);
    let set = "select set_config('statement_timeout',$1,true)";
    // Host::step wraps this entire call in a savepoint. On any error
    // ROLLBACK TO closes its portals and undoes SET LOCAL, even after
    // a database error when CLOSE and set_config cannot run.
    // Preserve a stricter timeout set by the operator.
    c.query_one("select set_config('statement_timeout', least(nullif(setting::int,0),$1)::text,true)
        from pg_settings where name='statement_timeout'", &[&((timeout * 1000) as i32)]).map_err(error)?;
    // Check casts before calling the routine. A bad argument can then be named
    // without exposing database errors or mistaking an error inside the routine for one.
    let mut args = vec![];
    for (key, ty, datatype, value) in &values {
        if value.is_some() && !matches!(*datatype, Type::TEXT | Type::VARCHAR | Type::REFCURSOR) {
            c.query_one(&format!("select $1::text::{ty} is null"), &[value]).map_err(|e| {
                if !sqlstate(&e).starts_with("22") { return error(e) }
                error(e);
                ExprError::new(format!("Invalid value for procedure input {key}"))
            })?;
        }
        args.push(value as &(dyn postgres::types::ToSql + Sync));
    }

    let mut keep = HashSet::new();
    if procedure || cursor_function {
        // Even a procedure without OUT parameters can open portals.
        for row in c.query(PORTALS, &[]).map_err(error)? {
            keep.insert(row.get::<_, String>(0));
        }
        let mut requested = HashSet::new();
        for (key, _, datatype, value) in &values {
            if let (&Type::REFCURSOR, Some(name)) = (datatype, value) {
                check_cursor_name(key, name)?;
                if keep.contains(name) || !requested.insert(name) {
                    return Err(ExprError::new(format!("Choose a new cursor name for {key}")))
                }
            }
        }
    }
    // A composite holding a type outside the supported list, such as an enum, keeps the JSON conversion
    #[cfg(not(target_arch = "wasm32"))]
    let typed = typed && (procedure || cursor_function || !(routine.get::<_, bool>(5) || outputs.iter().any(|p| p[5] == true))
        || c.prepare(&format!("select * from {call}")).map_err(error)?.columns().iter().all(|col| usable(col.type_(), 0)));
    let sql = if procedure { format!("call {call}") }
        else if cursor_function || typed { format!("select * from {call} limit 10001") }
        else { format!("select to_jsonb(r) from (select * from {call} limit 10001) r") };
    let mut out = Fields::new();
    let mut data = vec![];
    let mut bytes = RESULT_BYTES;
    let mut cursors = vec![];
    let mut count = 0;
    let mut push = |row: &postgres::Row| -> Result<()> {
        count += 1;
        if count > 10000 { return Err(ExprError::new("Stored function returned more than 10000 rows")) }
        let item = if procedure || cursor_function {
            let mut fields = Fields::new();
            for (i, (key, ty)) in columns(row).enumerate() {
                if *ty == Type::REFCURSOR {
                    let cursor = match output(row, i, key)? {
                        Value::Null => None,
                        Value::Text(name) if keep.insert(name.to_string()) => {
                            check_cursor_name(key, &name)?;
                            Some(name.to_string())
                        }
                        _ => return Err(ExprError::new(format!("Expected a new cursor for {key}"))),
                    };
                    cursors.push((key.to_owned(), cursor));
                } else {
                    if fields.keys().any(|k| k.eq_ignore_ascii_case(key)) {
                        return Err(ExprError::new(format!("Duplicate result column {key}")))
                    }
                    fields.insert(key.into(), output(row, i, key)?);
                }
            }
            if procedure { out = fields; return Ok(()) }
            if !mixed { return Ok(()) }
            Value::map(fields)
        } else if typed { row_value(row)? } else {
            // Preserve JSON conversion for other PostgreSQL types.
            Value::from_json(&row.get::<_,Option<J>>(0).unwrap_or(J::Null))
        };
        charge(&mut bytes, &item, "Stored function")?;
        data.push(item);
        Ok(())
    };
    #[cfg(not(target_arch = "wasm32"))]
    {
        use postgres::fallible_iterator::FallibleIterator;
        let mut rows = c.query_raw(&sql, args).map_err(error)?;
        while let Some(row) = rows.next().map_err(error)? { push(&row)? }
    }
    #[cfg(target_arch = "wasm32")]
    for row in c.query(&sql, &args).map_err(error)? { push(&row)? }
    // The ordinary result keeps its usual position even for zero rows.
    // Cursor-only functions still start with the first cursor.
    let remaining = 10000 - data.len();
    let mut sets = vec![];
    if !procedure && (!cursor_function || mixed) { sets.push(Value::list(data)); }
    if procedure || cursor_function {
        sets.extend(read_cursors(c, cursors, keep, remaining, bytes, deadline, error)?);
    }
    c.query_one(set, &[&old]).map_err(error)?;
    Ok(Value::map([("success".into(), Value::Bool(true)), ((if save { "resultSets" } else { "results" }).into(), Value::list(sets)),
        ("parameters".into(), Value::map(out))].into()))
}

const RESULT_BYTES: usize = 8 << 20;

fn charge(bytes: &mut usize, item: &Value, source: &str) -> Result<()> {
    *bytes = bytes.checked_sub(item.to_json().to_string().len())
        .ok_or_else(|| ExprError::new(format!("{source} results exceed 8 MiB")))?;
    Ok(())
}

#[test]
fn result_budget_counts_encoded_bytes_across_rows() {
    let row = Value::from_json(&serde_json::json!("é"));
    let mut bytes = 8;
    charge(&mut bytes, &row, "Stored function").unwrap();
    charge(&mut bytes, &row, "Stored function").unwrap();
    assert_eq!(bytes, 0);
    assert!(charge(&mut bytes, &row, "Stored function").is_err());
}

const PORTALS: &str = "select name from pg_catalog.pg_cursors";

fn read_cursors(c: &mut Conn, cursors: Vec<(String,Option<String>)>, keep: HashSet<String>,
    mut remaining: usize, mut bytes: usize, deadline: std::time::Instant,
    error: impl Fn(postgres::Error) -> ExprError + Copy) -> Result<Vec<Value>> {
    let mut sets = vec![];
    // Drop unreturned portals before fetching any rows. Never touch the caller's.
    let mut open = HashSet::new();
    for row in c.query(PORTALS, &[]).map_err(error)? {
        let cursor: String = row.get(0);
        if !keep.contains(&cursor) {
            check_cursor_name("unreturned cursor", &cursor)?;
            c.batch_execute(&format!("close {}", ident(&cursor))).map_err(error)?;
        } else {
            open.insert(cursor);
        }
    }
    for (key, cursor) in cursors {
        let mut data = vec![];
        if let Some(name) = cursor {
            if !open.contains(&name) { return Err(ExprError::new(format!("No open cursor for {key}"))) }
            // A later row may be huge or raise an error. Check the budget
            // before asking PostgreSQL to evaluate another one.
            let name = ident(&name);
            let fetch = format!("fetch next from {name}");
            #[cfg(not(target_arch = "wasm32"))]
            let fetch = c.prepare(&fetch).map_err(error)?;
            while let Some(row) = c.query_opt(&fetch, &[]).map_err(error)? {
                // PostgreSQL's limit starts again with every fetch
                if std::time::Instant::now() > deadline { return Err(ExprError::new("The cursors took longer than the timeout to read")) }
                remaining = remaining.checked_sub(1).ok_or_else(|| ExprError::new("Cursor returned more than 10000 rows"))?;
                let item = row_value(&row)?;
                charge(&mut bytes, &item, "Cursor")?;
                data.push(item);
            }
            c.batch_execute(&format!("close {name}")).map_err(error)?;
        }
        sets.push(Value::list(data));
    }
    Ok(sets)
}

// FETCH and CLOSE use SQL identifiers. PostgreSQL truncates them at 63
// bytes, which could redirect the operation to an unrelated portal.
fn check_cursor_name(key: &str, cursor: &str) -> Result<()> {
    if cursor.is_empty() || cursor.len() > 63 { return Err(ExprError::new(format!("Use a cursor name of 1 to 63 bytes for {key}"))) }
    Ok(())
}

#[test]
fn quoted_cursor_names() {
    assert_eq!(ident("a\"b"), "\"a\"\"b\"");
    assert!(check_cursor_name("items", &"a".repeat(63)).is_ok());
    assert!(check_cursor_name("items", &"é".repeat(32)).is_err());
    assert!(check_cursor_name("items", "").is_err());
}

fn columns(row: &postgres::Row) -> impl Iterator<Item = (&str, &Type)> {
    #[cfg(not(target_arch = "wasm32"))]
    return row.columns().iter().map(|c| (c.name(), c.type_()));
    #[cfg(target_arch = "wasm32")]
    return row.columns().iter().map(|c| (c.0.as_str(), &c.1));
}

fn row_value(row: &postgres::Row) -> Result<Value> {
    let mut fields = Fields::new();
    for (i, (key, _)) in columns(row).enumerate() {
        if fields.keys().any(|k| k.eq_ignore_ascii_case(key)) {
            return Err(ExprError::new(format!("Duplicate result column {key}")))
        }
        fields.insert(key.into(), output(row, i, key)?);
    }
    Ok(Value::map(fields))
}

// Use the same conversion for individual columns and nullable array elements.
// Both the native driver and the browser client use postgres-types.
struct Scalar(Value);
impl<'a> FromSql<'a> for Scalar {
    fn accepts(ty: &Type) -> bool {
        *ty == Type::REFCURSOR || usable(ty, 0)
    }
    fn from_sql(ty: &Type, raw: &'a [u8]) -> std::result::Result<Self, Box<dyn std::error::Error + Sync + Send>> {
        let mut data = raw;
        match ty.kind() {
            Kind::Array(element) => {
                let n = word(&mut data)?;
                let _flags = word(&mut data)?;
                if n > 6 || word(&mut data)? != element.oid() { return Err("Invalid array header".into()) }
                let mut shape = vec![];
                for _ in 0..n {
                    shape.push(word(&mut data)?);
                    let _lower = word(&mut data)?;
                }
                let value = if n == 0 { Value::list(vec![]) } else { dimension(element, &shape, &mut data)? };
                if !data.is_empty() { return Err("Extra array data".into()) }
                return Ok(Self(value))
            }
            Kind::Composite(fields) => {
                if word(&mut data)? as usize != fields.len() { return Err("Composite field count changed".into()) }
                let mut map = Fields::new();
                for f in fields {
                    if word(&mut data)? != f.type_().oid() { return Err("Composite field type changed".into()) }
                    map.insert(f.name().into(), member(f.type_(), &mut data)?);
                }
                if !data.is_empty() { return Err("Extra composite data".into()) }
                return Ok(Self(Value::map(map)))
            }
            _ => {}
        }
        Ok(Self(match *ty {
            Type::NUMERIC => decimal(raw)?,
            Type::UUID => Value::text(uuid::Uuid::from_slice(raw)?.to_string()),
            Type::INT2 => Value::Int(i16::from_sql(ty, raw)?.into()),
            Type::INT4 => Value::Int(i32::from_sql(ty, raw)?.into()),
            Type::INT8 => Value::Int(i64::from_sql(ty, raw)?),
            Type::FLOAT4 => Value::Dec(f32::from_sql(ty, raw)?.into()),
            Type::FLOAT8 => Value::Dec(f64::from_sql(ty, raw)?),
            Type::BOOL => Value::Bool(bool::from_sql(ty, raw)?),
            Type::DATE => Value::Date(chrono::NaiveDate::from_sql(ty, raw)?),
            Type::TIME => Value::Time(chrono::NaiveTime::from_sql(ty, raw)?),
            Type::TIMETZ => {
                // PostgreSQL sends local microseconds then seconds west of UTC.
                if raw.len() != 12 { return Err("Invalid time with time zone".into()) }
                let local = chrono::NaiveTime::from_sql(&Type::TIME, &raw[..8])?;
                let west = i32::from_sql(&Type::INT4, &raw[8..])?;
                Value::Time(local + chrono::Duration::seconds(west.into()))
            }
            Type::TIMESTAMP => Value::DateTime(chrono::NaiveDateTime::from_sql(ty, raw)?),
            Type::TIMESTAMPTZ => Value::DateTime(chrono::DateTime::<chrono::Utc>::from_sql(ty, raw)?.naive_utc()),
            Type::JSON | Type::JSONB => Value::from_json(&J::from_sql(ty, raw)?),
            Type::TEXT | Type::VARCHAR | Type::REFCURSOR => Value::text(std::str::from_utf8(raw)?),
            _ => return Err("Unsupported output type".into()),
        }))
    }
}

// Both formats prefix nullable values with a signed four-byte length.
// A composite also sends the type OID before each length.
type Decode<T> = std::result::Result<T, Box<dyn std::error::Error + Sync + Send>>;

fn word(data: &mut &[u8]) -> Decode<u32> {
    let (head, tail) = data.split_at_checked(4).ok_or("Truncated length")?;
    *data = tail;
    Ok(u32::from_be_bytes(head.try_into()?))
}

fn member(ty: &Type, data: &mut &[u8]) -> Decode<Value> {
    let n = word(data)?;
    if n == u32::MAX { return Ok(Value::Null) }
    let (raw, rest) = data.split_at_checked(n as usize).ok_or("Truncated value")?;
    *data = rest;
    Ok(Scalar::from_sql(ty, raw)?.0)
}

fn dimension(ty: &Type, shape: &[u32], data: &mut &[u8]) -> Decode<Value> {
    let Some((&n, tail)) = shape.split_first() else { return member(ty, data) };
    if n == 0 || n as usize > data.len()/4 { return Err("Invalid array dimension".into()) }
    let mut values = vec![];
    for _ in 0..n { values.push(dimension(ty, tail, data)?) }
    Ok(Value::list(values))
}

fn output(row: &postgres::Row, i: usize, key: &str) -> Result<Value> {
    let bad = |_| ExprError::new(format!("Unsupported output value for {key}"));
    Ok(row.try_get::<_, Option<Scalar>>(i).map_err(bad)?.map_or(Value::Null, |v| v.0))
}
