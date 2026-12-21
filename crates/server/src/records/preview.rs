//! Read-only preview of migrate_embedded, before any startup repairs or DDL.
use super::{ident, legacy_value, Obj, Registry, Table, Value};
use anyhow::Result;
use postgres::{fallible_iterator::FallibleIterator, IsolationLevel, Transaction};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Default, Serialize)]
struct Samples {
    count: u64,
    keys: Vec<String>,
}

impl Samples {
    fn add(&mut self, key: &str) {
        self.count += 1;
        if self.keys.len() < 3 { self.keys.push(key.into()) }
    }
}

#[derive(Default, Serialize)]
struct Column {
    table: String,
    column: String,
    key: String,
    convert: Samples,
    skip: Samples,
    ambiguous: Samples,
}

// A separator after text might have belonged to that text. Inspect what the
// converter actually split, including inside lists of embedded objects.
fn ambiguous(v: &Value) -> bool {
    fn open_text(v: &Value) -> bool {
        match v {
            Value::Text(_) | Value::Obj(_) | Value::Null => true,
            Value::List(items) => items.last().is_none_or(open_text),
            _ => false,
        }
    }
    match v {
        Value::Map(fields) => fields.values().enumerate().any(|(i, v)|
            (i+1 < fields.len() && open_text(v)) || ambiguous(v)),
        Value::List(items) => items.iter().enumerate().any(|(i, v)|
            (i+1 < items.len() && open_text(v)) || ambiguous(v)),
        _ => false,
    }
}

impl Column {
    fn record(&mut self, key: &str, raw: &str, parsed: Option<Value>) {
        let review = if let Some(value) = parsed {
            self.convert.add(key);
            ambiguous(&value)
        } else {
            self.skip.add(key);
            // Without a parse, either separator could explain the failure.
            raw.contains(", ") || raw.contains("; ")
        };
        if review { self.ambiguous.add(key) }
    }
}

#[derive(Default)]
struct Mapping {
    key: Option<String>,
    types: Vec<Obj>,
}

fn mappings(reg: &Registry) -> Result<BTreeMap<(String, String), Mapping>> {
    // As in migrate_embedded, try mappings in store order. A converted
    // value starts with '{' and won't be a candidate for a later mapping.
    let mut columns = BTreeMap::<_, Mapping>::new();
    for ds in reg.of("dataStore") {
        for e in ds.data["entities"].as_array().into_iter().flatten() {
            let Some(root) = e["type"].as_str().and_then(|id| reg.get(id)) else { continue };
            let t = Table::datatype(&root)?;
            for col in &t.cols {
                let Some(ty) = reg.get(&col.ty).filter(|o| o.kind == "datatype") else { continue };
                let m = columns.entry((t.name.clone(), col.column.clone())).or_default();
                if m.key.is_none() { m.key = t.key().ok().map(|k| k.column.clone()) }
                if !m.types.iter().any(|o| o.uuid == ty.uuid) { m.types.push(ty) }
            }
        }
    }
    Ok(columns)
}

fn scan(c: &mut Transaction) -> Result<Vec<Column>> {
    let mut reg = Registry::default();
    for row in c.query("select * from pp_object where not deleted and kind in ('datatype','dataStore')", &[])? {
        reg.put(crate::store::ObjInner::from_row(&row))
    }
    let mut report = Vec::new();
    for ((table, column), Mapping { key, types }) in mappings(&reg)? {
        let Some(row) = c.query_opt("select exists(select 1 from information_schema.columns
            where table_schema='appdata' and table_name=$1 and column_name=$3)
            from information_schema.columns where table_schema='appdata' and table_name=$1
            and column_name=$2 and data_type='text' and is_generated='NEVER'", &[&table,&column,&key])? else { continue };
        let locator = "tableoid::text || ':' || ctid::text";
        let (key, select) = match key {
            Some(k) if row.get::<_, bool>(0) && k != column => {
                let sql = format!("coalesce({}::text, {locator})", ident(&k));
                (k, sql)
            }
            _ => ("tableoid:ctid".into(), locator.into()),
        };
        let field = ident(&column);
        let sql = format!("select {select},{field} from appdata.{} where {field} like '[%'", ident(&table));
        let mut rows = c.query_raw(&sql, std::iter::empty::<&str>())?;
        let mut result = Column { table, column, key, ..Column::default() };
        while let Some(row) = rows.next()? {
            let raw = row.get(1);
            result.record(row.get(0), raw, types.iter().find_map(|ty| legacy_value(&reg, ty, raw, 0)));
        }
        if result.convert.count + result.skip.count > 0 { report.push(result) }
    }
    Ok(report)
}

