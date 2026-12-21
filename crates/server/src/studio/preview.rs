//! Designer writes to saved database record types. Never upsert a supplied key.
use super::*;
use crate::records::{self, Col, Table};
use anyhow::ensure;

fn kind(c: &Col) -> String {
    records::short(&c.ty).to_ascii_lowercase()
}

fn checked(h: &PHost, c: &Col, v: &J) -> Result<Value> {
    if v.is_null() || v.as_str().is_some_and(|s| s.trim().is_empty()) {
        return Ok(Value::Null);
    }
    ensure!(v.is_string() || v.is_number() || v.is_boolean(), "Expected one value");
    let raw = v.as_str().map(str::to_owned).unwrap_or_else(|| v.to_string());
    let s = raw.trim();
    let value = match kind(c).as_str() {
        "integer" | "int" | "long" => Value::Int(s.parse().context("Enter a whole number")?),
        "decimal" | "float" | "double" => Value::Dec(
            s.parse::<f64>()
                .ok()
                .filter(|n| n.is_finite())
                .context("Enter a number")?,
        ),
        "boolean" => Value::Bool(s.parse().context("Choose Yes or No")?),
        "user" | "username" if s == h.user.username => Value::text(s),
        "user" | "username" => {
            ensure!(
                h.c.borrow_mut()
                    .query_opt("select 1 from pp_user where username=$1 and active", &[&s])?
                    .is_some(),
                "Choose an active user"
            );
            Value::text(s)
        }
        "group" => {
            ensure!(need(h, s, Level::Viewer)?.kind == "group", "Choose a group");
            Value::text(s)
        }
        "document" | "collaborationdocument" => {
            ensure!(
                crate::http::can_download(h, s)?
                    && h.c
                        .borrow_mut()
                        .query_opt("select 1 from pp_document where id=$1", &[&s])?
                        .is_some(),
                "Choose a readable document"
            );
            Value::text(s)
        }
        _ => Value::text(&raw).cast(&c.ty)?,
    };
    ensure!(!value.is_null(), "Invalid value");
    Ok(value)
}

fn sample(h: &PHost, c: &Col, i: usize) -> J {
    let day = chrono::Utc::now().date_naive() + chrono::Duration::days(i as i64);
    let hour = 8 + i % 10;
    let n = i + 1;
    let name = c.name.to_lowercase();
    let (first, last) = [
        ("Avery", "Chen"),
        ("Jordan", "Reed"),
        ("Sam", "Taylor"),
        ("Alex", "Kim"),
        ("Morgan", "Patel"),
    ][i % 5];
    match kind(c).as_str() {
        "integer" | "int" | "long" => json!(n),
        "decimal" | "float" | "double" => json!(n as f64 * 12.75),
        "boolean" => json!(i % 2 == 0),
        "date" => json!(day.to_string()),
        "time" => json!(format!("{hour:02}:30")),
        "datetime" | "timestamp" => json!(format!("{day}T{hour:02}:30")),
        "user" | "username" => json!(h.user.username),
        "group" => json!(h.user.groups.iter().find(|id| h
            .reg
            .get(id)
            .is_some_and(|o| o.kind == "group" && level_of(h, &o) >= Level::Viewer))),
        "document" | "collaborationdocument" => J::Null,
        _ if name.contains("email") => json!(format!("person{n}@example.org")),
        _ if name.contains("phone") => json!(format!("202-555-01{:02}", i % 100)),
        _ if name.contains("first") => json!(first),
        _ if name.contains("last") => json!(last),
        _ if name.contains("name") => json!(format!("{first} {last}")),
        _ if name.contains("address") => json!(format!("{} Maple Street", 100 + n)),
        _ if name.contains("plate") => json!(format!("LAB-{n:04}")),
        _ if name.contains("status") => json!(["New", "In progress", "Complete"][i % 3]),
        _ if name.contains("city") => json!(["Portland", "Chicago", "Denver"][i % 3]),
        _ => json!(format!(
            "{} {n}",
            ["Maple", "Harbor", "Summit", "Willow", "Cedar"][i % 5]
        )),
    }
}

