//! Reads and writes record types and data store entities in PostgreSQL.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) mod preview;

mod clock;

use crate::db::ident;
use crate::store::{list, Obj, Registry};
use papillon_expr::value::Fields;
use papillon_expr::{ExprError, QueryResult, Value};
use postgres::GenericClient;
use serde_json::Value as J;
use std::sync::Arc;

type R<T> = Result<T, ExprError>;
pub fn db(e: postgres::Error) -> ExprError {
    if let Some(d) = e.as_db_error() {
        #[cfg(not(target_arch = "wasm32"))]
        let code = d.code().code();
        #[cfg(target_arch = "wasm32")]
        let code = d.code();
        if let Some(p) = crate::db::pressure_code(code) {
            if let Some(log) = crate::db::CONFLICTS.get() { log.incident(p.cause, "", true) }
            return ExprError::new(p.message)
        }
        if let Some(message) = crate::db::conflict(code) {
            crate::db::note_conflict(d);
            return ExprError::new(message)
        }
        return ExprError::new(format!("Database error: {}", d.message()))
    }
    ExprError::new(format!("Database error: {e}"))
}
fn err<T>(m: impl Into<String>) -> R<T> { Err(ExprError::new(m)) }

#[derive(Clone, Debug)]
/// `calc` is a custom record field's expression: its column is worked out from the rest of the record whenever it is written.
pub struct Col { pub name: String, pub column: String, pub ty: String, pub key: bool, pub uuid: String, pub calc: Option<String>, live: Option<(usize, Arc<papillon_expr::Expr>, Arc<clock::Uses>)>, measure: Option<Arc<papillon_expr::Expr>> }
#[derive(Clone)]
pub struct Table { pub id: String, pub name: String, pub cols: Vec<Col>, pub rt: Option<Obj> }

// Export the same visible columns the grid renders, including link labels.
fn cell(v: &J) -> String {
    match v {
        J::Null => String::new(),
        J::String(s) => s.clone(),
        J::Array(a) => a.iter().map(cell).collect::<Vec<_>>().join(", "),
        J::Object(_) => ["links", "text", "value", "label", "contents", "items", "$dec", "$date", "$dt", "$time"].iter()
            .find_map(|k| v.get(*k).map(cell)).unwrap_or_default(),
        _ => v.to_string(),
    }
}
const EXPORT_BYTES: usize = 30 << 20;
fn csv_row<'a>(out: &mut String, fields: impl Iterator<Item=&'a J>) -> anyhow::Result<()> {
    for (i, v) in fields.enumerate() {
        if i > 0 { out.push(',') }
        let s = cell(v);
        out.push('"');
        // Neutralise what a spreadsheet would run as a formula; a plain number, such as -5, stays a number
        if s.trim().parse::<f64>().is_err() && s.trim_start_matches(|c: char| c.is_whitespace() || c.is_control() || c == '\u{feff}').starts_with(['=', '+', '-', '@']) { out.push('\'') }
        let quotes = s.matches('"').count();
        anyhow::ensure!(out.len() + s.len() + quotes + 3 <= EXPORT_BYTES, "CSV too large");
        if quotes > 0 { out.push_str(&s.replace('"', "\"\"")) } else { out.push_str(&s) }
        out.push('"');
    }
    anyhow::ensure!(out.len() + 2 <= EXPORT_BYTES, "CSV too large");
    out.push_str("\r\n");
    Ok(())
}
fn export_row<'a>(out: &mut String, fields: impl Iterator<Item=&'a J>, xlsx: bool) -> anyhow::Result<()> {
    if !xlsx { return csv_row(out, fields) }
    out.push_str("<row>");
    for v in fields {
        let text = cell(v);
        anyhow::ensure!(text.encode_utf16().count() <= 32767, "Cell too long for Excel");
        anyhow::ensure!(text.chars().all(|c| matches!(c, '\t'|'\n'|'\r'|' '..='\u{d7ff}'|'\u{e000}'..='\u{fffd}'|'\u{10000}'..)), "Invalid worksheet character");
        out.push_str(r#"<c t="inlineStr"><is><t xml:space="preserve">"#);
        crate::excel::cell_text(out, &text);
        out.push_str("</t></is></c>");
        anyhow::ensure!(out.len() <= EXPORT_BYTES, "Workbook too large");
    }
    out.push_str("</row>");
    Ok(())
}
pub fn export_page(out: &mut String, page: &J, first: bool, xlsx: bool) -> anyhow::Result<i64> {
    use anyhow::Context;
    let cols = page["columns"].as_array().context("Missing grid columns")?;
    if first { export_row(out, cols.iter().map(|c| &c["label"]), xlsx)?; }
    let rows = page["rows"]["cells"].as_array().context("Missing grid rows")?;
    for row in rows { export_row(out, (0..cols.len()).map(|i| &row["v"][i.to_string()]), xlsx)?; }
    Ok(rows.len() as i64)
}
pub fn export_entity(h: &crate::host::PHost, t: &Table, query: &Fields, header: bool, xlsx: bool, args: &Fields) -> anyhow::Result<Vec<u8>> {
    let max: usize = h.app.cfg.effective(&mut h.c.borrow_mut(), "export.max-rows")?.parse()?;
    let guards = h.guards()?;
    let result = query_rows(&mut h.c.borrow_mut(), &h.reg, t, query, &guards, h, Some(max))?;
    anyhow::ensure!(result.rows.len() <= max, "This export exceeds export.max-rows ({max}). Filter it first");
    if xlsx && ["template","sheetNumber","startRow","startColumn"].iter().any(|k| !crate::host::arg(args,k).is_empty()) {
        return crate::excel::fill(h, args, &result, header)
    }
    let output = entity_sheet(&result.columns, &result.rows, header, xlsx)?;
    if xlsx { crate::excel::grid(output, &crate::ui::marking(h)?) } else { Ok(output.into_bytes()) }
}

fn entity_sheet(columns: &[Value], rows: &[Value], header: bool, xlsx: bool) -> anyhow::Result<String> {
    anyhow::ensure!(!columns.is_empty(), "Choose at least one visible column");
    let mut out = if xlsx { String::new() } else { String::from("\u{feff}") };
    let labels: Vec<_> = columns.iter().map(Value::to_plain_json).collect();
    if header { export_row(&mut out, labels.iter(), xlsx)?; }
    for row in rows {
        let fields = row.fields().ok_or_else(|| anyhow::anyhow!("Expected an entity row"))?;
        let cells: Vec<_> = columns.iter().map(|c| fields.get(&c.to_text()).unwrap_or(&Value::Null).to_plain_json()).collect();
        export_row(&mut out, cells.iter(), xlsx)?;
    }
    Ok(out)
}

#[test]
fn entity_sheet_uses_grid_cells() {
    let columns = [Value::text("@name"), Value::text("id")];
    let rows = [Value::map([("id".into(), Value::Int(-7)), ("@name".into(), Value::text(" =2+3"))].into())];
    assert_eq!(entity_sheet(&columns, &rows, true, false).unwrap(), "\u{feff}\"'@name\",\"id\"\r\n\"' =2+3\",\"-7\"\r\n");
    let xml = entity_sheet(&columns, &rows, false, true).unwrap();
    assert!(xml.contains("inlineStr") && xml.contains(" =2+3") && !xml.contains("@name") && !xml.contains("<f>"));
    assert!(entity_sheet(&[], &rows, true, false).is_err());
}

#[test]
fn csv_counts_escaped_bytes_and_line_endings() {
    let mut out = "x".repeat(EXPORT_BYTES - 6);
    csv_row(&mut out, std::iter::once(&serde_json::json!("\""))).unwrap();
    assert_eq!(out.len(), EXPORT_BYTES);
    assert!(csv_row(&mut out, std::iter::empty()).is_err());
}

#[test]
fn spreadsheet_cells() {
    let mut csv = String::new();
    csv_row(&mut csv, serde_json::json!(["a,\"b\"\nc", " =1+1", -5, {"links":[{"label":"Open"}]}]).as_array().unwrap().iter()).unwrap();
    assert_eq!(csv, "\"a,\"\"b\"\"\nc\",\"' =1+1\",\"-5\",\"Open\"\r\n");
}

pub fn short(t: &str) -> &str { t.rsplit('}').next().unwrap_or(t).trim_end_matches("?list") }
fn pg(t: &str) -> &'static str {
    if t.ends_with("?list") { return "text" }
    match short(t).to_lowercase().as_str() { "uuid" => "uuid", "integer" | "int" | "long" => "bigint", "decimal" | "double" | "float" => "double precision", "boolean" => "boolean", "date" => "date", "datetime" | "timestamp" => "timestamp", "time" => "time", _ => "text" }
}
impl Col {
    // Calculated fields keep a stored fallback for oversized queries.
    fn stored(&self) -> R<&Self> { Ok(self) }
    /// Worked out from related records on every read, never stored.
    pub fn measured(&self) -> bool { self.measure.is_some() }
}

