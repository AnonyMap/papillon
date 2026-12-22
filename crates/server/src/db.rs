use anyhow::Result;
#[cfg(target_arch = "wasm32")]
pub use postgres::{Conn, Pool};
#[cfg(not(target_arch = "wasm32"))]
pub use native::*;

pub const SCHEMA_VERSION: i64 = 11;

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use crate::config::Config;
    use anyhow::{Context, Result};
    use tokio_postgres_rustls::MakeRustlsConnect;
    use r2d2_postgres::PostgresConnectionManager;
    pub type Pool = r2d2::Pool<PostgresConnectionManager<MakeRustlsConnect>>;
    pub type Conn = r2d2::PooledConnection<PostgresConnectionManager<MakeRustlsConnect>>;
    pub fn pool(c: &Config) -> Result<Pool> {
        limited_pool(c, c.int("db.pool") as u32, 2)
    }
    pub fn oauth_pool(c: &Config) -> Result<Pool> {
        // Rotation must commit independently even if every request is in a transaction.
        limited_pool(c, 8, 0)
    }
    fn limited_pool(c: &Config, max: u32, idle: u32) -> Result<Pool> {
        // Open connections as they're needed and close idle ones, so a rollout's extra pods fit under PostgreSQL's max_connections.
        r2d2::Pool::builder().max_size(max).min_idle(Some(idle)).idle_timeout(Some(std::time::Duration::from_secs(300)))
            .connection_timeout(std::time::Duration::from_secs(10)).build(PostgresConnectionManager::new(c.pg(), crate::tls::postgres(c)?))
            .with_context(|| format!("Can't connect to PostgreSQL at {}:{}. Check db.host, db.port, db.user and db.password", c.get("db.host"), c.get("db.port")))
    }
    /// The status to answer with when the database caused this error: 503 if no connection was free.
    /// A lost connection, a database shutting down or a primary that became a standby is 503 too: a failover is
    /// under way and the same request will work again shortly.
    pub fn failed(e: &anyhow::Error) -> Option<u16> {
        if e.chain().any(|x| x.is::<r2d2::Error>()) { return Some(503) }
        let pg = e.chain().find_map(|x| x.downcast_ref::<postgres::Error>())?;
        let passing = match pg.as_db_error() { None => std::error::Error::source(pg).is_some_and(|s| s.is::<std::io::Error>()), Some(d) => d.code().code().starts_with("57P") || d.code() == &postgres::error::SqlState::READ_ONLY_SQL_TRANSACTION };
        Some(if pg.is_closed() || passing { 503 } else { 500 })
    }
    /// Runs something without making the caller wait.
    pub fn background(f: impl FnOnce() + Send + 'static) { crate::deep(f); }
}
#[cfg(target_arch = "wasm32")]
pub fn failed(e: &anyhow::Error) -> Option<u16> { e.chain().any(|x| x.is::<postgres::Error>()).then_some(500) }
/// A browser worker has one thread, so the caller waits after all.
#[cfg(target_arch = "wasm32")]
pub fn background(f: impl FnOnce()) { f() }
/// These can surface during a write or later, when COMMIT checks deferred constraints.
/// Never expose the constraint name or the other record's values.
pub fn conflict(code: &str) -> Option<&'static str> {
    match code {
        "23505" => Some("Another record already uses this value. Choose a different value"),
        "23503" => Some("A related record is missing or still in use. Check the related records and try again"),
        "23P01" => Some("This change conflicts with another record. Check the values and try again"),
        "40001" | "40P01" | "55P03" => Some("Another change is in progress. Refresh and try again"),
        _ => None,
    }
}

