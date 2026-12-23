//! Offline maintenance. All changes and the audit record commit together.
use crate::{auth, config::Config, db, store};
use anyhow::{bail, ensure, Context, Result};
use papillon_expr::{encrypted::Rotation, Value};
use postgres::{GenericClient, Row, Transaction};
use serde_json::Value as J;
use std::collections::HashMap;

/// After maintenance, prevent a stale node from writing with a different key.
pub fn check_key(c: &mut impl GenericClient, key: &str) -> Result<()> {
    if let Some(r) = c.query_opt("select decode(value #>> '{}','hex') from pp_setting where key='secret.check'", &[])? {
        ensure!(auth::decrypt(key, r.try_get(0)?)? == "Papillon", "Check secret.key after rotation");
    }
    Ok(())
}

pub fn maintain(cfg: &Config, next: Option<&str>, discard: bool) -> Result<()> {
    let old = cfg.get("secret.key");
    ensure!(old.len() >= 16, "Configure the existing secret.key first");
    let mut conn = db::pool(cfg)?.get()?;
    let mut t = conn.transaction()?;
    t.batch_execute("lock table pp_node in exclusive mode; set local papillon.rekey='on'")?;
    if t.query_opt("select 1 from pp_node where seen_at > now() - interval '30 seconds' limit 1", &[])?.is_some() {
        bail!("Stop every node first")
    }
    check_key(&mut t, old)?;
    let (action, summary) = if let Some(next) = next {
        ensure!(next != old && !next.contains(['\n', '\r']), "Supply a different single-line key");
        let key = Rotation::new(next)?;
        let mut values = 0;
        for (table, column) in
            [("pp_process", "pvs"), ("pp_process", "state"), ("pp_task", "inputs"), ("pp_process_archive", "summary"), ("pp_ui", "state")]
        {
            scan(&mut t, table, column, "", |_, _, data| {
                let count = rotate(data, &key)?;
                values += count;
                Ok(count > 0)
            })?;
        }
        let credentials = credentials(&mut t, old, Some(next))?;
        ("secret-rotate", format!("Re-encrypted {values} values and {credentials} credentials"))
    } else {
        if !discard && t.query_opt("select 1 from pp_ui limit 1", &[])?.is_some() {
            bail!("Old screens may hold clear copies. Use --discard-screens to close them and lose unsent edits")
        }
        // A first migration can have only plaintext to read. Check that we
        // aren't about to seal it under a different key from stored credentials.
        credentials(&mut t, old, None)?;
        let count = migrate(&mut t)?;
        let closed = if discard { t.execute("delete from pp_ui", &[])? } else { 0 };
        ("migrate-encrypted-text", format!("Sealed {count} values and closed {closed} screens"))
    };
    t.execute(
        "insert into pp_setting(key,value) values('secret.check',to_jsonb(encode($1,'hex')))
               on conflict(key) do update set value=excluded.value",
        &[&auth::encrypt(next.unwrap_or(old), "Papillon")?],
    )?;
    store::audit(&mut t, "cli", action, "database", &summary)?;
    t.commit()?;
    println!("{summary}");
    if next.is_some() {
        println!("Install the new secret.key on every node before starting them. Configuration files were not changed.")
    }
    Ok(())
}

fn credentials(t: &mut Transaction, old: &str, next: Option<&str>) -> Result<u64> {
    let mut count = 0;
    for (table, column) in [
        ("pp_override", "secret"),
        ("pp_idp", "secret"),
        ("pp_mailbox", "secret"),
        ("pp_user", "otp"),
        ("pp_user", "otp_pending"),
        ("pp_oauth", "tokens"),
    ] {
        scan(t, table, column, "", |_, _, bytes: &mut Vec<u8>| {
            let plain = auth::decrypt(old, bytes)?;
            if let Some(key) = next {
                *bytes = auth::encrypt(key, &plain)?
            }
            count += 1;
            Ok(next.is_some())
        })?;
    }
    Ok(count)
}