impl Table {
    // After row security and paging, before attaching related rows. No writes on reads.
    /// Returns the values that couldn't be worked out, or rest on one that couldn't: the row and the field.
    fn refresh(&self, ctx: &papillon_expr::Ctx, rows: &mut [Fields], budget: &mut LiveBudget) -> R<std::collections::HashSet<(usize, String)>> {
        let mut live: Vec<_> = self.cols.iter().filter_map(|c| c.live.as_ref().map(|(order, e, uses)| (*order, c, e, uses))).collect();
        live.sort_by_key(|x| x.0);
        let mut old = std::collections::HashSet::new();
        for (order, col, expr, uses) in live {
            for (i, row) in rows.iter_mut().enumerate() {
                budget.check()?;
                if order == clock::UNRESOLVED { old.insert((i, col.name.clone())); continue }
                let env = papillon_expr::Env::root();
                env.set("rv", "record", Value::Typed(Arc::from(self.id.as_str()), Arc::new(row.clone())));
                // One row the expression can't handle mustn't hide the others. It keeps the value from the last save,
                // which can come from a rule that queries: that is allowed when saving but not here
                let fine = match ctx.eval(expr, &env).and_then(|v| v.cast(&col.ty)) { Ok(v) => { row.insert(col.name.clone(), v); true } Err(_) => false };
                if !fine || !old.is_empty() && uses.live.iter().any(|n| old.contains(&(i, n.clone()))) { old.insert((i, col.name.clone())); }
            }
        }
        budget.check()?;
        Ok(old)
    }
    /// A field worked out while reading that one of this type's own row rules uses.
    pub fn moving_rule(&self) -> Option<String> {
        let rules: Vec<String> = self.rt.as_ref()?.data["rowSecurity"].as_array()?.iter().filter_map(|r| r["expr"].as_str().map(str::to_lowercase)).collect();
        self.cols.iter().filter(|c| c.live.is_some()).find(|c| {
            let (name, id) = (format!(".fields.{}'", c.name.to_lowercase()), format!("/{}", c.uuid.to_lowercase()));
            rules.iter().any(|r| r.contains(&name) || !c.uuid.is_empty() && r.contains(&id))
        }).map(|c| c.name.clone())
    }
    // Only physical records may reach SQL, including via relationships and writes.
    /// The same checked PostgreSQL shape that Designer previews before mapping a table.
    pub fn import_table(h: &crate::host::PHost, name: &str) -> anyhow::Result<Table> {
        let fields = crate::studio::table_fields(h, name, true)?;
        let cols = fields.as_array().unwrap().iter().map(|field| Col {
            name: field["name"].as_str().unwrap().into(), column: field["column"].as_str().unwrap().into(),
            ty: field["type"].as_str().unwrap().into(), key: field["key"] == true,
            uuid: String::new(), calc: None, live: None, measure: None,
        }).collect();
        Ok(Table { id: String::new(), name: name.into(), cols, rt: None })
    }
    pub fn record(reg: &Registry, o: &Obj) -> R<Table> {
        if Self::source_rule(o).is_some() { return err(format!("{} is backed by a read-only expression rule", o.name)) }
        Self::shape(reg, o)
    }
    pub fn source_rule(o: &Obj) -> Option<&str> {
        o.data["source"].as_str()?.strip_prefix(papillon_package::lists::RULE_SOURCE)
    }
    pub fn shape(reg: &Registry, o: &Obj) -> R<Table> {
        let cols = clock::columns(reg, o);
        if Self::source_rule(o).is_some() && cols.is_empty() { return err("Define fields for the expression source") }
        if !cols.is_empty() {
            let src = o.data["source"].as_str().unwrap_or("");
            if Self::source_rule(o).is_some() { return Ok(Table { id: o.uuid.clone(), name: o.name.clone(), cols, rt: Some(o.clone()) }) }
            if o.data["sourceType"] == "EXPRESSION" || src.starts_with("urn:appian:record:source:") { return err(format!("{} gets its records from an expression or a connected system, which isn't supported yet", o.name)) }
            let (t, _) = src.split_once('@').unwrap_or((src, ""));
            return Ok(Table { id: o.uuid.clone(), name: if t.is_empty() { o.name.to_lowercase() } else { t.to_lowercase() }, cols, rt: Some(o.clone()) });
        }
        match o.data["entity"].as_str() { Some(e) => Table::entity(reg, e).map(|mut t| { t.rt = Some(o.clone()); t.id = o.uuid.clone(); t }), None => err(format!("{} has no data source Papillon can read", o.name)) }
    }
    /// `<entity uuid>@<data store uuid>`
    pub fn entity(reg: &Registry, id: &str) -> R<Table> {
        let (e, ds) = id.split_once('@').unwrap_or((id, ""));
        let d = reg.get(ds).ok_or_else(|| ExprError::new("This data store isn't here"))?;
        let ent = list(&d.data["entities"], "uuid", e).ok_or_else(|| ExprError::new(format!("{} has no such entity", d.name)))?;
        let ty = ent["type"].as_str().unwrap_or("");
        let t = reg.get(ty).ok_or_else(|| ExprError::new(format!("The data type {ty} isn't here")))?;
        let mut table = Table::datatype(&t)?;
        if t.data["table"].is_null() { table.follow_record(reg, &t) }
        Ok(table)
    }
    /// Appian can leave underscores out when it names a table for a data type without @Table (Stock_Item becomes stockitem).
    /// Its documentation gives only lower case and truncation, so a record type over that table settles it. Without
    /// one the name keeps its underscores. Otherwise forms and record lists would use two different tables.
    fn follow_record(&mut self, reg: &Registry, t: &Obj) {
        let plain = self.name.replace('_', "");
        let mut found = None;
        for o in reg.all().filter(|o| o.kind == "recordType") {
            let name = o.data["source"].as_str().unwrap_or("").split('@').next().unwrap_or("").to_lowercase();
            if name == self.name { found = None; break }
            if name == plain && alike(&o.data, &t.data) { found = Some(o) }
        }
        let Some(o) = found.filter(|_| plain != self.name) else { return };
        self.name = plain;
        for (col, f) in self.cols.iter_mut().zip(t.data["fields"].as_array().into_iter().flatten()) {
            let short = col.column.replace('_', "");
            let has = |name: &str| o.data["fields"].as_array().into_iter().flatten().any(|f| f["column"].as_str().is_some_and(|c| c.eq_ignore_ascii_case(name)));
            if f["column"].is_null() && !has(&col.column) && has(&short) { col.column = short }
        }
    }
    pub fn datatype(t: &Obj) -> R<Table> {
        let mut cols = vec![];
        for f in t.data["fields"].as_array().into_iter().flatten() {
            let name = f["name"].as_str().unwrap_or("").to_owned();
            let mut ty = f["type"].as_str().unwrap_or("").to_owned();
            let key = f["key"] == true;
            if f["list"] == true {
                if key { return err("A list cannot be the primary key") }
                ty.push_str("?list");
            }
            cols.push(Col { column: f["column"].as_str().unwrap_or(&name).to_lowercase(), ty, key, uuid: String::new(), name, calc: None, live: None, measure: None });
        }
        Ok(Table { id: t.uuid.clone(), name: t.data["table"].as_str().unwrap_or(&t.name).to_lowercase(), cols, rt: None })
    }
    fn events(&self) -> Option<String> {
        use sha2::{Digest, Sha256};
        self.rt.as_ref().filter(|rt| rt.data["events"] == true).map(|_| {
            let hash = format!("{:x}", Sha256::digest(self.id.as_bytes()));
            format!("pp_events_{}", &hash[..40])
        })
    }
    pub fn ensure_events(&self, c: &mut impl GenericClient) -> Result<(), postgres::Error> {
        if let Some(table) = self.events() {
            c.batch_execute(&format!("create table if not exists {table} (
                record_id text not null, seq bigint generated always as identity,
                actor text not null, operation text not null, at timestamptz not null default clock_timestamp(),
                changes jsonb, primary key(record_id, seq))"))?;
        }
        Ok(())
    }
    // An entity has no record type of its own. A table can back several views of the same records.
    fn tracked(&self, reg: &Registry) -> Vec<Table> {
        reg.all().filter(|o| o.kind == "recordType" && o.data["events"] == true)
            .filter_map(|o| Table::record(reg, o).ok()).filter(|t| t.name == self.name).collect()
    }
    /// Every integer field that can hold an image link to a row of this table: record type, field and column.
    /// A write through one record type or entity also ends the links made through another.
    fn photos(&self, reg: &Registry) -> Vec<(String, String, String)> {
        reg.of("recordType").iter().filter_map(|o| Table::record(reg, o).ok())
            .filter(|t| t.name == self.name && t.key().is_ok_and(|k| pg(&k.ty) == "bigint"))
            .flat_map(|t| t.cols.iter().filter(|x| !x.key && x.calc.is_none() && pg(&x.ty) == "bigint").map(|x| (t.id.clone(), x.uuid.clone(), x.column.clone())).collect::<Vec<_>>()).collect()
    }
    fn log(&self, c: &mut impl GenericClient, id: &str, actor: &str, operation: &str, old: &J, new: &J) -> R<()> {
        if let Some(table) = self.events() {
            // Store only the fields mapped by this type. A sibling type can expose different columns.
            let mut changes = serde_json::json!({});
            for col in self.cols.iter().filter(|f| !f.key && f.calc.is_none()) {
                let name = col.column.as_str();
                if new[name] != old[name] {
                    changes[name] = serde_json::json!({"uuid": col.uuid, "old": old[name], "new": new[name]});
                }
            }
            c.execute(&format!("insert into {table}(record_id,actor,operation,changes) values ($1,$2,$3,$4)"), &[&id, &actor, &operation, &changes]).map_err(db)?;
        }
        Ok(())
    }
    pub fn history(&self, c: &mut impl GenericClient, id: &Value, reg: &Registry, guards: &Guards, options: &Fields, reader: &dyn papillon_expr::Host, page: i64) -> R<(J, bool)> {
        let Some(table) = self.events() else { return Ok((J::Null, false)) };
        let rt = self.rt.as_ref().unwrap();
        let key = self.key()?;
        let mut q = Q::new(reg, guards, Some(reader));
        let param = q.arg(id, &key.ty)?;
        let guard = q.guard_on(self, 0)?;
        let k = ident(&key.column);
        // A rule on a calculated field works out this record alone, however many the type has
        q.only = Some((self.id.clone(), format!("t0.{k} = {param}"), q.args[..1].to_vec()));
        let mut filters = String::new();
        for (name, column) in [("operations", "operation"), ("actors", "actor")] {
            let Some(values) = options.get(name).filter(|v| !v.is_empty()) else { continue };
            let values = values.items();
            if values.len() > 100 { return err("Use at most 100 event filter values") }
            let mut params = vec![];
            for v in values {
                let text = match v { Value::Obj(o) if o.kind == "user" => o.id.clone(), _ => v.to_text() };
                params.push(q.arg(&Value::text(text.to_lowercase()), "Text")?);
            }
            filters.push_str(&format!(" and lower({column}) in ({})", params.join(",")));
        }
        if let Some(fields) = options.get("changedFields").filter(|v| !v.is_empty()) {
            let fields = fields.items();
            if fields.len() > 100 { return err("Use at most 100 changed fields") }
            let mut any = vec![];
            for field in fields {
                let (rels, col) = q.field(self, &field)?;
                if !rels.is_empty() || col.key || col.calc.is_some() { return err("Choose a source field on this record type") }
                // Match the same column and field ID as the visible change list.
                let name = q.arg(&Value::text(col.column), "Text")?;
                let uuid = q.arg(&Value::text(col.uuid), "Text")?;
                any.push(format!("changes -> ({name}) ->> 'uuid' = {uuid}"));
            }
            filters.push_str(&format!(" and ({})", any.join(" or ")));
        }
        let paging = options.get("pagingInfo");
        let mut order = vec![];
        for sort in paging.and_then(|p| p.field("sort")).map(Value::items).unwrap_or_default() {
            let field = sort.field("field").map(Value::to_text).unwrap_or_default();
            let column = match field.to_lowercase().as_str() {
                "at" => "at", "actor" => "actor", "operation" => "operation",
                _ => return err("Sort event history by at, actor or operation"),
            };
            if order.len() >= 3 { return err("Use at most three history sorts") }
            let dir = if sort.field("ascending").is_some_and(Value::truthy) { "asc" } else { "desc" };
            order.push(format!("{column} {dir}"));
        }
        order.push("seq desc".into());
        let order = order.join(", ");
        let start = paging.and_then(|p| p.field("startIndex")).and_then(Value::int).unwrap_or(1);
        let size = history_size(paging.and_then(|p| p.field("batchSize")).and_then(Value::int));
        if start < 1 || !(1..=100).contains(&size) { return err("Use a positive start index and 1 to 100 events per page or -1 for all") }
        let offset = (start - 1).checked_add(page * size).ok_or_else(|| papillon_expr::ExprError::new("History offset too large"))?;
        // Check the current row in the same snapshot as the history, even after a save changes access.
        q.prepare_live(c)?;
        let rows = run(c, &format!("select actor, operation, to_char(at at time zone 'UTC', 'YYYY-MM-DD HH24:MI:SS'), changes
            from {table} where record_id=({param})::text and exists (select 1 from {} t0 where t0.{k}={param}{guard})
            and seq > coalesce((select max(seq) from {table} where record_id=({param})::text and operation='Deleted'), 0)
            {filters} order by {order} limit {} offset {offset}", self.sql(), size + 1), &q.args)?;
        Ok((J::Array(rows.iter().take(size as usize).map(|r| {
            let op: String = r.get(1);
            let label = rt.data["eventLabels"][&op].as_str().unwrap_or(&op);
            let saved = r.get::<_, Option<J>>(3).unwrap_or_default();
            // Use today's readable fields and labels. Removed and remapped fields stay private.
            let changes: Vec<_> = self.cols.iter().filter_map(|col| {
                let change = &saved[&col.column];
                if col.key || col.calc.is_some() || change["uuid"] != col.uuid { return None }
                let label = list(&rt.data["fields"], "uuid", &col.uuid).and_then(|f| f["label"].as_str().filter(|s| !s.is_empty()).map(String::from));
                Some(serde_json::json!({"field": col.name, "label": label.as_deref().unwrap_or(&col.name), "old": change["old"], "new": change["new"]}))
            }).collect();
            serde_json::json!({"actor": r.get::<_, String>(0), "operation": op, "label": label, "at": r.get::<_, String>(2), "changes": changes})
        }).collect()), rows.len() > size as usize))
    }
    pub(crate) fn lock_row(&self, c: &mut impl GenericClient, id: &Value) -> R<bool> {
        let key = self.key()?;
        let sql = format!("select 1 from {} where {} = $1::text::{} for update", self.sql(), ident(&key.column), pg(&key.ty));
        Ok(!run(c, &sql, &[bind(id, &key.ty)?])?.is_empty())
    }
    pub fn sql(&self) -> String { format!("appdata.{}", ident(&self.name)) }
    /// Recheck both the visible field and the guarded row at download time.
    pub fn has_image(&self, c: &mut impl GenericClient, reg: &Registry, guards: &Guards, field: &str, row: &str, number: i64, reader: &dyn papillon_expr::Host) -> R<bool> {
        let Some(col) = self.cols.iter().find(|x| x.uuid == field && x.calc.is_none() && pg(&x.ty) == "bigint") else { return Ok(false) };
        let key = self.key()?;
        let mut q = Q::new(reg, guards, Some(reader));
        q.args = vec![Some(row.into()), Some(number.to_string())];
        let g = q.guard_on(self, 0)?;
        let only = format!("t0.{}=$1::text::{} and t0.{}=$2::text::bigint", ident(&key.column), pg(&key.ty), ident(&col.column));
        let sql = format!("select 1 from {} t0 where {only}{g} limit 1", self.sql());
        q.only = Some((self.id.clone(), only, q.args[..2].to_vec()));
        q.prepare_live(c)?;
        Ok(!run(c, &sql, &q.args)?.is_empty())
    }
    /// True if a record this person can see holds the document.
    pub fn references_document(&self, c: &mut impl GenericClient, id: &str, reg: &Registry, guards: &Guards, reader: &dyn papillon_expr::Host) -> anyhow::Result<bool> {
        let cols: Vec<_> = self.cols.iter().filter(|f| f.live.is_none() && f.measure.is_none() && short(&f.ty).eq_ignore_ascii_case("document")).map(|f| format!("t0.{}", ident(&f.column))).collect();
        if cols.is_empty() { return Ok(false) }
        let mut q = Q::new(reg, guards, Some(reader));
        q.args.push(Some(id.to_string()));
        let g = q.guard_on(self, 0).map_err(|e| anyhow::anyhow!("{e}"))?;
        let only = format!("$1::text in ({})", cols.join(","));
        let sql = format!("select 1 from {} t0 where {only}{g} limit 1", self.sql());
        q.only = Some((self.id.clone(), only, q.args[..1].to_vec()));
        q.prepare_live(c)?;
        Ok(!run(c, &sql, &q.args).map_err(|e| anyhow::anyhow!("{e}"))?.is_empty())
    }
    fn entity_path(&self, name: &str) -> bool {
        self.rt.is_none() && (name.contains('.') || self.col(name).is_ok_and(|c| c.ty.ends_with("?list")))
    }
    pub(crate) fn key(&self) -> R<&Col> { self.cols.iter().find(|c| c.key).ok_or_else(|| ExprError::new(format!("{} has no primary key", self.name))) }
    pub fn col(&self, name: &str) -> R<&Col> { self.cols.iter().find(|c| c.name.eq_ignore_ascii_case(name) || (!c.uuid.is_empty() && c.uuid == name)).ok_or_else(|| ExprError::new(format!("{} has no field named {name}", self.name))) }
    /// Creates the table, or adds columns it is missing. Never drops or changes data.
    pub fn ensure(&self, c: &mut impl GenericClient) -> Result<Vec<String>, postgres::Error> {
        let mut did = vec![];
        if self.cols.is_empty() { return Ok(did) }
        let exists = c.query_opt("select 1 from information_schema.tables where table_schema='appdata' and table_name=$1", &[&self.name])?.is_some();
        if !exists {
            let cols: Vec<String> = self.cols.iter().filter(|x| x.measure.is_none()).map(|x| format!("{} {}{}", ident(&x.column), pg(&x.ty), if x.key { if pg(&x.ty) == "bigint" { " generated by default as identity primary key" } else { " primary key" } } else { "" })).collect();
            c.batch_execute(&format!("create table {} ({})", self.sql(), cols.join(", ")))?;
            did.push(format!("created table {}", self.name));
            return Ok(did);
        }
        let have: Vec<String> = c.query("select column_name::text from information_schema.columns where table_schema='appdata' and table_name=$1", &[&self.name])?.iter().map(|r| r.get(0)).collect();
        for x in self.cols.iter().filter(|x| x.measure.is_none() && !have.contains(&x.column)) { c.batch_execute(&format!("alter table {} add column {} {}", self.sql(), ident(&x.column), pg(&x.ty)))?; did.push(format!("added column {}.{}", self.name, x.column)); }
        Ok(did)
    }
}

// Only declarative rules travel with a record type. Never run SQL from a package.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Constraints {
    #[serde(default)] required: Vec<String>,
    #[serde(default)] foreign_keys: Vec<String>,
    discriminator: Option<Discriminator>,
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Discriminator {
    field: String,
    // Each tag selects exactly one non-null reference, or none.
    targets: std::collections::BTreeMap<String, Option<String>>,
}

impl Table {
    /// Called after all referenced tables exist, including on a repeat import.
    pub fn constrain(&self, c: &mut impl GenericClient, reg: &Registry) -> anyhow::Result<()> {
        let Some(rt) = &self.rt else { return Ok(()) };
        let spec = &rt.data["constraints"];
        if spec.is_null() { return Ok(()) }
        let rules: Constraints = serde_json::from_value(spec.clone())?;
        let table = self.sql();
        let column = |field: &str| self.col(field).map(|f| ident(&f.column));
        for field in rules.required {
            c.batch_execute(&format!("alter table {table} alter column {} set not null", column(&field)?))?;
        }
        let mut add = |suffix: &str, clause: String| -> anyhow::Result<()> {
            let name = format!("{}_{suffix}", self.name);
            anyhow::ensure!(name.len() <= 63, "Constraint name too long: {name}");
            if c.query_opt("select 1 from pg_constraint where conrelid=$1::text::regclass and conname=$2", &[&table, &name])?.is_none() {
                c.batch_execute(&format!("alter table {table} add constraint {} {clause}", ident(&name)))?;
            }
            Ok(())
        };
        for link in rules.foreign_keys {
            let r = list(&rt.data["relationships"], "name", &link).ok_or_else(|| anyhow::anyhow!("Unknown relationship {link}"))?;
            let target = reg.get(r["target"].as_str().unwrap_or_default()).filter(|o| o.kind == "recordType").ok_or_else(|| anyhow::anyhow!("Missing target for {link}"))?;
            let other = Table::record(reg, &target)?;
            let from = self.col(r["from"].as_str().unwrap_or_default())?;
            let to = other.col(r["to"].as_str().unwrap_or_default())?;
            add(&format!("{}_fkey", from.column), format!("foreign key ({}) references {} ({})", ident(&from.column), other.sql(), ident(&to.column)))?;
        }
        if let Some(d) = rules.discriminator {
            let tag = column(&d.field)?;
            let fields: std::collections::BTreeSet<_> = d.targets.values().flatten().collect();
            anyhow::ensure!(!fields.is_empty(), "Missing discriminator targets");
            let mut cases = vec![];
            for (value, selected) in &d.targets {
                anyhow::ensure!(!value.is_empty() && value.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'), "Invalid discriminator tag");
                let mut tests = vec![format!("{tag} = '{value}'")];
                for field in &fields {
                    let op = if selected.as_ref() == Some(*field) { "is not null" } else { "is null" };
                    tests.push(format!("{} {op}", column(field)?));
                }
                cases.push(format!("({})", tests.join(" and ")));
            }
            add(&self.col(&d.field)?.column, format!("check ({tag} is not null and ({}))", cases.join(" or ")))?;
        }
        Ok(())
    }
}

#[test]
fn legacy_embedded_fields() {
    let obj = crate::store::ObjInner::test;
    let ty = obj("Entry","datatype",None,serde_json::json!({"fields":[
        {"name":"a","type":"Integer"},{"name":"b","type":"Boolean"},{"name":"children","type":"Entry","list":true}
    ]}));
    let reg = Registry::test(vec![ty.clone()]);
    let parse = |s| legacy_value(&reg,&ty,s,0).map(|v| v.to_plain_json());
    assert_eq!(parse("[A=1, b=No, children=[a=2]; [b=Yes]]"), Some(serde_json::json!({"a":1,"b":false,"children":[{"a":2},{"b":true}]})));
    for bad in ["[a=1, A=2]", "[a=12x]", "[b=perhaps]", "[x=3]", "[children=[a=3]"] {
        assert_eq!(parse(bad), None);
    }
}

// The old display format has no escaping. Split only at the current nesting
// level, require known fields, and reject lossy casts (e.g. "12x" to 12).
fn legacy_parts(s: &str, separator: char) -> Option<Vec<&str>> {
    let (mut depth, mut at) = (0usize, 0);
    let mut parts = vec![];
    for (i,ch) in s.char_indices() {
        match ch {
            '[' => depth += 1,
            ']' => depth = depth.checked_sub(1)?,
            c if c == separator && depth == 0 && s[i+1..].starts_with(' ') => {
                parts.push(&s[at..i]);
                at = i+2;
            }
            _ => {}
        }
    }
    if !s.is_empty() { parts.push(&s[at..]); }
    (depth == 0).then_some(parts)
}

fn legacy_value(reg: &Registry, ty: &Obj, s: &str, depth: usize) -> Option<Value> {
    if depth >= 16 { return None }
    let mut out = Fields::new();
    for pair in legacy_parts(s.strip_prefix('[')?.strip_suffix(']')?, ',')? {
        let (key, raw) = pair.split_once('=')?;
        let f = ty.data["fields"].as_array()?.iter().find(|f| f["name"].as_str().is_some_and(|n| n.eq_ignore_ascii_case(key)))?;
        let kind = f["type"].as_str()?;
        let one = |v: &str| {
            if v.is_empty() { return Some(Value::Null) }
            if let Some(sub) = reg.get(kind).filter(|o| o.kind == "datatype") {
                return legacy_value(reg, &sub, v, depth+1)
            }
            let cast = Value::text(v).cast(kind).ok()?;
            (cast.to_text() == v).then_some(cast)
        };
        let value = if f["list"] == true {
            Value::list(legacy_parts(raw, ';')?.into_iter().map(one).collect::<Option<_>>()?)
        } else { one(raw)? };
        if out.insert(f["name"].as_str()?.into(), value).is_some() { return None }
    }
    Some(Value::map(out))
}

pub fn migrate_lists(c: &mut impl GenericClient) -> anyhow::Result<()> {
    let mut reg = Registry::default();
    for row in c.query("select * from pp_object where not deleted and kind in ('datatype','dataStore')", &[])? {
        reg.put(crate::store::ObjInner::from_row(&row))
    }
    for ds in reg.of("dataStore") {
        for e in ds.data["entities"].as_array().into_iter().flatten() {
            let Some(root) = e["type"].as_str().and_then(|id| reg.get(id)) else { continue };
            // One data type that can't be read mustn't stop the server starting
            let table = match Table::datatype(&root) { Ok(t) => t, Err(e) => { eprintln!("Skipping list columns for {}: {e}", root.name); continue } };
            for col in table.cols.iter().filter(|c| c.ty.ends_with("?list")) {
                c.batch_execute(&format!("alter table if exists {} add column if not exists {} text", table.sql(), ident(&col.column)))?;
            }
        }
    }
    Ok(())
}

// Run once under the schema migration lock. A cursor bounds the batch and
// identifies the exact row even for tables without a usable entity key.
pub fn migrate_embedded(c: &mut impl GenericClient) -> anyhow::Result<Vec<(String, u64, u64)>> {
    let mut counts = Vec::new();
    let mut reg = Registry::default();
    for row in c.query("select * from pp_object where not deleted and kind in ('datatype','dataStore')", &[])? {
        reg.put(crate::store::ObjInner::from_row(&row))
    }
    let mut seen = std::collections::HashSet::new();
    for ds in reg.of("dataStore") {
        for e in ds.data["entities"].as_array().into_iter().flatten() {
            let Some(root) = e["type"].as_str().and_then(|id| reg.get(id)) else { continue };
            let t = Table::datatype(&root)?;
            for col in &t.cols {
                let Some(ty) = reg.get(&col.ty).filter(|o| o.kind == "datatype") else { continue };
                if !seen.insert((t.name.clone(), col.column.clone(), ty.uuid.clone())) { continue }
                if c.query_opt("select 1 from information_schema.columns where table_schema='appdata' and table_name=$1 and column_name=$2 and data_type='text' and is_generated='NEVER'", &[&t.name,&col.column])?.is_none() { continue }
                let (table, field) = (t.sql(), ident(&col.column));
                c.batch_execute(&format!("declare legacy_values cursor for select tableoid::text,ctid::text,{field} from {table} where {field} like '[%' for update"))?;
                // The explicit list of tuple IDs lets PostgreSQL use a TID scan.
                // Partitions can share tuple IDs, so match the relation too.
                let update = format!("update {table} d set {field}=v.val
                    from unnest($1::text[], $2::text[], $3::text[]) v(rel,loc,val)
                    where d.ctid=any($2::text[]::tid[]) and d.tableoid=v.rel::oid and d.ctid=v.loc::tid");
                let (mut candidates, mut converted) = (0u64, 0u64);
                loop {
                    let rows = c.query("fetch 100 from legacy_values", &[])?;
                    if rows.is_empty() { break }
                    candidates += rows.len() as u64;
                    let (mut relations, mut locations, mut values) = (Vec::new(), Vec::new(), Vec::new());
                    for row in rows {
                        if let Some(value) = legacy_value(&reg, &ty, row.get(2), 0) {
                            relations.push(row.get::<_,String>(0));
                            locations.push(row.get::<_,String>(1));
                            values.push(value.to_plain_json().to_string());
                        }
                    }
                    if !values.is_empty() {
                        converted += c.execute(&update, &[&relations, &locations, &values])?;
                    }
                }
                c.batch_execute("close legacy_values")?;
                if candidates > 0 {
                    counts.push((format!("appdata.{}.{}", t.name, col.column), converted, candidates - converted));
                }
            }
        }
    }
    Ok(counts)
}

#[test]
fn embedded_scalar_cardinality() {
    let ty = crate::store::ObjInner::test("Entry","datatype",None,serde_json::json!({"fields":[
        {"name":"n","type":"Integer"},{"name":"next","type":"Entry"},{"name":"other","type":"Variant"}
    ]}));
    let reg = Registry::test(vec![ty.clone()]);
    for reading in [false, true] {
        let convert = |j| embedded(&reg, &ty, &Value::from_json(&j), 0, reading).map(|v| v.to_plain_json());
        assert_eq!(convert(serde_json::json!({"next":[{"n":["8"]}],"n":[],"other":[5,7]})).unwrap(),
            serde_json::json!({"next":{"n":8},"n":null,"other":[5,7]}));
        assert!(convert(serde_json::json!({"next":{"n":[3,4]}})).is_err());
    }
}

// Store a single embedded data type as plain JSON in its existing text column.
// Use schema spelling for names so writes from maps and type! agree with filters.
fn embedded(reg: &Registry, ty: &Obj, v: &Value, depth: usize, reading: bool) -> R<Value> {
    if v.is_null() { return Ok(Value::Null) }
    if depth >= 16 { return err("Data types are nested more than 16 deep") }
    let fields = v.fields().ok_or_else(|| ExprError::new(format!("Expected a {} value", ty.name)))?;
    let mut result = Fields::new();
    for (key, value) in fields {
        let Some(field) = ty.data["fields"].as_array().into_iter().flatten()
            .find(|f| f["name"].as_str().is_some_and(|n| n.eq_ignore_ascii_case(key))) else {
                if reading { continue } // A field removed since the row was written.
                return err(format!("{} has no field named {key}", ty.name))
            };
        let name = field["name"].as_str().unwrap();
        let kind = field["type"].as_str().unwrap_or("");
        let nested = reg.get(kind).filter(|o| o.kind == "datatype");
        let one = |item: &Value| match &nested {
            Some(sub) => embedded(reg, sub, item, depth+1, reading),
            None => item.cast(kind),
        };
        let value = if field["list"] == true {
            Value::list(value.items().iter().map(one).collect::<R<_>>()?)
        } else {
            one(papillon_expr::eval::field_input(value, kind, name, &ty.name)?)?
        };
        if result.insert(name.into(), value).is_some() { return err(format!("Duplicate field {name}")) }
    }
    Ok(Value::Typed(Arc::from(ty.uuid.as_str()), Arc::new(result)))
}

fn entity_list(reg: &Registry, item: &str, value: &Value, reading: bool) -> R<Value> {
    let ty = reg.get(item).filter(|o| o.kind == "datatype");
    Ok(Value::list(value.items().iter().map(|v| match &ty {
        Some(t) => embedded(reg, t, v, 0, reading),
        None => v.cast(item),
    }).collect::<R<_>>()?))
}

fn decode_embedded(reg: &Registry, t: &Table, rows: &mut [Fields]) -> R<()> {
    for col in &t.cols {
        if let Some(item) = col.ty.strip_suffix("?list") {
            for row in rows.iter_mut() {
                let Some(Value::Text(s)) = row.get(&col.name) else { continue };
                let array: J = serde_json::from_str(s).map_err(|_| ExprError::new("Invalid stored list"))?;
                if !array.is_array() { return err("Expected a stored list") }
                row.insert(col.name.clone(), entity_list(reg, item, &Value::from_json(&array), true)?);
            }
            continue
        }
        let Some(ty) = reg.get(&col.ty).filter(|o| o.kind == "datatype") else { continue };
        for row in rows.iter_mut() {
            let Some(Value::Text(s)) = row.get(&col.name) else { continue };
            // Older versions stored display text. It has no unambiguous inverse.
            if let Ok(obj @ J::Object(_)) = serde_json::from_str(s) {
                row.insert(col.name.clone(), embedded(reg, &ty, &Value::from_json(&obj), 0, true)?);
            }
        }
    }
    Ok(())
}

/// A database value arrives as text and becomes the field's type.
fn read(s: Option<String>, ty: &str) -> Value {
    let Some(s) = s else { return Value::Null };
    match pg(ty) {
        "boolean" => Value::Bool(s == "true"),
        "uuid" => Value::text(s),
        "text" => match short(ty).to_lowercase().as_str() { k @ ("user" | "group" | "document" | "folder") => Value::obj(k, s), _ => Value::text(s) },
        "bigint" => s.parse().map_or(Value::Null, Value::Int),
        "double precision" => s.parse().map_or(Value::Null, Value::Dec),
        "timestamp" => Value::text(s.replace(' ', "T")).cast("DateTime").unwrap_or(Value::Null),
        "date" => Value::text(s).cast("Date").unwrap_or(Value::Null),
        _ => Value::text(s).cast("Time").unwrap_or(Value::Null),
    }
}
fn bind(v: &Value, ty: &str) -> R<Option<String>> {
    let v = v.cast(short(ty))?;
    if v.is_null() { return Ok(None) }
    Ok(Some(match &v { Value::Bool(b) => b.to_string(), Value::Date(d) => d.to_string(), Value::DateTime(d) => d.format("%Y-%m-%d %H:%M:%S%.3f").to_string(), Value::Time(t) => t.format("%H:%M:%S%.3f").to_string(), Value::Dec(d) => d.to_string(), v => v.to_text() }))
}

// Expression casts can turn unrecognised numbers into null. A save
// mustn't silently clear a column or treat a bad key as a new row.
fn bind_write(v: &Value, col: &Col) -> R<Option<String>> {
    let value = bind(v, &col.ty)?;
    if value.is_none() && matches!(pg(&col.ty), "bigint" | "double precision")
        && !v.is_empty() && !matches!(v, Value::Text(s) if s.trim().is_empty()) {
        return err(format!("{} needs a number", col.name))
    }
    Ok(value)
}

/// What record-level security lets one person see, by record type. A record type that isn't listed shows every record.
#[derive(Clone, Debug)]
pub enum Guard { Nothing, Matching(Vec<Value>) }
/// What one person may see: row rules per record type, and the fields hidden from them by field-level security.
#[derive(Default)]
pub struct Guards { /** The process doing the writing: its steps may save images its initiator uploaded */ pub process: std::sync::atomic::AtomicI64, rows: std::collections::HashMap<String, Guard>, pub hidden: std::collections::HashMap<String, std::collections::HashSet<String>>, pub hidden_columns: std::collections::HashSet<(String, String)> }
impl Guards {
    pub fn new() -> Self { Self::default() }
    /// Removes the fields this person can't see, and custom fields worked out from them.
    pub fn strip(&self, mut t: Table) -> Table {
        // By field on this record type, and by column for every record type, data type or entity over the same table
        let by_field = self.hidden.get(&t.id);
        let before = t.cols.len();
        t.cols.retain(|c| !by_field.is_some_and(|h| h.contains(&c.name)) && !self.hidden_columns.contains(&(t.name.clone(), c.column.to_lowercase())));
        // A custom field can be worked out from any part of the record, through rules too, so all of them go when any field does
        if t.cols.len() < before { t.cols.retain(|c| c.calc.is_none()); }
        t
    }
}
impl std::ops::Deref for Guards { type Target = std::collections::HashMap<String, Guard>; fn deref(&self) -> &Self::Target { &self.rows } }
impl std::ops::DerefMut for Guards { fn deref_mut(&mut self) -> &mut Self::Target { &mut self.rows } }

/// Resolve dotted entity paths against the CDT once. The query uses the same
/// canonical names and list boundaries for comparisons, ordering and projection.
struct EntityPath {
    root: Col,
    steps: Vec<(String, bool)>,
    ty: String,
}
impl EntityPath {
    fn resolve(reg: &Registry, t: &Table, path: &str) -> R<Self> {
        let mut parts = path.split('.');
        let root = t.col(parts.next().unwrap())?.clone();
        let mut ty = root.ty.trim_end_matches("?list").to_owned();
        let mut steps = vec![];
        for name in parts {
            if steps.len() >= 16 { return err("Data type path is too deep") }
            let owner = reg.get(&ty).filter(|o| o.kind == "datatype")
                .ok_or_else(|| ExprError::new(format!("Expected a nested data type in {path}")))?;
            let field = owner.data["fields"].as_array().into_iter().flatten()
                .find(|f| f["name"].as_str().is_some_and(|n| n.eq_ignore_ascii_case(name)))
                .ok_or_else(|| ExprError::new(format!("{} has no field named {name}", owner.name)))?;
            steps.push((field["name"].as_str().unwrap().to_owned(), field["list"] == true));
            ty = field["type"].as_str().unwrap_or("").to_owned();
        }
        Ok(Self { root, steps, ty })
    }
    fn leaf(&self) -> &str {
        self.steps.last().map_or(&self.root.name, |(name, _)| name)
    }
    fn project(&self, row: &Fields) -> Value {
        let mut values = vec![row.get(&self.root.name).cloned().unwrap_or(Value::Null)];
        let mut many = self.root.ty.ends_with("?list");
        if many { values = values[0].items(); }
        for (key, list) in &self.steps {
            many |= list;
            values = values.into_iter().flat_map(|v| {
                let child = v.field(key).cloned().unwrap_or(Value::Null);
                if *list { child.items() } else { vec![child] }
            }).collect();
        }
        if many { Value::list(values) } else { values.pop().unwrap_or(Value::Null) }
    }
    // Filtering and ordering keep expansion inside a correlated subquery.
    // Grouping on an item uses the same expansion for every sibling field.
    fn sql(&self, q: &mut Q) -> R<(String, Vec<String>)> {
        if q.reg.get(&self.ty).is_some_and(|o| o.kind == "datatype") { return err("Choose a leaf of the nested data type") }
        let col = format!("t0.{}", ident(&self.root.column));
        let mut x = format!("(case when {col} is json object then {col}::json end)");
        let mut tables = vec![];
        if self.root.ty.ends_with("?list") {
            tables.push(format!("json_array_elements(case when {col} is json array then {col}::json end) j0(v)"));
            x = "j0.v".into();
        }
        for (key, list) in &self.steps {
            let index = match q.args.iter().position(|v| v.as_ref() == Some(key)) {
                Some(i) => i + 1,
                None => { q.args.push(Some(key.clone())); q.args.len() }
            };
            x = format!("({x} -> ${index}::text)");
            if *list {
                let n = tables.len();
                tables.push(format!("json_array_elements(case when json_typeof({x})='array' then {x} end) j{n}(v)"));
                x = format!("j{n}.v");
            }
        }
        Ok((format!("({x} #>> '{{}}')::{}", pg(&self.ty)), tables))
    }
}

// Each entry is one list boundary, with the same canonical SQL for sibling
// fields. Separate measures stay in their own correlated subqueries.
#[derive(Default)]
struct EntityGroups {
    tables: Vec<String>,
    keys: Vec<String>,
    separate: bool,
}
impl EntityGroups {
    fn group(&mut self, tables: Vec<String>) -> R<()> {
        if tables.is_empty() { return Ok(()) }
        if !self.tables.is_empty() && self.tables != tables { return err("Group by fields from one list at a time") }
        self.tables = tables;
        Ok(())
    }
    fn measure_filter(&mut self, tables: &[String]) -> R<String> {
        if self.tables.is_empty() || tables.is_empty() || self.tables == tables { return Ok(String::new()) }
        if self.tables[0] == tables[0] {
            return err("The grouping and measure share a list but expand different items. Choose fields from the same list level or independent lists")
        }
        self.separate = true;
        let n = self.tables.len() - 1;
        Ok(format!(" filter (where coalesce(j{n}.rn, 1) = 1)"))
    }
    fn join(&self) -> String {
        let Some((first, rest)) = self.tables.split_first() else { return String::new() };
        let left = |table: &str| format!("left join lateral {table} on true");
        let mut from = if self.separate { first.clone() } else { left(first) };
        for table in rest { from.push(' '); from.push_str(&left(table)); }
        if !self.separate { return from }
        // Number equal group keys within this parent. Keep every item for
        // sibling measures. An empty outer list gives one null-extended row.
        let n = self.tables.len() - 1;
        let keys = self.keys.join(", ");
        format!("left join lateral (select j{n}.v, row_number() over (partition by {keys}) rn from {from}) j{n} on true")
    }
}

struct Q<'a> { reg: &'a Registry, args: Vec<Option<String>>, guards: &'a Guards, guarding: bool, reader: Option<&'a dyn papillon_expr::Host>, /** Row rules and measures being written out, so one that leads back to itself is an error. */ active: Vec<String>, measuring: bool, live: Vec<Live>,
    /** Stored conditions necessary for a root row to match, with their own parameter numbering. */ only: Option<(String, String, Vec<Option<String>>)> }
impl<'a> Q<'a> {
    fn new(reg: &'a Registry, guards: &'a Guards, reader: Option<&'a dyn papillon_expr::Host>) -> Self {
        Self { reg, guards, reader, args: vec![], guarding: false, active: vec![], measuring: false, live: vec![], only: None }
    }
    /// A column of the table at alias `n`, as SQL. A custom field that counts or sums related records is worked out
    /// here, so it is always current and can be filtered, sorted and grouped like a stored one.
    fn column(&mut self, t: &Table, n: usize, c: &Col) -> R<String> {
        if c.live.is_some() { return self.source(t, &format!("t{n}"), c) }
        self.project(t, n, c, None)
    }
    fn project(&mut self, t: &Table, n: usize, c: &Col, join: Option<(&mut String, usize)>) -> R<String> {
        let Some(m) = &c.measure else { return Ok(format!("t{n}.{}", ident(&c.column))) };
        let was = std::mem::replace(&mut self.measuring, true);
        let r = self.once(format!("{}/{}", t.id, c.uuid), &c.name, |q| q.measure(t, n, c, m, join));
        self.measuring = was;
        r
    }
    /// Runs `f` unless it is already running further out, which would never end.
    fn once<T>(&mut self, key: String, name: &str, f: impl FnOnce(&mut Self) -> R<T>) -> R<T> {
        if self.active.contains(&key) { return err(format!("{name} depends on itself")) }
        // Each rule or measure can lead to others. Real applications stay far below this
        if self.active.len() >= 12 { return err(format!("{name} is nested too deeply")) }
        self.active.push(key);
        let r = f(self);
        self.active.pop();
        r
    }
    fn measure(&mut self, t: &Table, n: usize, c: &Col, m: &Arc<papillon_expr::Expr>, join: Option<(&mut String, usize)>) -> R<String> {
        let Some(reader) = self.reader else { return err(format!("{} can't be used here: it is worked out from related records", c.name)) };
        let m = papillon_expr::Ctx::new(reader).eval(m, &papillon_expr::Env::root())?;
        let get = |k: &str| m.field(k).cloned().unwrap_or(Value::Null);
        let (rels, col) = self.field(t, &get("field"))?;
        let [rel] = &rels[..] else { return err(format!("{} must measure records one relationship away", c.name)) };
        if col.calc.is_some() && col.live.is_none() { return err(format!("{} measures another custom field, which isn't supported yet", c.name)) }
        let (to, a, b) = self.hop(t, rel)?;
        // Uncorrelated, like a row rule, so the filter's aliases can't be confused with the outer query's
        let mut only = vec![];
        only.extend(self.guard(&to, 0)?);
        only.extend(self.filter(&to, &get("filters"), false)?);
        let k = ident(&to.key()?.column);
        let source = if join.is_some() { "t0".to_string() } else { format!("m{n}") };
        let x = self.source(&to, &source, &col)?;
        let a = self.source(t, &format!("t{n}"), &a)?;
        let b = self.source(&to, &source, &b)?;
        let function = get("function").to_text().to_uppercase();
        let x = match function.as_str() {
            "COUNT" => format!("count({x})"), "DISTINCT_COUNT" => format!("count(distinct {x})"),
            f @ ("SUM" | "AVG" | "MIN" | "MAX") => format!("{}({x})", f.to_lowercase()),
            f => return err(format!("Unknown aggregation {f}")),
        };
        // Sorting needs a value for every parent before LIMIT. Group each measure
        // independently so a second relationship cannot multiply the first count.
        if let Some((joins, i)) = join {
            let filter = if only.is_empty() { String::new() } else { format!("where {}", only.join(" and ")) };
            joins.push_str(&format!(" left join (select {b} k, {x} v from {} t0 {filter} group by 1) agg{i} on agg{i}.k = {a}", to.sql()));
            let v = if matches!(function.as_str(), "COUNT" | "DISTINCT_COUNT") { format!("coalesce(agg{i}.v, 0)") } else { format!("agg{i}.v") };
            return Ok(format!("({v})::{}", pg(&c.ty)))
        }
        let only = if only.is_empty() { String::new() } else { format!(" and m{n}.{k} in (select t0.{k} from {} t0 where {})", to.sql(), only.join(" and ")) };
        Ok(format!("(select ({x})::{} from {} m{n} where {b} = {a}{only})", pg(&c.ty), to.sql()))
    }
    /// Every column of the table at alias 0, as text. A measure over something this person can't see reads as empty.
    fn columns(&mut self, t: &Table, sorted: &[(String, String)]) -> Vec<String> {
        t.cols.iter().map(|c| {
            if let Some((_, x)) = sorted.iter().find(|(name, _)| name == &c.name) { return format!("{x}::text") }
            let held = self.args.len();
            self.project(t, 0, c, None).unwrap_or_else(|_| { self.live.retain(|l| l.index < held); self.args.truncate(held); "null".into() }) + "::text"
        }).collect()
    }
    /// The condition that keeps a table's rows to those this person may see, for the table at alias `n`.
    fn guard(&mut self, t: &Table, n: usize) -> R<Option<String>> {
        let Some(rt) = &t.rt else { return Ok(None) };
        let Some(g) = self.guards.get(&rt.uuid).cloned() else { return Ok(None) };
        let sql = match g {
            Guard::Nothing => "false".to_string(),
            // Record-level rules may use fields hidden from this person
            Guard::Matching(fs) => {
                let full = Table::record(self.reg, rt).unwrap_or_else(|_| t.clone());
                let was = std::mem::replace(&mut self.guarding, true);
                let v = self.once(rt.uuid.clone(), &format!("The record security of {}", rt.name), |q| fs.iter().map(|f| Ok(q.filter(&full, f, false)?.unwrap_or_else(|| "true".into()))).collect::<R<Vec<_>>>());
                self.guarding = was;
                let rule = v?.join(" or ");
                // A concurrent insert or update cannot get through a null
                // test on a value calculated for an older row.
                // Nor can a row whose own value couldn't be worked out.
                if let Some(l) = self.live.iter_mut().find(|l| l.security() && l.table.id == full.id) {
                    // The rows a measure reads aren't the ones the query was narrowed to, so only the first use may be
                    l.wide |= std::mem::replace(&mut l.guarded, true);
                    format!("(case when (select ${}::text::jsonb) ? md5(t0::text) then ({rule}) else false end)", l.index + 1)
                } else { format!("({rule})") }
            }
        };
        if n == 0 { return Ok(Some(sql)) }
        // A related guard also uses alias t0 inside its own subquery.
        for l in &mut self.live {
            if l.security() && l.table.id == t.id { l.wide = true }
        }
        // An uncorrelated subquery, so the rule's own aliases can't be confused with the outer query's
        let k = ident(&t.key()?.column);
        Ok(Some(format!("t{n}.{k} in (select t0.{k} from {} t0 where {sql})", t.sql())))
    }
    fn search(&mut self, t: &Table, s: &str) -> String {
        let mut fields = vec![];
        let mut numbers = vec![];
        let numeric = s.bytes().all(|b| b.is_ascii_digit() || b == b'-');
        for col in t.cols.iter().filter(|x| x.live.is_none() && x.measure.is_none()) {
            let field = format!("t0.{}", ident(&col.column));
            match pg(&col.ty) {
                "bigint" if !numeric => numbers.push(field),
                "text" | "bigint" => fields.push(field),
                _ => (),
            }
        }
        if fields.is_empty() && numbers.is_empty() { return "false".into() }
        self.args.push(Some(format!("%{}%", s.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"))));
        let n = self.args.len();
        // A separator absent from the needle prevents matches spanning
        // columns. Keep each group below PostgreSQL's argument limit.
        let width = if s.contains('\x01') { 1 } else { 64 };
        let like = |chunk: &[String]| {
            let columns = chunk.join("::text, ") + "::text";
            let text = if chunk.len() == 1 { columns } else { format!("concat_ws(chr(1), {columns})") };
            format!("{text} ilike ${n}::text")
        };
        // A common title match can skip the other fields entirely.
        let mut tests = vec![];
        let first = usize::from(!numeric && !fields.is_empty());
        if first > 0 { tests.push(like(&fields[..first])); }
        tests.extend(fields[first..].chunks(width).map(like));
        // Don't format integers for a nonnumeric search. An external
        // table or view can differ from the declared type, so check it too.
        for chunk in numbers.chunks(width) {
            let other = chunk.iter().map(|x| format!("pg_typeof({x}) <> 'bigint'::regtype")).collect::<Vec<_>>();
            tests.push(format!("(({}) and {})", other.join(" or "), like(chunk)));
        }
        format!("({})", tests.join(" or "))
    }
    fn arg(&mut self, v: &Value, ty: &str) -> R<String> { self.args.push(bind(v, ty)?); Ok(format!("${}::text::{}", self.args.len(), pg(ty))) }

    /// Resolves a field reference to (relationships to follow, column, owning table).
    fn field(&self, t: &Table, f: &Value) -> R<(Vec<J>, Col)> {
        if let Value::Obj(o) = f {
            if o.kind != "recordField" { return err("Expected a record field here") }
            let (root, rels, fld) = self.reg.field(&o.id).ok_or_else(|| ExprError::new("This record field no longer exists"))?;
            if t.rt.as_ref().is_some_and(|r| r.uuid != root.uuid) { return err(format!("This field belongs to {}, not the record type being queried", root.name)) }
            let owner = match rels.last() { Some(r) => { let o = Table::record(self.reg, &self.reg.get(r["target"].as_str().unwrap_or("")).ok_or_else(|| ExprError::new("A related record type is missing"))?)?; self.guards.strip(o) }, None => t.clone() };
            let fu = fld.as_ref().and_then(|x| x["uuid"].as_str()).unwrap_or("");
            return Ok((rels, owner.col(fu).map_err(|_| ExprError::new("This field can't be used to filter or sort"))?.stored()?.clone()));
        }
        Ok((vec![], t.col(&f.to_text())?.stored()?.clone()))
    }
    /// Whether a field reference names a field that field-level security hides from this person.
    fn hidden_field(&self, f: &Value) -> bool {
        let Value::Obj(o) = f else { return false };
        let Some((root, rels, Some(fld))) = self.reg.field(&o.id) else { return false };
        let owner = rels.last().and_then(|r| r["target"].as_str()).unwrap_or(&root.uuid).to_string();
        if self.guards.hidden.get(&owner).is_some_and(|h| fld["name"].as_str().is_some_and(|n| h.contains(n))) { return true }
        let Some(rt) = self.reg.get(&owner) else { return false };
        Table::record(self.reg, &rt).ok().is_some_and(|t| { let n = fld["name"].as_str().unwrap_or(""); t.cols.iter().any(|c| c.name == n && (self.guards.hidden_columns.contains(&(t.name.clone(), c.column.to_lowercase())) || c.calc.is_some() && t.cols.len() != self.guards.strip(t.clone()).cols.len())) })
    }
    /// The table at the end of these relationships.
    fn owner(&self, t: &Table, rels: &[J]) -> R<Table> { let mut at = t.clone(); for r in rels { at = self.hop(&at, r)?.0 } Ok(at) }
    fn hop(&self, from: &Table, r: &J) -> R<(Table, Col, Col)> {
        let to = Table::record(self.reg, &self.reg.get(r["target"].as_str().unwrap_or("")).ok_or_else(|| ExprError::new("A related record type is missing"))?)?;
        // A row rule may use its own record type's hidden fields, never another type's
        let to = self.guards.strip(to);
        let (a, b) = (from.col(r["from"].as_str().unwrap_or(""))?.stored()?.clone(), to.col(r["to"].as_str().unwrap_or(""))?.stored()?.clone());
        Ok((to, a, b))
    }
    fn link(&mut self, t: &Table, alias: usize, r: &J) -> R<(Table, String)> {
        let (to, a, b) = self.hop(t, r)?;
        let left = self.source(t, &format!("t{alias}"), &a)?;
        let right = self.source(&to, &format!("t{}", alias+1), &b)?;
        let guard = self.guard_on(&to, alias+1)?;
        Ok((to, format!("{right} = {left}{guard}")))
    }
    /// A sort can take the first visible child in sort order. Other
    /// scalar contexts require a to-one relationship at every hop.
    fn scalar(&mut self, t: &Table, alias: usize, rels: &[J], c: &Col, order: Option<&str>) -> R<String> {
        let Some((r, rest)) = rels.split_first() else { return self.column(t, alias, c) };
        let sort = if r["type"].as_str().is_some_and(|k| k.ends_with("TO_MANY")) {
            let direction = order.ok_or_else(|| ExprError::new("This needs a single value per row, but the relationship can lead to many records"))?;
            format!(" order by 1 {direction}")
        } else { String::new() };
        let (to, link) = self.link(t, alias, r)?;
        Ok(format!("(select {} from {} t{n} where {link}{sort} limit 1)", self.scalar(&to, alias + 1, rest, c, order)?, to.sql(), n = alias + 1))
    }
    /// `" and <guard>"`, or nothing
    fn guard_on(&mut self, t: &Table, n: usize) -> R<String> { Ok(self.guard(t, n)?.map(|g| format!(" and {g}")).unwrap_or_default()) }
    // Keep each measure correlated to its parent. Joining two independent
    // collections in the outer query would multiply both measures.
    fn children(&mut self, t: &Table, rels: &[J], col: &Col) -> R<(String, String)> {
        let mut parent = t.clone();
        let mut tables = vec![];
        let mut conditions = vec![];
        for (i, rel) in rels.iter().enumerate() {
            let (to, link) = self.link(&parent, i, rel)?;
            let n = i + 1;
            tables.push(format!("{} t{n}", to.sql()));
            conditions.push(link);
            parent = to;
        }
        Ok((self.column(&parent, rels.len(), col)?,
            format!("{} where {}", tables.join(", "), conditions.join(" and "))))
    }
    fn cond(&mut self, t: &Table, alias: usize, rels: &[J], f: &mut dyn FnMut(&mut Self, &Table, usize) -> R<String>) -> R<String> {
        let Some((r, rest)) = rels.split_first() else { return f(self, t, alias) };
        let (to, link) = self.link(t, alias, r)?;
        let inner = self.cond(&to, alias + 1, rest, f)?;
        Ok(format!("exists (select 1 from {} t{n} where {link} and {inner})", to.sql(), n = alias + 1))
    }
    fn filter(&mut self, t: &Table, f: &Value, skip_empty: bool) -> R<Option<String>> {
        self.filter_at(t, f, skip_empty, &[], &[])
    }
    // Only sibling fields of this measure bind to its current item.
    // Unrelated collections still use their own guarded EXISTS.
    fn filter_at(&mut self, t: &Table, f: &Value, skip_empty: bool, items: &[J], list: &[String]) -> R<Option<String>> {
        let get = |k: &str| f.field(k).cloned().unwrap_or(Value::Null);
        match f {
            Value::Null => Ok(None),
            Value::List(l) => { let mut v = vec![]; for x in l.iter() { v.extend(self.filter_at(t, x, skip_empty, items, list)?) } Ok((!v.is_empty()).then(|| format!("({})", v.join(" and ")))) }
            _ if get("#t").to_text() == "queryLogicalExpression" => {
                let skip = skip_empty || get("ignoreFiltersWithEmptyValues").truthy();
                let mut v = vec![];
                for k in ["filters", "logicalExpressions"] { for x in get(k).items() {
                    // A search looks only in the fields this person sees. The rule below would match every row
                    if get("#search").truthy() && self.hidden_field(x.field("field").unwrap_or(&Value::Null)) { continue }
                    v.extend(self.filter_at(t, &x, skip, items, list)?)
                } }
                if v.is_empty() && get("#search").truthy() { return Ok(Some("false".into())) }
                let (j, not) = match get("operator").to_text().to_uppercase().as_str() { "OR" => (" or ", false), "AND" | "" => (" and ", false), "NAND" => (" and ", true), o => return err(format!("Unknown logical operator {o}")) };
                Ok((!v.is_empty()).then(|| format!("{}({})", if not { "not " } else { "" }, v.join(j))))
            }
            _ => {
                if f.field("applyWhen").is_some_and(|w| !w.truthy()) { return Ok(None) }
                let op = get("operator").to_text().to_lowercase();
                let v = get("value");
                let unary = matches!(op.as_str(), "is null" | "not null");
                if v.is_empty() && !unary {
                    if skip_empty { return Ok(None) }
                    // Never broaden a row rule with a missing input. In a record
                    // query, an explicit empty set contains no keys.
                    if t.rt.is_some() && !self.guarding && matches!(&v, Value::List(l) if l.is_empty()) {
                        if op == "in" { return Ok(Some("false".into())) }
                        if op == "not in" { return Ok(Some("true".into())) }
                    }
                    return err(format!("The filter on {} has no value. Use applyWhen, or “is null”", if let Value::Obj(_) = get("field") { "this record field".into() } else { get("field").to_text() }))
                }
                let compare = |q: &mut Self, x: String, ty: &str, op: &str| -> R<String> {
                    // PostgreSQL orders booleans and can stringify any column.
                    // Neither is a valid comparison for a typed query filter.
                    let valid = match op {
                        ">" | ">=" | "<" | "<=" | "between" => pg(ty) != "boolean",
                        "includes" | "not includes" | "starts with" | "not starts with" | "ends with" | "not ends with" =>
                            !matches!(pg(ty), "boolean" | "date" | "timestamp" | "time"),
                        _ => true,
                    };
                    if !valid { return err(format!("Cannot use “{op}” on {}", short(ty))) }
                    let like = |q: &mut Self, pre: &str, post: &str| -> R<String> { let e = v.to_text().replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"); q.args.push(Some(format!("{pre}{e}{post}"))); Ok(format!("{x}::text ilike ${}::text", q.args.len())) };
                    Ok(match op {
                        "=" | "<>" | "<" | ">" | "<=" | ">=" => { let a = q.arg(&v, ty)?; if op == "<>" { format!("{x} is distinct from {a}") } else { format!("{x} {op} {a}") } }
                        "in" | "not in" => {
                            // A null in SQL NOT IN would veto every nonmatching key.
                            let mut a = vec![];
                            // A loop inside a loop gives lists in a list
                            for i in v.flattened()? {
                                if t.rt.is_some() && !q.guarding && i.is_null() { continue }
                                a.push(q.arg(&i, ty)?)
                            }
                            let nulls = if op == "not in" { format!(" or {x} is null") } else { String::new() };
                            format!("({x} {op} ({}){nulls})", a.join(", "))
                        }
                        "between" => { let i = v.items(); if i.len() != 2 { return err("“between” needs exactly two values") } format!("{x} between {} and {}", q.arg(&i[0], ty)?, q.arg(&i[1], ty)?) }
                        "is null" => format!("{x} is null"), "not null" => format!("{x} is not null"),
                        "starts with" => like(q, "", "%")?, "ends with" => like(q, "%", "")?, "includes" | "search" => like(q, "%", "%")?,
                        "not starts with" => format!("not {}", like(q, "", "%")?), "not ends with" => format!("not {}", like(q, "%", "")?), "not includes" => format!("not {}", like(q, "%", "%")?),
                        o => return err(format!("Unknown filter operator “{o}”")),
                    })
                };
                let test = |q: &mut Self, x, ty: &str| compare(q, x, ty, &op);
                let field = get("field");
                // A condition on a field hidden from this person holds for every row, so the result can't depend on the hidden value
                if !self.guarding && self.hidden_field(&field) {
                    // Leaving a condition out of a total would show a different total
                    if self.measuring { return err("This total uses a field you can't see") }
                    return Ok(Some("true".into()))
                }
                let embedded = if t.entity_path(&field.to_text()) {
                    let path = EntityPath::resolve(self.reg, t, &field.to_text())?;
                    let (x, tables) = path.sql(self)?;
                    if tables.is_empty() || tables == list { return test(self, x, &path.ty).map(Some) }
                    Some((x, tables.join(" cross join lateral "), path.ty))
                } else { None };
                let condition = {
                    let (neg, inner) = match op.as_str() {
                        // "None of the elements", the same for every negative operator
                        "<>" => ("not ", "="), "not in" => ("not ", "in"), "is null" => ("not ", "not null"),
                        "not starts with" => ("not ", "starts with"), "not ends with" => ("not ", "ends with"), "not includes" => ("not ", "includes"),
                        other => ("", other),
                    };
                    let exists = if let Some((x, from, ty)) = embedded {
                        let predicate = compare(self, x, &ty, inner)?;
                        format!("exists (select 1 from {from} where {predicate})")
                    } else {
                        let (rels, col) = self.field(t, &field)?;
                        if !items.is_empty() && rels == items {
                            let owner = self.owner(t, &rels)?;
                            let x = self.column(&owner, rels.len(), &col)?;
                            return test(self, x, &col.ty).map(Some)
                        }
                        if rels.iter().all(|r| !r["type"].as_str().unwrap_or("").ends_with("TO_MANY")) {
                            let x = self.scalar(t, 0, &rels, &col, None)?;
                            return test(self, x, &col.ty).map(Some)
                        }
                        self.cond(t, 0, &rels, &mut |q, owner, n| { let x = q.column(owner, n, &col)?; compare(q, x, &col.ty, inner) })?
                    };
                    format!("{neg}{exists}")
                };
                Ok(Some(condition))
            }
        }
    }
}

fn run(c: &mut impl GenericClient, sql: &str, args: &[Option<String>]) -> R<Vec<postgres::Row>> {
    let p: Vec<&(dyn postgres::types::ToSql + Sync)> = args.iter().map(|a| a as _).collect();
    c.query(sql, &p).map_err(db)
}

// Entity queries run on the host. Record queries use its restricted reader.
pub(crate) trait QueryReader: papillon_expr::Host {
    #[cfg(not(target_arch = "wasm32"))]
    fn entity_max_kb(&self, _c: &mut postgres::Client) -> R<u32> { err("An entity query needs the application host") }
}
impl QueryReader for crate::host::Reader<'_> {}
impl QueryReader for crate::host::PHost<'_> {
    #[cfg(not(target_arch = "wasm32"))]
    fn entity_max_kb(&self, c: &mut postgres::Client) -> R<u32> {
        let value = self.app.cfg.effective_on(c, "query.max-kb").map_err(|e| ExprError::new(e.to_string()))?;
        value.parse().map_err(|_| ExprError::new("query.max-kb must be a whole number above 0"))
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn add_row(held: &mut u64, bytes: usize, fields: usize, max_kb: u32) -> R<()> {
    // Each decoded field also carries its name and a slot in the row.
    *held += bytes as u64 + fields as u64 * 130;
    if *held > u64::from(max_kb) * 1024 {
        let limit = papillon_expr::functions::group_thousands(&max_kb.to_string());
        return err(format!("This query returns more than {limit} KiB (query.max-kb). Use a smaller batch size, filter it or aggregate it"))
    }
    Ok(())
}

// Stream one ordered result, so inserts cannot move a row across page boundaries.
// Decode as rows arrive instead of holding a second copy of a large report.
fn read_rows<T>(c: &mut impl GenericClient, sql: &str, args: &[Option<String>], max_kb: Option<u32>, decode: impl FnMut(&postgres::Row) -> T) -> R<Vec<T>> {
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(max_kb) = max_kb {
        let mut decode = decode;
        use postgres::fallible_iterator::FallibleIterator;
        let mut rows = c.query_raw(sql, args.iter()).map_err(db)?;
        let (mut out, mut held) = (vec![], 0);
        while let Some(row) = rows.next().map_err(db)? {
            add_row(&mut held, row.raw_size_bytes(), row.len(), max_kb)?;
            out.push(decode(&row));
        }
        return Ok(out)
    }
    Ok(run(c, sql, args)?.iter().map(decode).collect())
}

fn history_size(batch: Option<i64>) -> i64 {
    match batch {
        None | Some(-1) => 100,
        Some(size) => size,
    }
}

fn row_limit(entity: bool, batch: i64) -> String {
    match batch {
        -1 if entity => "all".into(),
        0..=10_000 => batch.to_string(),
        _ => "10000".into(),
    }
}

/// Whether every stored column of a record type is a field of this data type, without counting underscores. An
/// unrelated application can own a table with the same name.
pub fn alike(record: &J, datatype: &J) -> bool {
    let plain = |v: &J| v.as_str().map(|c| c.replace('_', "").to_lowercase());
    let fields = |d: &J| d["fields"].as_array().cloned().unwrap_or_default();
    let own: Vec<_> = fields(datatype).iter().filter_map(|f| plain(&f["column"]).or_else(|| plain(&f["name"]))).collect();
    let cols: Vec<_> = fields(record).iter().filter(|f| f["custom"] != true).filter_map(|f| plain(&f["column"])).collect();
    !cols.is_empty() && cols.iter().all(|c| own.contains(c))
}
/// The stored columns alone. A field measured from related records isn't stored.
fn stored(t: &Table) -> Vec<String> { t.cols.iter().map(|x| if x.measure.is_some() { "null::text".into() } else { format!("t0.{}::text", ident(&x.column)) }).collect() }
fn rows(c: &mut impl GenericClient, t: &Table, cols: &[String], tail: &str, args: &[Option<String>], max_kb: Option<u32>) -> R<Vec<Fields>> {
    if cols.is_empty() { return err(format!("{} has no fields", t.name)) }
    read_rows(c, &format!("select {} from {} t0 {tail}", cols.join(", "), t.sql()), args, max_kb, |r|
        t.cols.iter().enumerate().map(|(i, x)| (x.name.clone(), read(r.get(i), &x.ty))).collect())
}

/// The most rows whose read-time fields are worked out so one query can filter, sort or group by them.
const CURRENT: usize = 100_000;
const LIVE_BATCH: usize = 256;
const LIVE_BYTES: usize = 16 << 20;
// A debug build, as the tests use, works these out several times slower
const LIVE_SECONDS: u64 = if cfg!(debug_assertions) { 60 } else { 15 };

// One admission per query, including its related pages. The browser runs
// synchronously on one thread and never has to wait for another reader.
struct Slots {
    free: std::sync::Mutex<usize>,
    ready: std::sync::Condvar,
}
impl Slots {
    fn new(pool: usize) -> Self {
        Self { free: std::sync::Mutex::new((pool / 4).max(1)), ready: std::sync::Condvar::new() }
    }
    fn acquire(&self, _wait: std::time::Duration) -> Option<Permit<'_>> {
        let mut free = self.free.lock().unwrap();
        #[cfg(not(target_arch = "wasm32"))]
        if *free == 0 {
            free = self.ready.wait_timeout_while(free, _wait, |n| *n == 0).unwrap().0;
        }
        if *free == 0 { return None }
        *free -= 1;
        Some(Permit(self))
    }
}
struct Permit<'a>(&'a Slots);
impl Drop for Permit<'_> {
    fn drop(&mut self) {
        *self.0.free.lock().unwrap() += 1;
        self.0.ready.notify_one();
    }
}
static LIVE_SLOTS: std::sync::OnceLock<Slots> = std::sync::OnceLock::new();
pub fn live_pool(pool: usize) { LIVE_SLOTS.get_or_init(|| Slots::new(pool)); }

// SQL predicates, sorts and aggregations need values before paging. Reserve
// one parameter per record type as SQL is built, including inside row rules.
// Projection alone stays cheap: refresh just the page after reading it.
struct Live {
    table: Table,
    index: usize,
    /// A failure in any of these fields excludes the row, even on a null test.
    required: std::collections::HashSet<String>,
    /// The fields asked for, including any used only for sorting or totals
    used: std::collections::HashSet<String>,
    /// Asked for through a relationship too, so any row of the table may be needed
    wide: bool,
    /// A row rule on this table has been written out already
    guarded: bool,
}

impl Q<'_> {
    fn source(&mut self, t: &Table, alias: &str, col: &Col) -> R<String> {
        if col.live.is_none() { return Ok(format!("{alias}.{}", ident(&col.column))) }
        // A grouped measure can also name its child t0.
        let wide = alias != "t0" || self.measuring;
        // Direct filters, sorts and totals can read the same map that
        // guard() already requires for this row. Never make a failure in a
        // sort field count as a failed rule. Related aliases can need rows
        // outside the root filter and keep their own lookup.
        let i = self.live.iter().position(|l| l.table.id == t.id &&
            (l.security() == self.guarding || !self.guarding && !wide && !l.wide))
            .unwrap_or_else(|| {
                let index = self.args.len();
                self.args.push(None);
                self.live.push(Live { table: t.clone(), index, required: Default::default(), used: Default::default(), wide, guarded: false });
                self.live.len()-1
            });
        let lookup = &mut self.live[i];
        lookup.used.insert(col.name.clone());
        if self.guarding { lookup.required.insert(col.name.clone()); }
        lookup.wide |= wide;
        let slot = t.cols.iter().filter(|c| c.live.is_some()).position(|c| c.name == col.name)
            .ok_or_else(|| ExprError::new("Unknown calculated field"))?;
        // An uncorrelated subquery parses the parameter once. A SQL null
        // parameter means the whole table exceeded the calculation limit.
        let p = lookup.index + 1;
        // guard() wraps this row's predicates in a membership check. Only
        // related lookups need pp_current to raise on a missing fingerprint.
        if lookup.security() && alias == "t0" && (!self.guarding || self.active.last() == Some(&t.id)) {
            return Ok(format!("((select ${p}::text::jsonb) -> md5(t0::text) ->> {slot})::{}", pg(&col.ty)))
        }
        if self.guarding { return Ok(format!("pp_current((select ${p}::text::jsonb), md5({alias}::text), {slot})::{}", pg(&col.ty))) }
        let key = format!("{alias}.{}::text", ident(&t.key()?.column));
        Ok(format!("(case when ${p}::text is null then {alias}.{} else ((select ${p}::text::jsonb) -> {key} ->> {slot})::{} end)", ident(&col.column), pg(&col.ty)))
    }

    // Split conjunctions only. A mixed OR or NAND must survive intact.
    // Compile with the normal filter rules and a separate set of arguments.
    fn narrow(&mut self, t: &Table, f: &Value, skip: bool, out: &mut Vec<String>) -> R<()> {
        if let Value::List(items) = f {
            for x in items.iter() { self.narrow(t, x, skip, out)? }
        } else if f.field("#t").is_some_and(|v| v.to_text() == "queryLogicalExpression") {
            let op = f.field("operator").map(Value::to_text).unwrap_or_default();
            if op.is_empty() || op.eq_ignore_ascii_case("AND") {
                let skip = skip || f.field("ignoreFiltersWithEmptyValues").is_some_and(Value::truthy);
                for k in ["filters", "logicalExpressions"] {
                    if let Some(x) = f.field(k) { self.narrow(t, x, skip, out)? }
                }
            } else if self.local_filter(t, f) {
                out.extend(self.filter(t, f, skip)?);
            }
        } else if self.local_filter(t, f) {
            out.extend(self.filter(t, f, skip)?);
        }
        Ok(())
    }

    fn local_filter(&self, t: &Table, f: &Value) -> bool {
        if f.is_null() { return true }
        if let Value::List(items) = f { return items.iter().all(|x| self.local_filter(t, x)) }
        if f.field("#t").is_some_and(|v| v.to_text() == "queryLogicalExpression") {
            return ["filters","logicalExpressions"].iter().all(|k| f.field(k).is_none_or(|x| self.local_filter(t,x)))
        }
        f.field("field").is_some_and(|field| self.field(t,field).is_ok_and(|(rels,col)|
            rels.is_empty() && col.live.is_none() && !col.measured()))
    }

    fn prepare_live(&mut self, c: &mut impl GenericClient) -> R<()> {
        if self.live.is_empty() { return Ok(()) }
        self.prepare_until(c, &mut LiveBudget::new())
    }

    fn prepare_until(&mut self, c: &mut impl GenericClient, budget: &mut LiveBudget) -> R<()> {
        for l in &self.live {
            // What a rule rests on is worked out as strictly as the rule itself
            let strict = budget.strict || l.security();
            if !budget.admit(strict)? { continue }
            let t = &l.table;
            let reader = self.reader.ok_or_else(|| ExprError::new("Missing record reader"))?;
            let mut q = Q::new(self.reg, self.guards, self.reader);
            let mut g = String::new();
            if let Some((_, sql, args)) = self.only.as_ref().filter(|(id,_,_)| !l.wide && *id == t.id) {
                q.args = args.clone();
                q.only = self.only.clone();
                g = format!(" and ({sql})");
            }
            // A row rule needs candidates before the rule can run. Ordinary
            // calculations see only rows admitted by the current rule.
            if !l.security() { g += &q.guard_on(t, 0)? }
            let counted = q.args.len();
            let measured = t.cols.iter().any(|col| l.used.contains(&col.name) && col.live.as_ref().is_some_and(|x| x.2.measured));
            let columns = if measured { q.columns(t, &[]) } else { stored(t) };
            let outer = std::mem::replace(&mut budget.strict, strict);
            let done = q.prepare_until(c, budget);
            budget.strict = outer;
            done?;
            if !budget.admit(strict)? { continue }
            let tail = format!("from {} t0 where true{g} limit {}", t.sql(), CURRENT + 1);
            if run(c, &format!("select count(*) from (select 1 {tail}) x"), &q.args[..counted])?[0].get::<_, i64>(0) > CURRENT as i64 {
                if strict { return err(format!("A row rule uses a field of {} that is worked out while reading, which is limited to {CURRENT} records. Filter the records first, or use a stored field in the rule", t.name)) }
                continue
            }
            let key = if l.security() { "md5(t0::text)".into() } else { format!("t0.{}::text", ident(&t.key()?.column)) };
            let sql = format!("select {key}, {} {tail}", columns.join(", "));
            match l.calculate(c, &sql, &q.args, reader, budget) {
                Err(_) if !strict && budget.spent => budget.spent = false,
                done => self.args[l.index] = done?,
            }
        }
        Ok(())
    }
}

// Nested guards and measures share the same deadline and encoded size limit.
struct LiveBudget {
    start: std::time::Instant,
    remaining: usize,
    permit: Option<Permit<'static>>,
    busy: bool,
    /// Working out what a row rule rests on: never fall back on saved values
    strict: bool,
    /// Set when the budget, and not the data, stopped the work
    spent: bool,
}
impl LiveBudget {
    fn new() -> Self { Self { start: std::time::Instant::now(), remaining: LIVE_BYTES, permit: None, busy: false, strict: false, spent: false } }
    /// Lets others have a turn while the database runs the query itself. The next calculation asks for one again
    fn rest(&mut self) { self.permit = None }
    fn admit(&mut self, security: bool) -> R<bool> {
        self.try_slots(security, LIVE_SLOTS.get_or_init(|| Slots::new(16)))
    }
    fn try_slots(&mut self, security: bool, slots: &'static Slots) -> R<bool> {
        // Without a turn an ordinary field shows the value last saved. A rule has nothing to fall back on, so it waits longer
        if self.permit.is_none() && (security || !self.busy) {
            self.permit = slots.acquire(std::time::Duration::from_millis(if security { 2000 } else { 75 }));
            self.busy = self.permit.is_none();
        }
        if self.busy {
            if security { return err("Calculated fields are busy. Try again") }
            return Ok(false)
        }
        if security { self.check()?; Ok(true) } else { Ok(self.check().is_ok()) }
    }
    fn project(&mut self, t: &Table, ctx: &papillon_expr::Ctx, rows: &mut [Fields]) -> R<()> {
        if rows.is_empty() || !t.cols.iter().any(|c| c.live.is_some()) || !self.admit(false)? { return Ok(()) }
        // Don't publish half a dependency chain when time runs out.
        for chunk in rows.chunks_mut(LIVE_BATCH) {
            let mut current = chunk.to_vec();
            match t.refresh(ctx, &mut current, self) {
                Err(_) if self.spent => break,
                result => { result?; chunk.swap_with_slice(&mut current); }
            }
        }
        self.rest();
        Ok(())
    }
    fn stop(&mut self, why: String) -> R<()> { self.spent = true; err(why) }
    fn charge(&mut self, bytes: usize) -> R<()> {
        match self.remaining.checked_sub(bytes) {
            Some(left) => self.remaining = left,
            None => return self.stop("Current fields exceed 16 MiB. Filter the records first".into()),
        }
        self.check()
    }
    fn check(&mut self) -> R<()> {
        if self.start.elapsed().as_secs() < LIVE_SECONDS { return Ok(()) }
        self.stop(format!("Calculating current fields took longer than {} seconds. Filter the records first", LIVE_SECONDS))
    }
}

impl Live {
    fn security(&self) -> bool { !self.required.is_empty() }

    fn calculate(&self, c: &mut impl GenericClient, sql: &str, args: &[Option<String>],
        reader: &dyn papillon_expr::Host, budget: &mut LiveBudget) -> R<Option<String>> {
        let t = &self.table;
        let ctx = papillon_expr::Ctx::new(reader);
        budget.charge(2)?; // opening and closing braces
        let mut data = String::from("{");
        let mut keys = Vec::new();
        let mut rows = Vec::new();
        let mut count = 0;
        let mut held = 0;
        // Encode into the parameter as we go. Keep slot numbers stable but
        // don't copy unrelated calculated values into the lookup.
        let live: Vec<_> = t.cols.iter().filter(|col| col.live.is_some()).collect();
        // A short input can expand into a long calculated string. Limit the
        // number held before encoding and charging them to the query.
        let batch = if live.iter().any(|col| pg(&col.ty) == "text") { 8 } else { LIVE_BATCH };
        let slots = live.iter().rposition(|col| self.used.contains(&col.name))
            .ok_or_else(|| ExprError::new("Unknown calculated field"))? + 1;
        let mut flush = |keys: &mut Vec<String>, rows: &mut Vec<Fields>| -> R<()> {
            budget.check()?;
            let old = t.refresh(&ctx, rows, budget)?;
            if ctx.spent() { return budget.stop(format!("The calculated fields on {} take too much work. Filter the records first", t.name)) }
            for (n,(key,r)) in keys.drain(..).zip(rows.drain(..)).enumerate() {
                if !old.is_empty() && self.required.iter().any(|f| old.contains(&(n, f.clone()))) { continue }
                let before = data.len();
                if before > 1 { data.push(',') }
                data.push_str(&J::String(key).to_string());
                data.push_str(":[");
                for (i,col) in live[..slots].iter().enumerate() {
                    if i > 0 { data.push(',') }
                    if self.used.contains(&col.name) {
                        if let Some(s) = bind(&r[&col.name], &col.ty)? {
                            data.push_str(&J::String(s).to_string());
                            continue
                        }
                    }
                    data.push_str("null");
                }
                data.push(']');
                budget.charge(data.len() - before)?;
            }
            budget.check()
        };
        let mut push = |row: postgres::Row| -> R<()> {
            count += 1;
            if count > CURRENT { return err("Records changed during calculation. Try again") }
            keys.push(row.get::<_, Option<String>>(0).ok_or_else(|| ExprError::new("Missing record key"))?);
            rows.push(t.cols.iter().enumerate().map(|(i, col)| {
                let value: Option<String> = row.get(i+1);
                held += value.as_ref().map_or(0, String::len) + 128;
                (col.name.clone(), read(value, &col.ty))
            }).collect());
            if rows.len() >= batch || held >= 2 << 20 {
                flush(&mut keys, &mut rows)?;
                held = 0;
            }
            Ok(())
        };
        #[cfg(not(target_arch = "wasm32"))]
        {
            use postgres::fallible_iterator::FallibleIterator;
            let mut stream = c.query_raw(sql, args.iter()).map_err(db)?;
            while let Some(row) = stream.next().map_err(db)? { push(row)? }
        }
        #[cfg(target_arch = "wasm32")]
        {
            // PGlite buffers a whole result per call. Keep one cursor and
            // snapshot, even if the caller has no surrounding transaction.
            let mut tx = c.client().transaction().map_err(db)?;
            run(&mut tx, &format!("declare pp_live_rows no scroll cursor for {sql}"), args)?;
            let fetch = format!("fetch {LIVE_BATCH} from pp_live_rows");
            loop {
                let chunk = run(&mut tx, &fetch, &[])?;
                if chunk.is_empty() { break }
                for row in chunk { push(row)? }
            }
            tx.batch_execute("close pp_live_rows").map_err(db)?;
            tx.commit().map_err(db)?;
        }
        flush(&mut keys, &mut rows)?;
        data.push('}');
        Ok(Some(data))
    }
}

pub fn query(c: &mut postgres::Client, reg: &Registry, t: &Table, a: &Fields, guards: &Guards, reader: &impl QueryReader) -> R<QueryResult> {
    query_rows(c, reg, t, a, guards, reader, None)
}

fn query_rows(c: &mut postgres::Client, reg: &Registry, t: &Table, a: &Fields, guards: &Guards, reader: &impl QueryReader, export_max: Option<usize>) -> R<QueryResult> {
    #[cfg(not(target_arch = "wasm32"))]
    let max_kb = if t.rt.is_none() { Some(reader.entity_max_kb(c)?) } else { None };
    #[cfg(target_arch = "wasm32")]
    let max_kb = None;
    let get = |k: &str| a.get(k).cloned().unwrap_or(Value::Null);
    let mut budget = LiveBudget::new();
    let restricted = crate::host::Reader::new(reader);
    let mut q = Q::new(reg, guards, Some(&restricted));
    let mut wh = vec![];
    wh.extend(q.guard(t, 0)?);
    // An entity has no record type. Apply every matching record policy before
    // filtering or grouping, even when its fields have different names.
    if export_max.is_some() {
        for o in reg.of("recordType").iter().filter(|o| guards.contains_key(&o.uuid)) {
            if let Ok(rt) = Table::record(reg, o) {
                if rt.name == t.name { wh.extend(q.guard(&rt, 0)?); }
            }
        }
    }
    let filters = [get("filters"), get("filter"), get("logicalExpression")];
    for f in &filters { wh.extend(q.filter(t, f, false)?) }
    let s = get("searchText").to_text();
    let searching = !s.trim().is_empty();
    if searching { wh.push(q.search(t, s.trim())); }
    if t.rt.is_some() && (!q.live.is_empty() || t.cols.iter().any(|c| c.live.is_some())) {
        let mut early = Q::new(reg, guards, Some(&restricted));
        let mut predicates = vec![];
        for f in &filters { early.narrow(t, f, false, &mut predicates)? }
        if searching { predicates.push(early.search(t, s.trim())) }
        if !predicates.is_empty() {
            q.only = Some((t.id.clone(), predicates.join(" and "), early.args));
        }
    }
    let wh = if wh.is_empty() { String::new() } else { format!("where {}", wh.join(" and ")) };
    let p = get("pagingInfo");
    let start = p.field("startIndex").and_then(|v| v.int()).unwrap_or(1);
    let batch = p.field("batchSize").and_then(|v| v.int()).unwrap_or(50);
    if t.rt.is_some() && (start < 1 || batch < -1) { return err("Use a positive startIndex and a nonnegative batchSize, or -1 for all rows") }
    let start = start.max(1);
    let count = export_max.is_none() && !matches!(get("fetchTotalCount"), Value::Bool(false));
    // One SELECT gives the export a single snapshot even inside an existing save.
    let limit = export_max.map_or_else(|| row_limit(t.rt.is_none(), batch), |max| (max + 1).to_string());
    let sorts = p.field("sort").map(|v| v.items()).unwrap_or_default();
    let dir = |s: &Value| if s.field("ascending").is_some_and(|v| v.truthy()) { "asc nulls first" } else { "desc nulls last" };

    let agg = [get("aggregation"), get("fields")].into_iter().find(|v| matches!(v.field("#t").map(|t| t.to_text()).as_deref(), Some("queryAggregation" | "aggregationFields")));
    if let Some(g) = agg {
        let (mut sel, mut groups, mut names) = (vec![], vec![], vec![]);
        let mut aliases = std::collections::HashSet::new();
        let items: Vec<Value> = ["aggregationColumns", "groupings", "measures"].iter().flat_map(|k| g.field(k).map(|v| v.items()).unwrap_or_default()).collect();
        // A collection grouping changes the unit from parent to item.
        // Resolve this before measures (entity columns can be in either order).
        let function = |x: &Value| ["function","aggregationFunction"].iter()
            .filter_map(|k| x.field(k)).find(|v| !v.is_empty()).map(|v| v.to_text().to_uppercase());
        let mut expansion = String::new();
        let mut entity = EntityGroups::default();
        let mut grouped_rels = vec![];
        let mut relationship_keys = vec![];
        let mut separate = false;
        let many = |r: &J| r["type"].as_str().is_some_and(|k| k.ends_with("TO_MANY"));
        for x in items.iter().filter(|x| function(x).is_none()) {
            let Some(field) = x.field("field") else { continue };
            if t.entity_path(&field.to_text()) {
                let path = EntityPath::resolve(reg, t, &field.to_text())?;
                let (_, tables) = path.sql(&mut q)?;
                entity.group(tables)?;
            } else {
                let (rels, _) = q.field(t, field)?;
                if !rels.iter().any(many) { continue }
                if rels == grouped_rels { continue }
                if !expansion.is_empty() { return err("Group by fields from one relationship at a time") }
                // Only the join matters here, so a measured field's own query and its values stay out
                let key = q.owner(t, &rels)?.key()?.clone();
                let (_, from) = q.children(t, &rels, &key)?;
                expansion = from;
                grouped_rels = rels;
            }
        }
        for (i, x) in items.iter().enumerate() {
            let f = |k: &str| x.field(k).cloned().unwrap_or(Value::Null);
            let field = if f("field").is_null() && function(x).as_deref() == Some("COUNT") {
                Value::text(&t.key()?.name)
            } else { f("field") };
            let mut collection = String::new();
            let mut items = vec![];
            let mut list = vec![];
            // Whether the field is one per row after grouping by a list or to-many relationship
            let mut per_item = expansion.is_empty() && entity.tables.is_empty();
            let mut once = String::new();
            let mut count_parents = false;
            let (e, ty, name) = if t.entity_path(&field.to_text()) {
                let path = EntityPath::resolve(reg, t, &field.to_text())?;
                let (e, tables) = path.sql(&mut q)?;
                once = entity.measure_filter(&tables)?;
                if tables == entity.tables { per_item = true }
                else { collection = tables.join(" cross join lateral "); }
                list = tables;
                (e, path.ty.clone(), path.leaf().to_owned())
            } else {
                let (rels, col) = q.field(t, &field)?;
                if rels.iter().any(many) { items = rels.clone() }
                let e = if !grouped_rels.is_empty() && rels == grouped_rels {
                    per_item = true;
                    let owner = q.owner(t, &rels)?;
                    q.column(&owner, rels.len(), &col)?
                } else if !items.is_empty() {
                    if !grouped_rels.is_empty() {
                        if rels.iter().zip(&grouped_rels).take_while(|(a,b)| a == b).any(|(r,_)| many(r)) {
                            return err("The grouping and measure expand different levels of the same relationship")
                        }
                        separate = true;
                        once = format!(" filter (where coalesce(t{}.\"#group_row\", 1) = 1)", grouped_rels.len());
                    }
                    let (e, from) = q.children(t, &rels, &col)?;
                    collection = from;
                    e
                } else { q.scalar(t, 0, &rels, &col, None)? };
                (e, col.ty, col.name)
            };
            let alias = if f("alias").is_empty() { name } else { f("alias").to_text() };
            if !aliases.insert(alias.to_lowercase()) {
                return err(format!("Duplicate {} alias {alias}", if t.rt.is_none() { "entity" } else { "record" }))
            }
            let fun = function(x);
            // Grouping by items repeats each parent once per item, so a parent's own field would be counted that many
            // times: count parents once each, and refuse sums and averages that can't be told apart
            let parent_level = fun.is_some() && !per_item && collection.is_empty();
            if parent_level && matches!(fun.as_deref(), Some("SUM" | "AVG")) { return err("When grouping by a list or a one-to-many relationship, sum and average fields of those items") }
            let e = match (parent_level && fun.as_deref() == Some("COUNT"), t.key()) {
                (true, Ok(k)) => { count_parents = true; format!("case when ({e}) is not null then t0.{} end", ident(&k.column)) }
                (true, Err(_)) => return err("When grouping by a list or a one-to-many relationship, count fields of those items: this table has no key to count parents by"),
                _ => e,
            };
            let filter = if fun.is_some() { q.filter_at(t, &f("filters"), false, &items, &list)?
                .map(|condition| format!(" filter (where {condition})")).unwrap_or_default() } else { String::new() };
            let (e, ty) = if !collection.is_empty() {
                let partial = |op: &str| format!("(select {op}({e}){filter} from {collection})");
                let combine = |op: &str, inner: &str| format!("{op}({}){once}", partial(inner));
                match fun.as_deref() {
                    Some("COUNT") => (format!("coalesce({},0)::bigint", combine("sum","count")), "Integer".into()),
                    Some("SUM") => (format!("({})::double precision", combine("sum","sum")), "Decimal".into()),
                    Some("AVG") => (format!("({})::double precision/nullif({},0)", combine("sum","sum"), combine("sum","count")), "Decimal".into()),
                    Some("MIN") => (combine("min","min"), ty),
                    Some("MAX") => (combine("max","max"), ty),
                    // Distinctness spans parents. Flatten the per-parent
                    // values once per group, without counting JSON nulls.
                    Some("DISTINCT_COUNT") => {
                        let arrays = format!("jsonb_agg(coalesce({},'[]'::jsonb)){once}",partial("jsonb_agg"));
                        (format!("(select count(distinct item) from jsonb_path_query({arrays}, 'strict $[*][*]'::jsonpath, '{{}}', true) item where item <> 'null'::jsonb)"), "Integer".into())
                    }
                    _ => return err("Unknown collection aggregation"),
                }
            } else { match fun.as_deref() {
                None => {
                    let iv = [f("interval"), f("groupingFunction")].into_iter().find(|v| !v.is_empty()).map(|v| v.to_text().to_uppercase()).unwrap_or_default();
                    let (e, ty) = match iv.as_str() { "" | "AUTO" => (e, ty), "YEAR" => (format!("extract(year from {e})::bigint"), "Integer".into()), "MONTH" | "MONTH_DATE" | "MONTH_TEXT" | "MONTH_SHORT_TEXT" => (format!("to_char({e}, 'YYYY-MM')"), "Text".into()), "MONTH_OF_YEAR" => (format!("extract(month from {e})::bigint"), "Integer".into()), "DATE" | "DATE_SHORT_TEXT" => (format!("({e})::date"), "Date".into()), o => return err(format!("Grouping by {o} isn't supported yet")) };
                    if !list.is_empty() { entity.keys.push(e.clone()) }
                    if !items.is_empty() { relationship_keys.push(e.clone()) }
                    groups.push((sel.len() + 1).to_string());
                    (e, ty)
                }
                Some("COUNT") if count_parents => (format!("count(distinct {e}){filter}"), "Integer".into()),
                Some("COUNT") => (format!("count({e}){filter}"), "Integer".into()), Some("DISTINCT_COUNT") => (format!("count(distinct {e}){filter}"), "Integer".into()),
                Some(x @ ("SUM" | "AVG")) => (format!("({}({e}){filter})::double precision", x.to_lowercase()), "Decimal".into()), Some(x @ ("MIN" | "MAX")) => (format!("{}({e}){filter}", x.to_lowercase()), ty),
                Some(x) => return err(format!("Unknown aggregation {x}")),
            } };
            sel.push(format!("({e})::text as a{i}"));
            names.push((alias, ty));
        }
        if sel.is_empty() { return err("This aggregation has no fields") }
        let mut ob = vec![];
        let mut ordered = std::collections::HashSet::new();
        for sort in &sorts {
            let Some(field) = sort.field("field") else { continue };
            let name = field.to_text();
            let i = names.iter().position(|(alias, _)| alias.eq_ignore_ascii_case(&name))
                .or_else(|| items.iter().position(|x| x.field("field").is_some_and(|v| v.to_text() == name)))
                .ok_or_else(|| ExprError::new("Sort by a selected grouping or measure alias"))?;
            ordered.insert(i);
            ob.push(format!("a{i}::{} {}", pg(&names[i].1), dir(sort)));
        }
        // A tied measure must not shuffle groups across page boundaries.
        for (i, (_, ty)) in names.iter().enumerate() {
            if !ordered.contains(&i) && groups.contains(&(i+1).to_string()) { ob.push(format!("a{i}::{}",pg(ty))); }
        }
        if !expansion.is_empty() && !entity.tables.is_empty() { return err("Group by fields from one list at a time") }
        let join = if expansion.is_empty() { entity.join() } else {
            // The lateral query runs once per visible parent. Keep all its items
            // for sibling measures, but take independent totals once per key.
            let n = grouped_rels.len();
            let rank = if separate { format!(", row_number() over (partition by {}) \"#group_row\"", relationship_keys.join(", ")) } else { String::new() };
            format!("left join lateral (select t{n}.*{rank} from {expansion}) t{n} on true")
        };
        let inner = format!("select {} from {} t0 {join} {wh} {}", sel.join(", "), t.sql(), if groups.is_empty() { String::new() } else { format!("group by {}", groups.join(", ")) });
        let ob = if ob.is_empty() { "a0".into() } else { ob.join(", ") };
        // Count groups in the same pass. Only an empty late page needs a second query.
        let extra = if count { ", count(*) over ()" } else { "" };
        let mut total = if count { 0 } else { -1 };
        let sql = format!("select x.*{extra} from ({inner}) x order by {ob} limit {limit} offset {}", start - 1);
        q.prepare_until(c, &mut budget)?;
        budget.rest();
        let out = read_rows(c, &sql, &q.args, max_kb, |r| {
            if count { total = r.get(names.len()); }
            Value::map(names.iter().enumerate().map(|(i, (n, ty))| (n.clone(), read(r.get(i), ty))).collect())
        })?;
        if count && out.is_empty() && (start > 1 || batch == 0) {
            total = run(c, &format!("select count(*) from ({inner}) x"), &q.args)?[0].get(0);
        }
        let columns = if export_max.is_some() { names.into_iter().map(|(n, _)| Value::text(n)).collect() } else { vec![] };
        return Ok(QueryResult { columns, rows: out, total, start, batch, ids: vec![], sort: p.field("sort").cloned().unwrap_or(Value::Null) });
    }

    let filter_args = q.args.len();
    let mut joins = String::new();
    let mut simple_sort = t.rt.is_some() && batch > 0 && !sorts.is_empty() && !t.cols.iter().any(Col::measured);
    let mut sorted = vec![];
    let mut ob = vec![];
    for s in &sorts {
        let Some(f) = s.field("field") else { continue };
        let order = dir(s);
        let expr = if t.entity_path(&f.to_text()) {
            simple_sort = false;
            let path = EntityPath::resolve(reg, t, &f.to_text())?;
            let (x, tables) = path.sql(&mut q)?;
            let from = tables.join(" cross join lateral ");
            if from.is_empty() { x } else { format!("(select {x} from {from} order by 1 {order} limit 1)") }
        } else {
            // A saved or default sort on a field hidden from this person is skipped, which reveals nothing
            if !q.guarding && q.hidden_field(f) { continue }
            let (rels, col) = q.field(t, f)?;
            simple_sort &= rels.is_empty() && !col.measured() && col.live.is_none();
            if rels.is_empty() && col.measured() {
                let x = q.project(t, 0, &col, Some((&mut joins, sorted.len())))?;
                sorted.push((col.name, x.clone()));
                x
            } else { q.scalar(t, 0, &rels, &col, Some(order))? }
        };
        ob.push(format!("{expr} {order}"));
    }
    // A final sort by key keeps pages stable
    if let Ok(k) = t.key() { ob.push(format!("t0.{}", ident(&k.column))) }
    let tail = format!("{joins} {wh} {} limit {limit} offset {}", if ob.is_empty() { String::new() } else { format!("order by {}", ob.join(", ")) }, start - 1);
    // A rare search hit can require a full scan even for the first page.
    // Get the count in that same scan, including zero hits on page one.
    let together = searching && count && batch != 0 && t.rt.is_some();
    let mut total = if count { 0 } else { -1 };
    let cols = if batch == 0 { vec![] } else { q.columns(t, &sorted) };
    q.prepare_until(c, &mut budget)?;
    budget.rest();
    let mut rs = if batch == 0 { vec![] } else {
        if together {
            // For key-ordered lists, count and page just the keys. Carrying
            // every matching wide row through the window spills to disk.
            // Recheck the predicate on the fetched rows too, since an external
            // table may not enforce the declared key.
            let sql = if let Some(key) = t.key().ok().filter(|_| sorts.is_empty() && batch > 0) {
                let k = ident(&key.column);
                let table = t.sql();
                let page = format!("select t0.{k} as id, count(*) over () as total from {table} t0 {tail}");
                // Not a join: a view's key can turn out to have several rows
                format!("with page as materialized ({page}) select {}, (select max(total) from page) from {table} t0 {wh} and t0.{k} in (select id from page) order by t0.{k}", cols.join(", "))
            } else { format!("select {}, count(*) over () from {} t0 {tail}", cols.join(", "), t.sql()) };
            read_rows(c, &sql, &q.args, max_kb, |r| {
                total = r.get(cols.len());
                t.cols.iter().enumerate().map(|(i, x)| (x.name.clone(), read(r.get(i), &x.ty))).collect()
            })?
        } else if simple_sort && !ob.is_empty() {
            // Keep native values through the sort. Otherwise PostgreSQL may
            // convert every candidate to text before discarding all but a page.
            let mut fields: Vec<_> = t.cols.iter().map(|x| ident(&x.column)).collect();
            fields.sort();
            fields.dedup();
            let page = format!("select {} from {} t0 {tail}", fields.join(", "), t.sql());
            let sql = format!("select {} from ({page}) t0 order by {}", cols.join(", "), ob.join(", "));
            read_rows(c, &sql, &q.args, max_kb, |r|
                t.cols.iter().enumerate().map(|(i, x)| (x.name.clone(), read(r.get(i), &x.ty))).collect())?
        } else { rows(c, t, &cols, &tail, &q.args, max_kb)? }
    };
    if count && (!together || (rs.is_empty() && start > 1)) {
        total = run(c, &format!("select count(*) from {} t0 {wh}", t.sql()), &q.args[..filter_args])?[0].get(0);
    }
    if t.rt.is_none() { decode_embedded(reg, t, &mut rs)?; }
    let mut want = vec![];
    for f in get("fields").items().iter().flat_map(|f| if f.field("#t").is_some() { f.field("additionalFields").map(|v| v.items()).unwrap_or_default() } else { vec![f.clone()] }) {
        if let Value::Obj(o) = &f { let (_, rels, _) = reg.field(&o.id).ok_or_else(|| ExprError::new("This record field no longer exists"))?; if !rels.is_empty() { want.push(rels) } }
    }
    let ctx = papillon_expr::Ctx::new(reader);
    budget.project(t, &ctx, &mut rs)?;
    let mut options = Vec::new();
    let (default, max) = if a.get("#byIdentifier").is_some_and(Value::truthy) { (100, 250) } else { (10, 100) };
    for item in get("relatedRecordData").items() {
        if item.is_null() { continue }
        let Some(Value::Obj(o)) = item.field("relationship") else { return err("Choose a relationship for relatedRecordData") };
        let Some((root, path, None)) = reg.field(&o.id) else { return err("Unknown relationship") };
        if root.uuid != t.id || !path.last().and_then(|r| r["type"].as_str()).is_some_and(|k| k.ends_with("TO_MANY")) {
            return err("Choose a to-many relationship from this record type")
        }
        let limit = match item.field("limit") {
            None | Some(Value::Null) => default,
            Some(v) => v.int().filter(|n| (1..=max).contains(n)).ok_or_else(|| ExprError::new(format!("Related record limit must be between 1 and {max}")))?,
        };
        options.push((path, item, limit));
    }
    related(c, &q, t, &mut rs, &want, 0, &ctx, &options, &mut budget)?;
    let ids = t.key().map(|k| rs.iter().map(|r| r[&k.name].clone()).collect()).unwrap_or_default();
    let mut headings = vec![];
    // Project entity rows only after collecting the paging identifiers.
    if let Some(columns) = get("selection").field("columns") {
        let mut selected = Vec::new();
        let mut aliases = std::collections::HashSet::new();
        for item in columns.items() {
            let path = EntityPath::resolve(reg, t, &item.field("field").unwrap_or(&Value::Null).to_text())?;
            if item.field("visible").is_some_and(|v| !v.truthy()) { continue }
            let alias = item.field("alias").filter(|v| !v.is_empty()).map_or_else(||
                path.leaf().to_owned(), Value::to_text);
            if !aliases.insert(alias.to_lowercase()) { return err(format!("Duplicate entity alias {alias}")) }
            selected.push((alias, path));
        }
        if export_max.is_some() { headings = selected.iter().map(|(alias, _)| Value::text(alias)).collect(); }
        for row in &mut rs {
            *row = selected.iter().map(|(alias, path)| (alias.clone(), path.project(row))).collect();
        }
    } else if export_max.is_some() {
        headings = t.cols.iter().map(|c| Value::text(&c.name)).collect();
    }
    let id: Arc<str> = Arc::from(t.id.as_str());
    Ok(QueryResult { columns: headings, rows: rs.into_iter().map(|r| Value::Typed(id.clone(), Arc::new(r))).collect(), total, start, batch, ids, sort: p.field("sort").cloned().unwrap_or(Value::Null) })
}
/// The most related records one request loads for each relationship.
const RELATED: usize = 50_000;
/// Loads related records one relationship at a time and nests them under the relationship's name.
fn related(c: &mut impl GenericClient, q: &Q, t: &Table, rs: &mut [Fields], want: &[Vec<J>], depth: usize, ctx: &papillon_expr::Ctx, options: &[(Vec<J>, Value, i64)], budget: &mut LiveBudget) -> R<()> {
    if rs.is_empty() || depth > 5 { return Ok(()) }
    let mut done: Vec<String> = vec![];
    for w in want {
        let Some(r) = w.get(depth) else { continue };
        let name = r["name"].as_str().unwrap_or("").to_string();
        if done.contains(&name) { continue }
        done.push(name.clone());
        let (to, fc, tc) = q.hop(t, r)?;
        let keys: Vec<String> = rs.iter().map(|x| bind(&x[&fc.name], &fc.ty)).collect::<R<Vec<_>>>()?.into_iter().flatten().collect();
        // $1 is the keys; the guard's values follow
        let mut g = Q::new(q.reg, q.guards, q.reader);
        g.args.push(None);
        let mut gw = g.guard_on(&to, 0)?;
        let mut order = vec![];
        let option = options.iter().find(|(path, _, _)| path == &w[..=depth]);
        if let Some((_, item, _)) = option {
            if let Some(test) = g.filter(&to, item.field("filters").unwrap_or(&Value::Null), false)? {
                gw.push_str(&format!(" and ({test})"));
            }
            for sort in item.field("sort").unwrap_or(&Value::Null).items() {
                let Some(f) = sort.field("field") else { continue };
                if g.hidden_field(f) { continue }
                let (rels, col) = g.field(&to, f)?;
                let dir = if sort.field("ascending").is_some_and(Value::truthy) { "asc nulls first" } else { "desc nulls last" };
                order.push(format!("{} {dir}", g.scalar(&to, 0, &rels, &col, Some(dir))?));
            }
            order.push(format!("t0.{}", ident(&to.key()?.column)));
        }
        let b = g.source(&to, "t0", &tc)?;
        let cols = g.columns(&to, &[]);
        g.prepare_until(c, budget)?;
        budget.rest();
        let mut p: Vec<&(dyn postgres::types::ToSql + Sync)> = vec![&keys];
        p.extend(g.args.iter().skip(1).map(|a| a as &(dyn postgres::types::ToSql + Sync)));
        // Cast the parameter array instead of the indexed target column.
        // Cast the keys to the target's type so its index is used, when both sides share a type. Otherwise a
        // key that can't be cast (text pointing at a number) would fail the whole query instead of matching nothing
        let matches = if pg(&fc.ty) == pg(&tc.ty) { format!("{b} = any($1::text[]::{}[])", pg(&tc.ty)) } else { format!("{b}::text = any($1::text[])") };
        let from = format!("from {} t0 where {matches}{gw}", to.sql());
        // Rank visible children within each parent before applying the overall safety cap.
        let sql = if let Some((_, _, limit)) = option {
            format!("select * from (select {}, row_number() over (partition by {b} order by {}) as \"#rank\" {from}) children where \"#rank\" <= {limit} order by \"#rank\"", cols.join(", "), order.join(", "))
        } else { format!("select {} {from} order by 1", cols.join(", ")) };
        let found = c.query(&format!("{sql} limit {}", RELATED + 1), &p).map_err(db)?;
        // Leaving some out would make totals and lists quietly wrong
        if found.len() > RELATED { return err(format!("These {} records have more than {RELATED} related {} records. Ask for fewer at a time, or query {} directly", t.name, to.name, to.name)) }
        let mut sub: Vec<Fields> = found.iter().map(|r| to.cols.iter().enumerate().map(|(i, x)| (x.name.clone(), read(r.get(i), &x.ty))).collect()).collect();
        let deeper: Vec<Vec<J>> = want.iter().filter(|x| x.len() > depth + 1 && x[depth]["uuid"] == r["uuid"]).cloned().collect();
        budget.project(&to, ctx, &mut sub)?;
        related(c, q, &to, &mut sub, &deeper, depth + 1, ctx, options, budget)?;
        let many = r["type"].as_str().unwrap_or("").ends_with("TO_MANY");
        let id: Arc<str> = Arc::from(to.id.as_str());
        let mut by_key = std::collections::HashMap::<String, Vec<Value>>::new();
        for row in sub {
            let key = row[&tc.name].to_text();
            if !key.is_empty() { by_key.entry(key).or_default().push(Value::Typed(id.clone(), Arc::new(row))); }
        }
        for x in rs.iter_mut() {
            let mut m = by_key.get(&x[&fc.name].to_text()).cloned().unwrap_or_default();
            x.insert(name.clone(), if many { Value::list(m) } else if m.is_empty() { Value::Null } else { m.remove(0) });
        }
    }
    Ok(())
}

/// Inserts rows without a key and updates rows with one. Returns the saved rows.
pub fn write(c: &mut impl GenericClient, reg: &Registry, t: &Table, data: &Value, actor: &str, depth: usize, guards: &Guards) -> R<Vec<Value>> {
    write_rows(c, reg, t, data, actor, depth, false, guards, None)
}

/// An import must never replace an existing row just because a file supplies its key.
pub fn insert(c: &mut impl GenericClient, reg: &Registry, t: &Table, data: &Value, actor: &str, guards: &Guards) -> R<Vec<Value>> {
    insert_sheet(c, reg, t, data, actor, guards, None)
}

/// Physical positions survive skipped rows and reordered columns.
pub(crate) struct Sheet<'a> {
    pub rows: Vec<usize>,
    pub columns: Vec<(usize, &'a Col)>,
}

impl Sheet<'_> {
    fn error(&self, row: usize, error: postgres::Error) -> ExprError {
        let mut position = format!("Row {}", self.rows[row]);
        // Never include the conflicting values from the database detail.
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(d) = error.as_db_error() {
            let column = d.column().or_else(|| d.detail()?.strip_prefix("Key (")?.split_once(")=").map(|(name, _)| name));
            if let Some((j, col)) = self.columns.iter().find(|(_, col)| column == Some(&col.column)) {
                position.push_str(&format!(", column {} ({})", j+1, col.name));
            }
        }
        ExprError::new(format!("{position}: {}", db(error)))
    }
}

pub(crate) fn insert_sheet(c: &mut impl GenericClient, reg: &Registry, t: &Table, data: &Value, actor: &str, guards: &Guards, sheet: Option<&Sheet>) -> R<Vec<Value>> {
    write_rows(c, reg, t, data, actor, 0, true, guards, sheet)
}

#[allow(clippy::too_many_arguments)]
fn write_rows(c: &mut impl GenericClient, reg: &Registry, t: &Table, data: &Value, actor: &str, depth: usize, insert_only: bool, guards: &Guards, sheet: Option<&Sheet>) -> R<Vec<Value>> {
    let tracked = t.tracked(reg);
    let photos = t.photos(reg);
    let key = t.key()?.clone();
    let mut out = vec![];
    for (row_number, row) in data.items().into_iter().enumerate() {
        let Some(f) = row.fields() else { return err(format!("Can't write {} to {}", row.type_name(), t.name)) };
        let mut f = f.clone();
        let mut args = vec![];
        let mut cols = vec![];
        let mut images = vec![];
        let given = f.iter().find(|(k, _)| k.eq_ignore_ascii_case(&key.name)).map(|(_, v)| v.clone()).unwrap_or(Value::Null);
        for x in t.cols.iter().filter(|x| x.calc.is_none()) {
            let Some((_, v)) = f.iter().find(|(k, _)| k.eq_ignore_ascii_case(&x.name)) else { continue };
            if x.key && v.is_empty() { continue }
            if let Some(item) = x.ty.strip_suffix("?list").filter(|_| t.rt.is_none() && !v.is_null()) {
                args.push(Some(entity_list(reg, item, v, false)?.to_plain_json().to_string()));
            } else if let Some(ty) = reg.get(&x.ty).filter(|o| o.kind == "datatype" && t.rt.is_none() && !v.is_null()) {
                args.push(Some(embedded(reg, &ty, v, 0, false)?.to_plain_json().to_string()));
            } else if matches!(v, Value::Obj(doc) if doc.kind == "document") && t.rt.is_some() && !x.key && pg(&x.ty) == "bigint" {
                let document = v.to_text();
                // An integer alone can never create a document grant.
                if x.uuid.is_empty() || pg(&key.ty) != "bigint" || reg.get(&document).is_some() { return err("Choose a new uploaded image") }
                let number: i64 = c.query_opt("select nextval('pp_record_image_number_seq') from pp_document
                    where id=$1 and portal_screen is null and lower(ext) in ('png','jpg','jpeg','gif','webp')
                    and (lower(created_by)=lower($2) or exists(select 1 from pp_process p where p.id=$3 and lower(p.initiator)=lower(created_by)))", &[&document, &actor, &guards.process.load(std::sync::atomic::Ordering::Relaxed)]).map_err(db)?
                    .ok_or_else(|| ExprError::new("Choose a new uploaded image"))?.get(0);
                images.push((x, document, number));
                args.push(Some(number.to_string()));
            } else { args.push(bind_write(v, x)?); }
            cols.push((ident(&x.column), format!("${}::text::{}", args.len(), pg(&x.ty)), x.key));
        }
        let names: Vec<_> = cols.iter().map(|c| c.0.clone()).collect();
        let vals: Vec<_> = cols.iter().map(|c| c.1.clone()).collect();
        let k = ident(&key.column);
        let insert = if cols.is_empty() { format!("insert into {} as current_row default values", t.sql()) } else { format!("insert into {} as current_row ({}) values ({})", t.sql(), names.join(", "), vals.join(", ")) };
        let set: Vec<String> = cols.iter().filter(|c| !c.2).map(|c| format!("{} = {}", c.0, c.1)).collect();
        let mut sql = insert.clone();
        if !insert_only && !given.is_empty() {
            let changes = if set.is_empty() { format!("{k} = excluded.{k}") } else { set.join(", ") };
            sql.push_str(&format!(" on conflict ({k}) do update set {changes}"));
            if !tracked.is_empty() {
                // A repeated save with identical values should not make a history entry.
                let diff: Vec<_> = names.iter().map(|n| format!("current_row.{n} is distinct from excluded.{n}")).collect();
                sql.push_str(&format!(" where {}", diff.join(" or ")));
            }
        }
        // An existing row is changed with a plain update. An upsert would first check the columns this save
        // leaves out against "not null", as if the row were new
        let update = cols.iter().find(|c| c.2).filter(|_| !insert_only && !given.is_empty() && !set.is_empty()).map(|(name, value, _)| {
            let diff: Vec<_> = cols.iter().filter(|c| !c.2).map(|c| format!("current_row.{} is distinct from {}", c.0, c.1)).collect();
            format!("update {} as current_row set {} where current_row.{name} = {value}{}", t.sql(), set.join(", "),
                if tracked.is_empty() { String::new() } else { format!(" and ({})", diff.join(" or ")) })
        });
        // A normal update must never set a sequence back to max(id). Another
        // insert can have taken a higher number without committing its row yet.
        // Serialize only explicit keys ahead of the sequence, before writing.
        let advance: Option<String> = if !given.is_empty() && pg(&key.ty) == "bigint" {
            c.query_opt("select s from pg_get_serial_sequence($1, $2) s
                where s is not null and coalesce(pg_sequence_last_value(s::regclass), 0) < $3::text::bigint",
                &[&t.sql(), &key.column, &bind(&given, &key.ty)?]).map_err(db)?.map(|r| r.get(0))
        } else { None };
        // Only writers moving the sequence forward wait for each other. A table lock here would deadlock
        // with a transaction that has already written to the table, and the forward-only setval below
        // doesn't need ordinary inserts to wait
        if let Some(sequence) = &advance {
            c.execute("select pg_advisory_xact_lock(7271003, $1::text::regclass::oid::int)", &[sequence]).map_err(db)?;
        }
        let mut old = J::Null;
        let rows = if insert_only {
            let extra = if tracked.is_empty() { "" } else { ", to_jsonb(current_row)" };
            let params: Vec<&(dyn postgres::types::ToSql + Sync)> = args.iter().map(|a| a as _).collect();
            c.query(&format!("{insert} returning {k}::text{extra}"), &params).map_err(|e| match sheet { Some(s) => s.error(row_number, e), None => db(e) })?
        } else if tracked.is_empty() {
            let changed = match &update { Some(u) => run(c, &format!("{u} returning {k}::text"), &args)?, None => vec![] };
            if changed.is_empty() { run(c, &format!("{sql} returning {k}::text"), &args)? } else { changed }
        } else {
            let returning = format!("returning {k}::text, to_jsonb(current_row)");
            if given.is_empty() {
                run(c, &format!("{insert} {returning}"), &args)?
            } else {
                // Lock the previous values before updating. If a concurrent insert wins a new
                // key, read and lock its values too before attempting the update.
                let select = format!("select to_jsonb(t) from {} t where {k}=$1::text::{} for update", t.sql(), pg(&key.ty));
                let mut attempts = 0;
                loop {
                    attempts += 1;
                    if attempts > 3 { return err("The record changed repeatedly during the save. Try again") }
                    if let Some(row) = run(c, &select, &[bind(&given, &key.ty)?])?.first() {
                        old = row.get(0);
                        break run(c, &format!("{} {returning}", update.as_ref().unwrap_or(&sql)), &args)?
                    }
                    let created = run(c, &format!("{insert} on conflict ({k}) do nothing {returning}"), &args)?;
                    if !created.is_empty() { break created }
                }
            }
        };
        let id = if let Some(row) = rows.first() {
            let id: String = row.get(0);
            if !tracked.is_empty() {
                let new: J = row.get(1);
                for rt in &tracked { rt.log(c, &id, actor, if old.is_null() { "Created" } else { "Updated" }, &old, &new)?; }
            }
            read(Some(id), &key.ty)
        } else { read(bind(&given, &key.ty)?, &key.ty) };
        if let Some(sequence) = advance {
            // Recheck after waiting for a competing writer.
            c.execute(&format!("select setval($1::text::regclass, n) from (select max({k}) n from {}) high
                where n > coalesce(pg_sequence_last_value($1::text::regclass), 0)", t.sql()), &[&sequence]).map_err(db)?;
        }
        let name = f.keys().find(|n| n.eq_ignore_ascii_case(&key.name)).cloned().unwrap_or(key.name.clone());
        if !photos.is_empty() && !given.is_empty() {
            // Clearing or replacing an image revokes its link. A later
            // numeric write must not make a removed attachment reappear.
            let mut params = vec![id.to_text()];
            let stale = photos.iter().map(|(rt, field, column)| {
                params.extend([rt.clone(), field.clone()]);
                format!("(i.rt=${} and i.field=${} and i.number is distinct from t0.{})", params.len() - 1, params.len(), ident(column))
            }).collect::<Vec<_>>().join(" or ");
            let args = params.iter().map(|v| v as &(dyn postgres::types::ToSql + Sync)).collect::<Vec<_>>();
            c.execute(&format!("delete from pp_record_image i using {} t0 where i.row_id=$1 and t0.{k}=$1::text::bigint and ({stale})", t.sql()), &args).map_err(db)?;
        }
        for (field, document, number) in images {
            c.execute("insert into pp_record_image(number,document,rt,field,row_id) values ($1,$2,$3,$4,$5)
                on conflict(rt,field,row_id) do update set number=excluded.number,document=excluded.document",
                &[&number, &document, &t.id, &field.uuid, &id.to_text()]).map_err(db)?;
        }
        f.insert(name, id);
        if let (Some(rt), true) = (&t.rt, !insert_only && depth < 5) {
            for r in rt.data["relationships"].as_array().into_iter().flatten().filter(|r| r["type"].as_str().unwrap_or("").starts_with("ONE")) {
                let rn = r["name"].as_str().unwrap_or("");
                let Some(kids) = f.get(rn).filter(|v| !v.is_empty()).cloned() else { continue };
                // Related rows are written with the same field-level security as the parent
                let q = Q::new(reg, guards, None);
                let (to, _, _) = q.hop(t, r)?;
                let (fc, tc) = (t.col(r["from"].as_str().unwrap_or(""))?, to.col(r["to"].as_str().unwrap_or(""))?.name.clone());
                // A save that leaves the linking field out doesn't change it, so the related rows get the one that is stored
                let given = f.keys().any(|k| k.eq_ignore_ascii_case(&fc.name));
                let pv = match f.iter().find(|(k, _)| k.eq_ignore_ascii_case(&fc.name)) {
                    Some((_, v)) => v.clone(),
                    None => {
                        let id = f.iter().find(|(k, _)| k.eq_ignore_ascii_case(&key.name)).map(|x| x.1.clone()).unwrap_or(Value::Null);
                        let sql = format!("select {}::text from {} where {k} = $1::text::{}", ident(&fc.column), t.sql(), pg(&key.ty));
                        run(c, &sql, &[bind(&id, &key.ty)?])?.first().map_or(Value::Null, |r| read(r.get(0), &fc.ty))
                    }
                };
                let kids = Value::list(kids.items().iter().map(|k| papillon_expr::eval::set_path(k, &[Value::text(&tc)], &pv)).collect::<R<_>>()?);
                let mut w = write(c, reg, &to, &kids, actor, depth + 1, guards)?;
                // The stored link isn't part of the answer: this person may not be allowed to see it on the parent
                // unless it is their key, which custom fields are worked out again by
                if !given && to.key().map_or(true, |k| k.name != tc) { for k in &mut w { if let Value::Typed(ty, x) = k { let mut x = (**x).clone(); x.shift_remove(&tc); *k = Value::Typed(ty.clone(), Arc::new(x)); } } }
                f.insert(rn.into(), Value::list(w));
            }
        }
        out.push(Value::Typed(Arc::from(t.id.as_str()), Arc::new(f)));
    }
    Ok(out)
}

/// Check the stored row, including defaults and calculated fields, before committing a preview insert.
pub fn visible(c: &mut impl GenericClient, reg: &Registry, t: &Table, id: &Value, guards: &Guards, reader: &dyn papillon_expr::Host) -> R<bool> {
    let mut q = Q::new(reg, guards, Some(reader));
    let k = t.key()?;
    let only = format!("t0.{} = {}", ident(&k.column), q.arg(id, &k.ty)?);
    let g = q.guard_on(t, 0)?;
    q.only = Some((t.id.clone(), only.clone(), q.args[..1].to_vec()));
    q.prepare_live(c)?;
    Ok(!run(c, &format!("select 1 from {} t0 where {only}{g}", t.sql()), &q.args)?.is_empty())
}

/// The different values of one column, from records this person can see: the choices of a user filter.
pub fn distinct(c: &mut impl GenericClient, reg: &Registry, t: &Table, col: &Col, guards: &Guards, reader: &dyn papillon_expr::Host) -> R<Vec<String>> {
    let mut q = Q::new(reg, guards, Some(reader));
    let g = q.guard_on(t, 0)?;
    let x = q.column(t, 0, col.stored()?)?;
    q.prepare_live(c)?;
    Ok(run(c, &format!("select distinct {x}::text from {} t0 where {x} is not null{g} order by 1 limit 200", t.sql()), &q.args)?.iter().map(|r| r.get(0)).collect())
}
/// Rows to work custom fields out for: the one with this key, or the next `limit` after a key. Those stay locked, so a
/// save made meanwhile waits instead of having its values replaced by older ones.
pub fn calc_rows(c: &mut impl GenericClient, t: &Table, id: Option<&Value>, after: Option<&Value>, limit: i64) -> R<Vec<Fields>> {
    let k = t.key()?;
    match id {
        Some(v) => { let a = vec![bind(v, &k.ty)?]; rows(c, t, &stored(t), &format!("where t0.{} = $1::text::{}", ident(&k.column), pg(&k.ty)), &a, None) }
        None => {
            let (key, ty) = (ident(&k.column), pg(&k.ty));
            let a = match after { Some(v) => vec![bind(v, &k.ty)?], None => vec![] };
            let from = if a.is_empty() { String::new() } else { format!("where t0.{key} > $1::text::{ty} ") };
            rows(c, t, &stored(t), &format!("{from}order by t0.{key} limit {limit} for update of t0"), &a, None)
        }
    }
}
/// Stores the custom fields worked out for one row.
pub fn set_calc(c: &mut impl GenericClient, t: &Table, id: &Value, vals: &[(&Col, Value)]) -> R<()> {
    if vals.is_empty() { return Ok(()) }
    let k = t.key()?;
    let mut args = vec![bind(id, &k.ty)?];
    let mut set = vec![];
    for (col, v) in vals { args.push(bind(v, &col.ty).unwrap_or(None)); set.push(format!("{} = ${}::text::{}", ident(&col.column), args.len(), pg(&col.ty))) }
    run(c, &format!("update {} set {} where {} = $1::text::{}", t.sql(), set.join(", "), ident(&k.column), pg(&k.ty)), &args)?;
    Ok(())
}
pub fn delete(c: &mut impl GenericClient, reg: &Registry, t: &Table, data: &Value, actor: &str) -> R<i64> {
    let key = t.key()?;
    let ids: Vec<String> = data.items().iter().map(|v| bind_write(v.field(&key.name).unwrap_or(v), key)).collect::<R<Vec<_>>>()?.into_iter().flatten().collect();
    let k = ident(&key.column);
    let rows = c.query(&format!("delete from {} where {k}::text = any($1) returning {k}::text", t.sql()), &[&ids]).map_err(db)?;
    if rows.is_empty() { return Ok(0) }
    // Event comments don't require history tracking. Use only keys actually deleted.
    let types: Vec<String> = reg.all().filter(|o| o.kind == "recordType").filter_map(|o| Table::record(reg, o).ok())
        .filter(|rt| rt.name == t.name && rt.key().is_ok_and(|k| k.column == key.column)).map(|rt| rt.id).collect();
    if !types.is_empty() {
        let deleted: Vec<J> = rows.iter().map(|row| read(row.get(0), &key.ty).to_json()).collect();
        c.execute("delete from pp_event_reply where rt=any($1) and record_id=any($2)", &[&types, &deleted]).map_err(db)?;
    }
    let linked: Vec<String> = t.photos(reg).into_iter().map(|p| p.0).collect();
    if !linked.is_empty() {
        c.execute("delete from pp_record_image where rt=any($1) and row_id=any($2)", &[&linked, &ids]).map_err(db)?;
    }
    for rt in t.tracked(reg) {
        for row in &rows { rt.log(c, &row.get::<_, String>(0), actor, "Deleted", &J::Null, &J::Null)? }
    }
    Ok(rows.len() as i64)
}

#[cfg(test)]
mod tests {
    #[test]
    fn live_budget_is_shared_across_batches() {
        use super::*;
        let mut budget = LiveBudget::new();
        budget.charge(LIVE_BYTES-1).unwrap();
        budget.charge(1).unwrap();
        assert!(budget.charge(1).unwrap_err().to_string().contains("16 MiB"));
        let mut budget = LiveBudget::new();
        budget.start -= std::time::Duration::from_secs(LIVE_SECONDS);
        assert!(budget.check().unwrap_err().to_string().contains("seconds") && budget.spent);
    }

    #[test]
    fn small_pool_shares_one_slot_and_deadline() {
        use super::*;
        static POOL: std::sync::OnceLock<Slots> = std::sync::OnceLock::new();
        let slots = POOL.get_or_init(|| Slots::new(4));
        let mut first = LiveBudget::new();
        assert!(first.try_slots(false, slots).unwrap());
        assert!(first.try_slots(true, slots).unwrap());
        let mut waiting = LiveBudget::new();
        assert!(!waiting.try_slots(false, slots).unwrap());
        // A related row rule waits longer, and then fails closed
        assert!(waiting.try_slots(true, slots).unwrap_err().to_string().contains("busy"));
        drop(first);
        assert!(waiting.try_slots(true, slots).unwrap());
        drop(waiting);
        let mut next = LiveBudget::new();
        assert!(next.try_slots(true, slots).unwrap());
        next.start -= std::time::Duration::from_secs(LIVE_SECONDS);
        assert!(!next.try_slots(false, slots).unwrap());
        assert!(next.try_slots(true, slots).unwrap_err().to_string().contains("seconds"));
    }

    #[test]
    fn refresh_clock_dependencies() {
        use super::*;
        use crate::store::ObjInner;
        use serde_json::json;
        let field = |name: &str, expr: &str| json!({"uuid":name,"name":name,"type":"Integer","custom":true,"expr":expr});
        let record = ObjInner::test("Box", "recordType", None, json!({"fields":[
            field("last", "rv!record.middle + 1"),
            field("middle", r#"rv!record["first"] + 1"#),
            field("first", "year(today())"),
            field("custom", "a!customFieldSum(value: {'recordType!Box.fields.first', 5})"),
            field("byRule", "rule!Outer()"),
            field("byName", "rv!record['recordType!Box.fields.first']"),
            field("stored", r##"rv!record[#"urn:appian:record-field:v1:Box/first"]"##),
            field("indexed", r#"index(rv!record, "last", 0)"#),
            field("cycle", "rv!record.cycle + year(today())"),
            field("fails", "year(today()) + rule!Missing()"),
            field("plain", "1"), field("loopA", "rv!record.loopB"), field("loopB", "rv!record.loopA"),
            field("recursive", "rule!Cycle()")
        ]}));
        let rule = |id, src| ObjInner::test(id, "rule", None, json!({"definition":src}));
        let reg = Registry::test(vec![record.clone(), rule("Outer", r##"#"Inner"()"##), rule("Inner", "year(now())"), rule("Cycle", "rule!Cycle()")]);
        let t = Table::record(&reg, &record).unwrap();
        let live: Vec<_> = t.cols.iter().filter(|c| c.live.is_some()).map(|c| c.name.as_str()).collect();
        assert_eq!(live, ["last","middle","first","custom","byRule","byName","stored","indexed","cycle","fails"]);
        let mut rows = [Fields::from_iter([("first".into(), Value::Int(1)), ("plain".into(), Value::Int(12)), ("cycle".into(), Value::Int(7)), ("fails".into(), Value::Int(8))])];
        struct Reader(Registry);
        impl papillon_expr::Host for Reader {
            fn rule_by_id(&self, id: &str) -> Option<Arc<papillon_expr::RuleDef>> { self.0.get(id)?.rule() }
            fn rule_by_name(&self, name: &str) -> Option<Arc<papillon_expr::RuleDef>> { self.0.named("rule", name)?.rule() }
            fn name_ref(&self, domain: &str, name: &str) -> Option<Value> {
                if domain == "recordtype" { self.0.record_name(name) } else { None }
            }
            fn stored_ref(&self, id: &str) -> Option<Value> { self.0.stored(id) }
            fn field_path(&self, id: &str) -> Option<Vec<String>> {
                Some(vec![self.0.field(id)?.2?["name"].as_str()?.into()])
            }
            fn now(&self) -> chrono::NaiveDateTime { "2026-05-03T00:00:00".parse().unwrap() }
        }
        let reader = Reader(reg);
        let ctx = papillon_expr::Ctx::new(&reader);
        let mut expired = LiveBudget::new();
        expired.start -= std::time::Duration::from_secs(LIVE_SECONDS);
        expired.project(&t, &ctx, &mut rows).unwrap();
        assert_eq!(rows[0]["first"], Value::Int(1));
        LiveBudget::new().project(&t, &ctx, &mut rows).unwrap();
        let year = rows[0]["first"].int().unwrap();
        assert_eq!(year, 2026);
        assert_eq!(rows[0]["custom"], Value::Int(2031));
        for key in ["byRule", "byName", "stored"] { assert_eq!(rows[0][key], Value::Int(2026), "{key}") }
        assert_eq!(rows[0]["indexed"], Value::Int(2028));
        // What can't be worked out while reading keeps the value from the last save
        for (key, saved) in [("cycle", 7), ("fails", 8)] { assert_eq!(rows[0][key], Value::Int(saved), "{key}") }
        assert_eq!(rows[0]["last"], Value::Int(year + 2));
        assert_eq!(rows[0]["plain"], Value::Int(12));
    }

    #[test]
    fn entity_lists_under_one_object_can_be_independent() {
        use super::*;
        let (reg, guards) = (Registry::default(), Guards::new());
        let mut q = Q::new(&reg, &guards, None);
        let mut tables = |steps: &[(&str, bool)]| {
            let root = Col { name: "depot".into(), column: "depot".into(), ty: "Depot".into(), key: false, uuid: String::new(), calc: None, live: None, measure: None };
            let path = EntityPath { root, steps: steps.iter().map(|(k, list)| (k.to_string(), *list)).collect(), ty: "Integer".into() };
            path.sql(&mut q).unwrap().1
        };
        let mut groups = EntityGroups::default();
        groups.group(tables(&[("sites",true),("id",false)])).unwrap();
        let bays = tables(&[("sites",true),("bays",false)]);
        let nums = tables(&[("nums",true)]);
        assert!(groups.measure_filter(&bays).unwrap().is_empty());
        assert!(!groups.measure_filter(&nums).unwrap().is_empty());
        assert!(groups.measure_filter(&bays).unwrap().is_empty());
        assert!(groups.group(nums).is_err());
        assert!(groups.measure_filter(&tables(&[("sites",true),("codes",true)])).is_err());
    }

    #[test]
    fn entity_lists_cannot_split_below_a_repeated_parent() {
        let mut groups = super::EntityGroups::default();
        groups.group(vec!["sites".into(), "codes".into()]).unwrap();
        assert!(groups.measure_filter(&["sites".into()]).is_err());
        assert!(groups.measure_filter(&["sites".into(), "fees".into()]).is_err());
        assert!(!groups.measure_filter(&["fees".into()]).unwrap().is_empty());
    }

    #[test]
    fn all_history_uses_the_page_cap() {
        assert_eq!(super::history_size(Some(-1)), 100);
        assert_eq!(super::history_size(Some(3)), 3);
        assert_eq!(super::history_size(Some(-2)), -2);
    }

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn entity_query_memory() {
        let mut held = 0;
        super::add_row(&mut held, 100, 2, 1).unwrap();
        super::add_row(&mut held, 534, 1, 1).unwrap();
        assert_eq!(held, 1024);
        let mut held = 360;
        assert!(super::add_row(&mut held, 535, 1, 1).is_err());
        super::add_row(&mut 0, 1024, 1, 2).unwrap();
        let e = super::add_row(&mut 0, 1 << 20, 1, 1024).unwrap_err();
        assert!(e.to_string().contains("1,024 KiB (query.max-kb)"));
    }

    #[test]
    fn all_rows_only_for_unpaged_entities() {
        assert_eq!(super::row_limit(true, -1), "all");
        assert_eq!(super::row_limit(false, -1), "10000");
        assert_eq!(super::row_limit(true, 30000), "10000");
        assert_eq!(super::row_limit(true, 12), "12");
    }

    #[test]
    fn csv_signed_text_and_composite_cells() {
        let mut out = String::new();
        let row = serde_json::json!(["+123x", "-0.50", "\t@name", "\u{feff}=2", {"label":"-1+2","$dec":1}, -3.5]);
        super::csv_row(&mut out, row.as_array().unwrap().iter()).unwrap();
        assert_eq!(out, "\"'+123x\",\"-0.50\",\"'\t@name\",\"'\u{feff}=2\",\"'-1+2\",\"-3.5\"\r\n");
    }

    #[test]
    fn csv_cells_neutralise_formulas_but_not_numbers() {
        let mut out = String::new();
        let row = [serde_json::json!("=1+2"), serde_json::json!({"$dec": -5}), serde_json::json!(-3), serde_json::json!("-1+cmd"), serde_json::json!("@x")];
        super::csv_row(&mut out, row.iter()).unwrap();
        assert_eq!(out, "\"'=1+2\",\"-5\",\"-3\",\"'-1+cmd\",\"'@x\"\r\n");
    }
}