// Query as the editor. Rebuild the choices on submission so stale or forged keys fail.
fn choices(h: &PHost, o: &Obj, t: &Table, request: &J) -> Result<(J, Vec<String>)> {
    let mut out = json!({});
    let mut more = vec![];
    let action = request["action"].as_str().unwrap_or("");
    let size = if action == "sample" { 100 } else { 50 };
    for r in o.data["relationships"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|r| r["type"] == "MANY_TO_ONE" || r["type"] == "ONE_TO_ONE")
    {
        let from = t.col(r["from"].as_str().unwrap_or(""))?;
        if from.key || from.calc.is_some() || (action == "choices" && request["field"] != from.name) {
            continue;
        }
        let target = need(h, r["target"].as_str().unwrap_or(""), Level::Viewer)?;
        let other = h.guards()?.strip(Table::record(&h.reg, &target)?);
        let to = other.col(r["to"].as_str().unwrap_or(""))?;
        let title = other
            .cols
            .iter()
            .find(|x| !x.key && matches!(kind(x).as_str(), "text" | "string"))
            .unwrap_or(to);
        let mut start = 1;
        let mut args = papillon_expr::value::Fields::new();
        args.insert("recordType".into(), Value::obj("recordType", &target.uuid));
        args.insert("fetchTotalCount".into(), Value::Bool(false));
        if action == "choices" {
            let page = request["page"].as_u64().and_then(|n| u32::try_from(n).ok()).context("Invalid choice page")?;
            start += i64::from(page) * size;
            let search = request["search"].as_str().unwrap_or("").trim();
            ensure!(search.len() <= 400, "Search text too long");
            if !search.is_empty() {
                args.insert("filters".into(), Value::from_json(&json!({
                    "#t":"queryFilter", "field":title.name, "operator":"includes", "value":search
                })));
            }
        } else if action == "add" {
            let key = checked(h, from, &request["row"][&from.name])?;
            if key.is_null() { continue }
            args.insert("filters".into(), Value::from_json(&json!({
                "#t":"queryFilter", "field":to.name, "operator":"=", "value":key.to_json()
            })));
        }
        args.insert("pagingInfo".into(), Value::from_json(&json!({"startIndex":start,"batchSize":size+1})));
        let page = papillon_expr::Host::query(h, "queryrecordtype", &args)?;
        if page.rows.len() > size as usize {
            more.push(from.name.clone());
        }
        let values: Vec<J> = page
            .rows
            .iter()
            .take(size as usize)
            .filter_map(|row| {
                let v = row.field(&to.name).filter(|x| !x.is_empty())?;
                let label = row.field(&title.name).filter(|x| !x.is_empty()).unwrap_or(v);
                Some(json!({"value":v.to_plain_json(),"label":label.to_text()}))
            })
            .collect();
        ensure!(out[&from.name].is_null(), "Multiple relationships use {}", from.name);
        out[&from.name] = json!(values);
    }
    Ok((out, more))
}