// Only fixed table names, columns and joins from this module. The cursor keeps
// memory bounded. ctid identifies exactly the tuple fetched in this transaction.
fn scan<T: postgres::types::FromSqlOwned + postgres::types::ToSql + Sync>(
    t: &mut Transaction,
    table: &str,
    column: &str,
    extra: &str,
    mut change: impl FnMut(&mut Transaction, &Row, &mut T) -> Result<bool>,
) -> Result<()> {
    let extra = if extra.is_empty() { format!("from {table} x") } else { extra.to_owned() };
    t.batch_execute(&format!(
        "declare maintenance no scroll cursor for
        select x.ctid::text,x.{column} {extra} where x.{column} is not null"
    ))?;
    let update = t.prepare(&format!("update {table} set {column}=$2 where ctid=$1::text::tid"))?;
    loop {
        let rows = t.query("fetch 100 from maintenance", &[])?;
        if rows.is_empty() {
            break;
        }
        for r in rows {
            let mut data = r.try_get(1)?;
            if change(t, &r, &mut data).with_context(|| format!("Cannot convert {table}.{column} at {}", r.get::<_, &str>(0)))? {
                ensure!(t.execute(&update, &[&r.get::<_, &str>(0), &data])? == 1, "Concurrent change in {table}");
            }
        }
    }
    t.batch_execute("close maintenance")?;
    Ok(())
}

fn rotate(j: &mut J, key: &Rotation) -> Result<u64> {
    let mut count = 0;
    match j {
        J::Object(m) if m.get("$encryptedText").is_some_and(J::is_string) => {
            ensure!(m.len() == 1, "Malformed Encrypted Text");
            let Value::Encrypted(secret) = Value::from_storage(j) else { bail!("Malformed Encrypted Text") };
            *j = Value::Encrypted(key.rewrap(&secret)?).to_storage();
            count = 1;
        }
        J::Object(m) => {
            for v in m.values_mut() {
                count += rotate(v, key)?
            }
        }
        J::Array(a) => {
            for v in a {
                count += rotate(v, key)?
            }
        }
        _ => {}
    }
    Ok(count)
}

fn seal(j: &mut J) -> Result<u64> {
    match j {
        J::Null => Ok(0),
        J::String(s) => {
            *j = Value::text(s.as_str()).cast("EncryptedText")?.to_storage();
            Ok(1)
        }
        J::Array(a) => a.iter_mut().try_fold(0, |n, v| Ok(n + seal(v)?)),
        _ => {
            ensure!(j.as_object().is_some_and(|m| m.len() == 1), "Expected Text or a sealed value");
            let Value::Encrypted(secret) = Value::from_storage(j) else { bail!("Expected Text or a sealed value") };
            secret.open()?;
            Ok(0)
        }
    }
}

// Cache only the declarations. Many thousands of instances can share one model.
struct Declarations {
    pvs: Vec<String>,
    inputs: HashMap<i64, Vec<String>>,
    repeated: Vec<i64>,
}

impl Declarations {
    fn load(t: &mut Transaction, uuid: &str, version: i32) -> Result<Self> {
        let row = t
            .query_opt(
                "select xml from pp_object where uuid=$1 and version=$2
            union all select xml from pp_object_version where uuid=$1 and version=$2 limit 1",
                &[&uuid, &version],
            )?
            .with_context(|| format!("Missing model version {uuid} v{version}"))?;
        let model = papillon_process::parse(row.get(0))?;
        let pvs: Vec<_> = model.pvs.into_iter().filter(|p| Value::encrypted_type(&p.ty)).map(|p| p.name).collect();
        let mut inputs = HashMap::new();
        let mut repeated = Vec::new();
        for node in model.nodes {
            if let Some(multi) = node.multi.filter(|m| m.kind == 2) {
                let expr = papillon_process::model::clean(&multi.expr);
                let name = expr.split_once('!').filter(|(p, _)| p.eq_ignore_ascii_case("pv")).map_or(expr.as_str(), |(_, n)| n);
                if pvs.iter().any(|p| p.eq_ignore_ascii_case(name)) {
                    repeated.push(node.id)
                }
            }
            inputs.insert(node.id, node.params.into_iter().filter(|p| Value::encrypted_type(&p.ty)).map(|p| p.name).collect());
        }
        Ok(Self { pvs, inputs, repeated })
    }