/// Creates or updates tables. Safe to run from several nodes at once.
pub fn migrate(p: &Pool, log: &crate::log::Log) -> Result<()> {
    let mut c = p.get()?;
    // Keep the migration lock across the commit and all four concurrent builds.
    // A blocking SELECT could hold an old snapshot that the index builder needs to drain.
    #[cfg(not(target_arch = "wasm32"))]
    {
        let start = std::time::Instant::now();
        let mut report = 5;
        while !c.query_one("select pg_try_advisory_lock(7271001)", &[])?.get::<_, bool>(0) {
            if start.elapsed().as_secs() >= report {
                log.warn("Waiting for another node to finish migrating the database (advisory lock 7271001)");
                report += 30;
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
    }
    let result = migrate_locked(&mut c, log);
    #[cfg(not(target_arch = "wasm32"))]
    let result = result.and_then(|_| concurrent_indexes(&mut c, p, log));
    #[cfg(not(target_arch = "wasm32"))]
    c.execute("select pg_advisory_unlock(7271001)", &[])?;
    result
}

// Both sides of the user-or-group filter need an index for sparse assignments.
// Statistics for lower(id) let the planner start with recent tasks for busy assignees.
const INDEXES: &[(&str, &str, &str)] = &[
    ("pp_monitor_order", "pp_process", "((status='paused') desc, started_at desc)"),
    ("pp_task_open_date", "pp_task", "(created_at desc) where status in ('assigned','accepted')"),
    ("pp_assignee_user", "pp_task_assignee", "(lower(id),task)"),
    ("pp_assignee_group", "pp_task_assignee", "(id,task) where kind='group'"),
];

#[cfg(not(target_arch = "wasm32"))]
fn index_command(c: &mut Conn, pool: &Pool, log: &crate::log::Log, name: &str, sql: &str) -> Result<()> {
    use std::sync::mpsc;
    use std::time::Duration;
    let pid: i32 = c.query_one("select pg_backend_pid()", &[])?.get(0);
    // The builder is busy. Take short snapshots on another connection, without
    // holding a transaction open between reports or logging anyone's SQL.
    std::thread::scope(|scope| {
        let (done, wait) = mpsc::channel::<()>();
        scope.spawn(move || {
            let mut interval = Duration::from_secs(5);
            while let Err(mpsc::RecvTimeoutError::Timeout) = wait.recv_timeout(interval) {
                interval = Duration::from_secs(30);
                let detail = pool.try_get().and_then(|mut observer| observer.query_opt(
                    "select concat_ws(', ', i.phase, a.wait_event_type || ' ' || a.wait_event,
                        'blocking PIDs ' || pg_blocking_pids(a.pid)::text)
                     from pg_stat_activity a left join pg_stat_progress_create_index i using(pid)
                     where a.pid=$1", &[&pid]).ok().flatten());
                let status = detail.as_ref().map_or("check pg_stat_activity for this PID", |r| r.get(0));
                log.warn(&format!("Index {name} still in progress (PostgreSQL PID {pid}): {status}"));
            }
        });
        let result = c.batch_execute(sql);
        drop(done);
        Ok(result?)
    })
}

#[cfg(not(target_arch = "wasm32"))]
fn concurrent_indexes(c: &mut Conn, pool: &Pool, log: &crate::log::Log) -> Result<()> {
    for &(name, table, definition) in INDEXES {
        // A cancelled CREATE leaves an invalid index. IF NOT EXISTS would silently keep it.
        // Check on every start, even when the schema fingerprint was already committed.
        if let Some(r) = c.query_opt("select indisvalid from pg_index where indexrelid=to_regclass($1)
            and indrelid=to_regclass($2) and not indisunique", &[&name, &table])? {
            if r.get::<_, bool>(0) { continue }
            log.warn(&format!("Rebuilding incomplete index {name}"));
            index_command(c, pool, log, name, &format!("drop index concurrently {name}"))?;
        }
        log.info(&format!("Building {name} concurrently"));
        index_command(c, pool, log, name, &format!("create index concurrently {name} on {table} {definition}"))?;
    }
    Ok(())
}

fn migrate_locked(c: &mut Conn, log: &crate::log::Log) -> Result<()> {
    let mut t = c.transaction()?;
    #[cfg(target_arch = "wasm32")]
    t.execute("select pg_advisory_xact_lock(7271001)", &[])?;
    // DDL locks whole tables even when nothing changes. A node starting next to busy ones
    // skips it when this exact schema.sql is already applied, so it can't deadlock with them.
    let sql = include_str!("schema.sql");
    let fingerprint = { use std::hash::{Hash, Hasher}; let mut h = std::hash::DefaultHasher::new(); sql.hash(&mut h); format!("{}:{:016x}", SCHEMA_VERSION, h.finish()) };
    let applied = t.query_one("select to_regclass('pp_setting') is not null", &[])?.get::<_, bool>(0)
        // Written in the same transaction as 'schema': an older Papillon that rewrites 'schema' alone invalidates it
        && t.query_opt("select 1 from pp_setting f join pp_setting v on v.key='schema' and v.xmin=f.xmin where f.key='schema-sql' and f.value=to_jsonb($1::text)", &[&fingerprint])?.is_some();
    if !applied {
        t.batch_execute(sql)?;
        // The browser sample has a single worker and no other writers.
        #[cfg(target_arch = "wasm32")]
        for &(name, table, definition) in INDEXES {
            t.batch_execute(&format!("create index if not exists {name} on {table} {definition}"))?;
        }
    }
    t.batch_execute(include_str!("repairs.sql"))?;
    let v = t.query_opt("select value from pp_setting where key='schema'", &[])?
        .and_then(|r| r.get::<_, serde_json::Value>(0).as_i64()).unwrap_or(0);
    if v > SCHEMA_VERSION { anyhow::bail!("This database was used by a newer Papillon (schema {v}; this version knows {SCHEMA_VERSION}). Upgrade Papillon instead") }
    if v < 11 {
        // Also repair unbound jobs on databases that already reached schema 10.
        for row in t.query("update pp_job j set payload=j.payload || jsonb_build_object('runAs',o.updated_by)
            from pp_object o where j.kind='start' and o.kind='processModel' and o.uuid=j.payload->>'model'
            and coalesce(j.payload->>'runAs','')='' returning o.uuid,j.id,o.updated_by", &[])? {
            let job: i64 = row.get(1);
            let user: &str = row.get(2);
            crate::store::audit(&mut t,"system","schedule-migrate",row.get(0),&format!("Job {job} runs as {user}"))?;
        }
    }
    if v < 9 { t.batch_execute("update pp_user u set last_sign_in=l.at from (select lower(username) as name,max(at) as at from pp_login where ok group by lower(username)) l where lower(u.username)=l.name")?; }
    if v < 7 { crate::records::migrate_lists(&mut t)?; }
    let embedded = if v < 6 { crate::records::migrate_embedded(&mut t)? } else { Vec::new() };
    // Shared by every node of this database, independent of bucket credentials.
    #[cfg(not(target_arch = "wasm32"))]
    t.execute("insert into pp_setting values ('document-environment',to_jsonb(gen_random_uuid())) on conflict (key) do nothing", &[])?;
    crate::pins::backfill(&mut t)?;
    reread(&mut t)?;
    // Never guess ownership and replay a previously applied migration.
    for row in t.query("select distinct deployment from pp_database_script where scope=''", &[])? {
        let id: String = row.get(0);
        let artifact = t.query_opt("select artifact from pp_deployment where id=$1", &[&id])?
            .and_then(|r| r.get::<_, Option<Vec<u8>>>(0));
        let Some(zip) = artifact else { continue };
        let Ok(pkg) = papillon_package::read(&zip) else { continue };
        if pkg.problems.iter().any(|p| p.error) { continue }
        let Ok(scope) = crate::scripts::scope(&pkg) else { continue };
        t.execute("update pp_database_script set scope=$1 where scope='' and deployment=$2", &[&scope, &id])?;
    }
    t.execute("insert into pp_setting values ('schema', $1) on conflict (key) do update set value=$1", &[&serde_json::json!(SCHEMA_VERSION)])?;
    t.execute("insert into pp_setting values ('schema-sql', to_jsonb($1::text)) on conflict (key) do update set value=excluded.value", &[&fingerprint])?;
    t.commit()?;
    for (column, converted, skipped) in embedded {
        let line = format!("Embedded values in {column} converted {converted}, skipped {skipped}");
        if skipped > 0 { log.warn(&line) } else { log.info(&line) }
    }
    Ok(())
}
/// Raise this when the package reader learns something about objects that are already here.
const READER: i64 = 1;
/// Reads stored record types and constants again after an upgrade, so a fix to the reader reaches applications
/// imported before it. The XML is what was imported or saved, and isn't changed.
fn reread(t: &mut postgres::Transaction) -> Result<()> {
    let had = t.query_opt("select value from pp_setting where key='reader'", &[])?.and_then(|r| r.get::<_, serde_json::Value>(0).as_i64()).unwrap_or(0);
    // Saving an object takes the same lock
    t.execute("select pg_advisory_xact_lock(7271002)", &[])?;
    // An older node still running during an upgrade saves record types without what this version reads from them
    for r in t.query("select uuid,path,xml,data from pp_object where kind in ('recordType','constant') and not deleted
        and ($1 or jsonb_path_exists(data, '$.actions[*] ? (!exists(@.guided))') or jsonb_path_exists(data, '$.views[*] ? (!exists(@.guided))'))", &[&(had < READER)])? {
        let (id, path, xml): (String, String, String) = (r.get(0), r.get(1), r.get(2));
        let Ok(o) = papillon_package::parse_object(&path, &xml) else { continue };
        if o.uuid != id || o.data == r.get::<_, serde_json::Value>(3) { continue }
        t.execute("update pp_object set data=$2, rev=nextval('pp_rev') where uuid=$1", &[&id, &o.data])?;
    }
    t.execute("insert into pp_setting values ('reader', to_jsonb($1::bigint)) on conflict (key) do update set value=excluded.value", &[&READER])?;
    Ok(())
}
pub fn ident(s: &str) -> String { format!("\"{}\"", s.replace('"', "\"\"")) }
