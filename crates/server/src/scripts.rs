//! Ordered, application-scoped PostgreSQL migrations supplied by an administrator.
use crate::{
    db::Conn,
    http::{deny, Req},
};
use anyhow::{bail, Context, Result};
use serde_json::{json, Value as J};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashSet};

pub fn attachments(j: &J, request: &Req) -> Result<Vec<(String, String)>> {
    if j["databaseScripts"].is_null() {
        return Ok(vec![]);
    }
    let list = j["databaseScripts"]
        .as_array()
        .context("Expected a list of databaseScripts")?;
    let mut by_order = BTreeMap::new();
    let mut names = HashSet::new();
    for item in list {
        let name = item["fileName"]
            .as_str()
            .context("Missing script fileName")?;
        if !name.to_ascii_lowercase().ends_with(".sql")
            || name.contains(['/', '\\'])
            || name.chars().any(char::is_control)
            || !names.insert(name)
        {
            return deny(400, "Give each database script a distinct .sql filename");
        }
        let order = &item["orderId"];
        let n = order
            .as_u64()
            .or_else(|| order.as_str()?.parse().ok())
            .context("Expected a numeric orderId")?;
        let mut parts = request
            .parts
            .iter()
            .filter(|p| p.file.as_deref() == Some(name) || p.name == name);
        let part = parts.next().context("Missing database script")?;
        if parts.next().is_some() || part.bytes.len() > 16 << 20 {
            return deny(400, "Expected one script up to 16 MiB per filename");
        }
        let sql = std::str::from_utf8(&part.bytes).context("Scripts must be UTF-8")?;
        if by_order
            .insert(n, (name.to_owned(), sql.to_owned()))
            .is_some()
        {
            return deny(400, "Duplicate script orderId");
        }
    }
    Ok(by_order.into_values().collect())
}

/// A release label or ZIP filename can change between inspection and import.
pub fn scope(pkg: &papillon_package::Package) -> Result<String> {
    let mut apps: Vec<_> = pkg
        .objects
        .iter()
        .filter(|o| o.kind == "application")
        .map(|o| o.uuid.as_str())
        .collect();
    apps.sort_unstable();
    if let [id] = apps.as_slice() {
        return Ok(format!("app:{id}"));
    }
    if let Some(data) = pkg.files.get("META-INF/papillon-package-id") {
        let id = std::str::from_utf8(data)?.trim();
        if id.is_empty() || id.len() > 200 || id.chars().any(char::is_control) {
            bail!("Give META-INF/papillon-package-id a stable package identifier of 1 to 200 bytes")
        }
        return Ok(format!("package:{id}"));
    }
    if apps.is_empty() {
        // Preserve the history of legacy, unnamed, SQL-only packages.
        return Ok("unnamed".into());
    }
    Ok(format!(
        "apps:{:x}",
        Sha256::digest(serde_json::to_vec(&apps)?)
    ))
}

pub fn apply(
    c: &mut Conn,
    id: &str,
    user: &str,
    go: bool,
    pkg: &papillon_package::Package,
    extra: Vec<(String, String)>,
) -> Result<Vec<J>> {
    let embedded = &pkg.scripts;
    if embedded.is_empty() && extra.is_empty() {
        return Ok(vec![]);
    }
    if let Some((name, _)) = extra.iter().find(|(name, _)| embedded.contains_key(name)) {
        bail!("Duplicate database script {name}")
    }
    let scope = scope(pkg)?;
    let mut tx = c.transaction()?;
    if go {
        tx.batch_execute("set local lock_timeout='30s'; set local statement_timeout='5min'; select pg_advisory_xact_lock(7271002)")?;
    }
    let mut rows = vec![];
    for (name, sql) in embedded.iter().chain(extra.iter().map(|(n, s)| (n, s))) {
        let hash = format!("{:x}", Sha256::digest(sql.as_bytes()));
        let prior = tx.query_opt(
            "select sha256,deployment,scope from pp_database_script where name=$1 and scope in ($2,'') order by scope limit 1",
            &[name, &scope],
        )?;
        // The very same script already ran under another scope (before scopes existed, or when the package's
        // scope changed, say from a patch without the application object): don't run it a second time
        let prior = match prior {
            Some(row) => Some(row),
            None => tx.query_opt(
                "select sha256,deployment,scope from pp_database_script where name=$1 and sha256=$2 and scope<>'' limit 1",
                &[name, &hash],
            )?,
        };
        let (status, deployment) = if let Some(row) = prior {
            if row.get::<_, String>(2).is_empty() {
                bail!("Cannot determine the application for {name} from deployment {}. Restore the original package and run papillon migrate", row.get::<_, String>(1))
            }
            if row.get::<_, String>(0) != hash {
                bail!(
                    "{name} differs from the applied script. Give the new migration a new filename"
                )
            }
            ("SKIPPED", row.get::<_, String>(1))
        } else if go {
            tx.execute("select pp_run_script($1)", &[sql])
                .with_context(|| {
                    format!("Database script {name} failed. This batch of scripts was rolled back")
                })?;
            tx.execute(
                "insert into pp_database_script(name,sha256,deployment,by,scope) values ($1,$2,$3,$4,$5)",
                &[name, &hash, &id, &user, &scope],
            )?;
            ("APPLIED", id.to_owned())
        } else {
            ("PENDING", String::new())
        };
        rows.push(
            json!({"scope":scope,"fileName":name, "sha256":hash, "status":status, "deployment":deployment}),
        );
    }
    tx.commit()?;
    Ok(rows)
}