pub(super) fn apply(host: &PHost, id: &str, j: &J) -> Result<J> {
    host.c
        .borrow_mut()
        .execute("select pg_advisory_xact_lock_shared(7271002)", &[])?;
    let reg = store::Store::default().fresh(&mut host.c.borrow_mut())?;
    let mut stage = host.scoped(reg.clone(), host.user.clone());
    stage.current = reg;
    let h = &stage;
    let o = need(h, id, Level::Editor)?;
    h.readable_record(&Value::text(id))?;
    if j["version"] != o.version {
        return crate::merge::conflict();
    }
    // A designer outside a field's groups can't fill that field either
    let t = h.guards()?.strip(Table::record(&h.reg, &o)?);
    let key = t.cols.iter().find(|x| x.key).context("Missing primary key")?;
    let mut required = vec![];
    let mut generated = false;
    // Imported tables may use a sequence, an identity or a caller-supplied key.
    for row in h.c.borrow_mut().query(
        "select a.attname::text, a.attnotnull, a.atthasdef or a.attidentity <> ''
         from pg_attribute a join pg_class r on a.attrelid=r.oid
         where r.oid=to_regclass($1) and r.relkind in ('r','p') and a.attnum>0 and not a.attisdropped",
        &[&t.sql()],
    )? {
        let name: String = row.get(0);
        if let Some(c) = t.cols.iter().find(|c| c.column == name) {
            let default: bool = row.get(2);
            if c.key {
                generated = default;
            }
            if row.get::<_, bool>(1) && !default {
                required.push(c.name.clone());
            }
        }
    }
    ensure!(
        generated || required.contains(&key.name),
        "Choose a writable table with a primary key"
    );
    let editable: Vec<_> = t
        .cols
        .iter()
        .filter(|x| x.calc.is_none() && !(x.key && generated))
        .collect();
    let (options, more) = choices(h, &o, &t, j)?;
    let sample_count = match j["action"].as_str() {
        Some("choices") => {
            let field = j["field"].as_str().context("Choose a field")?;
            ensure!(options[field].is_array(), "Choose a related field");
            return Ok(json!({"choices":options[field], "more":more.iter().any(|name|name == field)}))
        }
        Some("form") => {
            return Ok(
                json!({"required":required,"choices":options,"more":more,"fields":editable.iter().map(|c|&c.name).collect::<Vec<_>>()}),
            )
        }
        Some("add") => {
            let row = j["row"].as_object().context("Provide a row")?;
            ensure!(
                row.keys().all(|k| editable.iter().any(|x| x.name == *k)),
                "Unknown or read-only field"
            );
            None
        }
        Some("sample") => {
            let count = j["count"]
                .as_u64()
                .filter(|n| (1..=100).contains(n))
                .context("Choose 1 to 100 rows")?;
            // Serialize the emptiness check with other writers, including Write Records.
            h.c.borrow_mut()
                .batch_execute(&format!("lock table {} in share row exclusive mode", t.sql()))?;
            if j["confirmed"] != true
                && h.c
                    .borrow_mut()
                    .query_opt(&format!("select 1 from {} limit 1", t.sql()), &[])?
                    .is_some()
            {
                return Ok(json!({"confirmationRequired":true}));
            }
            Some(count as usize)
        }
        _ => bail!("Choose Add row or Generate sample data"),
    };
    let mut rows = vec![];
    for i in 0..sample_count.unwrap_or(1) {
        let mut fields = papillon_expr::value::Fields::new();
        for c in &editable {
            let name = &c.name;
            let opts = options[name].as_array();
            let raw = if sample_count.is_none() {
                j["row"][name].clone()
            } else if let Some(values) = opts {
                ensure!(!values.is_empty(), "Add related records for {name} first");
                if o.data["relationships"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|r| r["from"] == c.uuid && r["type"] == "ONE_TO_ONE")
                {
                    ensure!(i < values.len(), "Not enough related records for {name}");
                }
                values[i % values.len()]["value"].clone()
            } else {
                sample(h, c, i)
            };
            let v = checked(h, c, &raw).map_err(|e| anyhow!("{name}: {e}"))?;
            if v.is_null() {
                ensure!(!required.contains(name), "{name} is required");
                continue;
            }
            if let Some(values) = opts {
                ensure!(
                    values.iter().any(|x| x["value"] == v.to_plain_json()),
                    "Choose a visible related record for {name}"
                )
            }
            fields.insert(name.clone(), v);
        }
        rows.push(Value::map(fields));
    }
    let guards = h.guards()?;
    let written = h.insert_rows(&t, &Value::list(rows))?;
    if guards.contains_key(id) {
        for row in &written {
            if !records::visible(
                &mut **h.c.borrow_mut(),
                &h.reg,
                &t,
                row.field(&key.name).context("Missing key")?,
                &guards,
                &h.reader(),
            )? {
                return deny(403, "Record security does not allow this row");
            }
        }
    }
    store::audit(
        &mut **h.c.borrow_mut(),
        &h.user.username,
        if sample_count.is_some() {
            "record.sample"
        } else {
            "record.add"
        },
        id,
        &format!("{} rows", written.len()),
    )?;
    Ok(json!({"inserted":written.len()}))
}
