//! Read-only upgrade diagnostics. Use the same mapping as the data store at runtime.
use crate::{db::{ident, Conn}, records::Table, store::Registry};
use anyhow::Result;
use std::collections::BTreeSet;

pub fn warnings(c: &mut Conn, reg: &Registry) -> Result<Vec<String>> {
    let mut seen = BTreeSet::new();
    let mut messages = vec![];
    for store in reg.of("dataStore") {
        for entity in store.data["entities"].as_array().into_iter().flatten() {
            let Some(t) = entity["type"].as_str().and_then(|id| reg.get(id)) else { continue };
            if !t.data["table"].is_null() || !t.name.contains('_') || !seen.insert(t.uuid.clone()) { continue }
            let id = format!("{}@{}", entity["uuid"].as_str().unwrap_or(""), store.uuid);
            let (Ok(old), Ok(new)) = (Table::datatype(&t), Table::entity(reg, &id)) else { continue };
            if old.name == new.name { continue }
            let columns = |name: &str, c: &mut Conn| -> Result<BTreeSet<String>> {
                Ok(c.query("select a.attname::text from pg_catalog.pg_attribute a
                    join pg_catalog.pg_class r on r.oid=a.attrelid
                    join pg_catalog.pg_namespace n on n.oid=r.relnamespace
                    where n.nspname='appdata' and r.relname::text=$1 and r.relkind in ('r','p')
                    and a.attnum>0 and not a.attisdropped", &[&name])?.iter().map(|r| r.get(0)).collect())
            };
            let from = columns(&old.name, c)?;
            if from.is_empty() || c.query_opt(&format!("select 1 from {} limit 1", old.sql()), &[])?.is_none() { continue }
            let to = columns(&new.name, c)?;
            messages.push(advice(&old, &new, &from, &to));
        }
    }
    messages.sort();
    Ok(messages)
}

fn advice(old: &Table, new: &Table, from: &BTreeSet<String>, to: &BTreeSet<String>) -> String {
    let (a, b) = (old.sql(), new.sql());
    let warning = format!("Legacy rows remain in {a}. The data store now uses {b}. No rows moved. Stop all writers, back up the database and verify ownership, keys, references, triggers and permissions.");
    let names = |t: &Table| t.cols.iter().map(|f| f.column.clone()).collect::<BTreeSet<_>>();
    let safe = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
    if !safe(&old.name) || !safe(&new.name) || names(old) != *from || names(new) != *to ||
        from.len() != old.cols.len() || to.len() != new.cols.len() || !from.iter().chain(to).all(|s| safe(s)) {
        return format!("{warning} Physical columns differ or require special quoting. Reconcile both schemas manually before copying.");
    }
    let cols = |t: &Table| t.cols.iter().map(|f| ident(&f.column)).collect::<Vec<_>>().join(", ");
    let (src, dst) = (cols(old), cols(new));
    let mut sql = format!("BEGIN; LOCK TABLE {a}, {b} IN ACCESS EXCLUSIVE MODE; INSERT INTO {b} ({dst}) SELECT {src} FROM {a};");
    if let Some(k) = new.cols.iter().find(|f| f.key && matches!(crate::records::short(&f.ty).to_lowercase().as_str(), "integer" | "int" | "long")) {
        let key = ident(&k.column);
        sql.push_str(&format!(" SELECT setval(seq, greatest(nextval(seq), (SELECT max({key}) FROM {b}))) FROM (SELECT pg_get_serial_sequence('{b}', '{}')::regclass AS seq) s WHERE seq IS NOT NULL;", k.column));
    }
    format!("{warning} In psql run: {sql} SELECT count(*) AS missing FROM (SELECT {src} FROM {a} EXCEPT ALL SELECT {dst} FROM {b}) copied; On any error, key conflict or missing rows, ROLLBACK; reconcile before retrying. Only after verifying the copy and dependencies, archive the source and commit: CREATE SCHEMA IF NOT EXISTS papillon_archive; ALTER TABLE {a} SET SCHEMA papillon_archive; COMMIT; Run papillon check again.")
}