    fn convert(&self, column: &str, node: Option<i64>, data: &mut J) -> Result<u64> {
        let mut count = 0;
        if column == "state" {
            for token in data["tokens"].as_array_mut().into_iter().flatten() {
                if token["node"].as_i64().is_some_and(|n| self.repeated.contains(&n)) {
                    if let Some(item) = token.get_mut("item") {
                        count += seal(item)?
                    }
                }
            }
        } else {
            let names = match node {
                Some(n) => self.inputs.get(&n).context("Missing task node")?,
                None => &self.pvs,
            };
            let fields = if column == "summary" { &mut data["variables"] } else { data };
            for (name, value) in fields.as_object_mut().context("Missing variable map")? {
                if names.iter().any(|p| p.eq_ignore_ascii_case(name)) {
                    count += seal(value)?
                }
            }
        }
        Ok(count)
    }
}

fn migrate(t: &mut Transaction) -> Result<u64> {
    let mut models = HashMap::new();
    let mut count = 0;
    for (table, column) in [("pp_process", "pvs"), ("pp_process", "state"), ("pp_task", "inputs"), ("pp_process_archive", "summary")] {
        let extra = if table == "pp_task" {
            ",x.id,p.model,p.model_version,x.node from pp_task x join pp_process p on p.id=x.process".into()
        } else {
            format!(",x.id,x.model,x.model_version,null::bigint from {table} x")
        };
        scan(t, table, column, &extra, |t, r, data: &mut J| {
            let id: i64 = r.get(2);
            let key: (String, i32) = (r.get(3), r.get(4));
            let model = match models.entry(key) {
                std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                std::collections::hash_map::Entry::Vacant(e) => {
                    let m = Declarations::load(t, &e.key().0, e.key().1).with_context(|| format!("{table} id {id}"))?;
                    e.insert(m)
                }
            };
            let changed = model.convert(column, r.get(5), data).with_context(|| format!("{table} id {id}"))?;
            count += changed;
            Ok(changed > 0)
        })?;
    }
    Ok(count)
}

#[test]
fn migration_preserves_untyped_values_and_list_positions() {
    use serde_json::json;
    papillon_expr::encrypted::configure("isolated migration test key");
    let model = Declarations { pvs: vec!["codes".into()], inputs: [(2, vec!["entry".into()])].into(), repeated: vec![2] };
    let mut values = json!({"Codes":["one",null,"two"],"other":"leave alone"});
    assert_eq!(model.convert("pvs", None, &mut values).unwrap(), 2);
    let stored = values.clone();
    assert_eq!(model.convert("pvs", None, &mut values).unwrap(), 0);
    assert_eq!(values, stored);
    assert_eq!(papillon_expr::encrypted::masked(values), json!({"Codes":["********",null,"********"],"other":"leave alone"}));
    let mut state = json!({"tokens":[{"node":2,"item":"one"},{"node":3,"item":"plain"}]});
    assert_eq!(model.convert("state", None, &mut state).unwrap(), 1);
    let Value::Encrypted(item) = Value::from_storage(&state["tokens"][0]["item"]) else { panic!() };
    assert_eq!(item.open().unwrap(), "one");
    assert_eq!(state["tokens"][1]["item"], "plain");
    let mut task = json!({"entry":{"unexpected":"shape"}});
    assert!(model.convert("inputs", Some(2), &mut task).is_err());
}