pub(crate) fn check(db: &mut postgres::Client, json: bool) -> Result<()> {
    let mut c = db.build_transaction().read_only(true).isolation_level(IsolationLevel::RepeatableRead).start()?;
    let schema = c.query_opt("select value from pp_setting where key='schema'", &[])?
        .and_then(|r| r.get::<_, serde_json::Value>(0).as_i64()).unwrap_or(0);
    let columns = if schema < 6 { scan(&mut c)? } else { vec![] };
    c.rollback()?;
    if json {
        println!("{}", serde_json::json!({"schema":schema,"columns":columns}));
    } else if schema >= 6 {
        println!("Schema {schema} already includes schema 6. No conversion pending.");
    } else if columns.is_empty() {
        println!("No legacy embedded values found.");
    } else {
        for col in columns {
            println!("appdata.{}.{} (key {})", col.table.escape_default(), col.column.escape_default(), col.key.escape_default());
            for (label, samples) in [("would convert", col.convert), ("would skip", col.skip), ("ambiguous (included above)", col.ambiguous)] {
                println!("  {label} {}  {:?}", samples.count, samples.keys);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn preview(values: &[&str]) -> Column {
        let ty = crate::store::ObjInner::test("Stop","datatype",None,json!({"fields":[
            {"name":"name","type":"Text"},{"name":"n","type":"Integer"},
            {"name":"tags","type":"Text","list":true},{"name":"ids","type":"Integer","list":true},
            {"name":"children","type":"Stop","list":true}
        ]}));
        let reg = Registry::test(vec![ty.clone()]);
        let mut col = Column::default();
        for (i, raw) in values.iter().enumerate() {
            col.record(&i.to_string(), raw, legacy_value(&reg, &ty, raw, 0));
        }
        col
    }

    #[test]
    fn shared_column_tries_each_published_type_once_in_store_order() {
        let obj = crate::store::ObjInner::test;
        let root = |id, ty| obj(id,"datatype",None,json!({"table":"Plots","fields":[
            {"name":"id","column":"plot_no","key":true,"type":"Integer"},
            {"name":"address","column":"details","type":ty}
        ]}));
        let reg = Registry::test(vec![
            obj("Old","datatype",None,json!({})), obj("New","datatype",None,json!({})),
            root("A","Old"), root("B","New"), root("Unused","Unused"),
            obj("Second","dataStore",None,json!({"entities":[{"type":"A"},{"type":"B"}]})),
            obj("First","dataStore",None,json!({"entities":[{"type":"B"}]})),
        ]);
        let columns = mappings(&reg).unwrap();
        assert_eq!(columns.len(), 1);
        let m = &columns[&("plots".into(),"details".into())];
        assert_eq!(m.key.as_deref(), Some("plot_no"));
        assert_eq!(m.types.iter().map(|t| t.uuid.as_str()).collect::<Vec<_>>(), ["New","Old"]);
    }

    #[test]
    fn review_text_splits_at_any_depth() {
        let col = preview(&["[children=[name=Hill, n=4]]", "[tags=A; B]", "[children=[tags=A; B]; [n=1]]",
            "[n=2, name=Hill; East]", "[ids=1; 2]", "[children=[n=1]; [n=2]]", "[name=Hill,n=4]"]);
        assert_eq!(col.convert.count, 7);
        assert_eq!(col.ambiguous.count, 3);
        assert_eq!(col.ambiguous.keys, ["0","1","2"]);
    }

    #[test]
    fn skipped_and_ambiguous_can_overlap() {
        let col = preview(&["[n=1x]", "[name=Hill, East]", "[x=A; B]", "[name=A, NAME=B]", "[n=2"]);
        assert_eq!(col.skip.count, 5);
        assert_eq!(col.skip.keys, ["0","1","2"]);
        assert_eq!(col.ambiguous.keys, ["1","2","3"]);
        assert_eq!(col.convert.count, 0);
    }
}
