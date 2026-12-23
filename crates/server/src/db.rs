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
    use r2d2::ManageConnection;
    pub type Pool = r2d2::Pool<Manager>;
    pub type Conn = r2d2::PooledConnection<Manager>;

    /// Row rules read through relationships look costly to the planner, so PostgreSQL compiled them to machine code.
    /// That took 200 ms for queries that run in 10.
    const NO_JIT: &str = "set jit = off";
    pub struct Manager {
        pg: PostgresConnectionManager<MakeRustlsConnect>,
        routines: bool,
    }
    impl ManageConnection for Manager {
        type Connection = postgres::Client;
        type Error = postgres::Error;
        fn connect(&self) -> Result<postgres::Client, postgres::Error> {
            let mut c = self.pg.connect()?;
            c.batch_execute(NO_JIT)?;
            Ok(c)
        }
        fn has_broken(&self, c: &mut postgres::Client) -> bool { self.pg.has_broken(c) }
        fn is_valid(&self, c: &mut postgres::Client) -> Result<(), postgres::Error> {
            // Replace the checkout ping on nodes exposing routines. SET can
            // survive commit even when followed by SET LOCAL. Wait until the
            // transaction is over. A failed reset discards the connection.
            // This is DISCARD ALL without dropping prepared statements: the client keeps some to look up custom types.
            if self.routines { c.batch_execute(&format!("close all; set session authorization default; reset all; {NO_JIT}; unlisten *; select pg_advisory_unlock_all(); discard temp; discard sequences")) } else { self.pg.is_valid(c) }
        }
    }
    pub fn pool(c: &Config) -> Result<Pool> {
        limited_pool(c, c.int("db.pool") as u32, 2)
    }
    pub fn oauth_pool(c: &Config) -> Result<Pool> {
        // Rotation must commit independently even if every request is in a transaction.
        limited_pool(c, 8, 0)
    }
    fn limited_pool(c: &Config, max: u32, idle: u32) -> Result<Pool> {
        // Open connections as they're needed and close idle ones, so a rollout's extra pods fit under PostgreSQL's max_connections.
        let pg = PostgresConnectionManager::new(c.pg(), crate::tls::postgres(c)?);
        let routines = !c.get("procedures.query").is_empty() || !c.get("procedures.save").is_empty();
        r2d2::Pool::builder().test_on_check_out(true).max_size(max).min_idle(Some(idle)).idle_timeout(Some(std::time::Duration::from_secs(300)))
            .connection_timeout(std::time::Duration::from_secs(10)).build(Manager { pg, routines })
            .with_context(|| format!("Can't connect to PostgreSQL at {}:{}. Check db.host, db.port, db.user and db.password", c.get("db.host"), c.get("db.port")))
    }
    pub fn pressure(e: &anyhow::Error) -> Option<super::Pressure> {
        if e.chain().any(|x| x.is::<r2d2::Error>()) { return Some(super::BUSY) }
        let pg = e.chain().find_map(|x| x.downcast_ref::<postgres::Error>())?;
        super::pressure_code(pg.code()?.code())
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
/// Keep SQL text, paths and row values out of both the response and repeated incident logs.
#[derive(Clone, Copy)]
pub struct Pressure { pub status: u16, pub cause: &'static str, pub message: &'static str }
impl Pressure {
    /// Where it happened, and why the server got no connection.
    pub fn detail(&self, place: &str, e: &anyhow::Error) -> String {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(x) = e.chain().find_map(|x| x.downcast_ref::<r2d2::Error>()) { return format!("{place}: {x}") }
        let _ = e;
        place.into()
    }
}
const BUSY: Pressure = Pressure { status: 503, cause: "No database connection available", message: "No database connection is available. Wait a moment and try again." };
pub fn pressure_code(code: &str) -> Option<Pressure> {
    Some(match code {
        "53300" => BUSY,
        "53100" => Pressure { status: 507, cause: "PostgreSQL disk full (53100)", message: "The database is out of disk space. Ask an administrator to free space before trying again." },
        // PostgreSQL uses the same code when an administrator cancels the query.
        "57014" => Pressure { status: 500, cause: "PostgreSQL statement timeout or cancellation (57014)", message: "The database query timed out or was cancelled. Try again. If it keeps happening, contact an administrator." },
        _ => return None,
    })
}
#[cfg(target_arch = "wasm32")]
pub fn pressure(_: &anyhow::Error) -> Option<Pressure> { None }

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

/// Whether a statement gave up waiting for a lock
#[cfg(not(target_arch = "wasm32"))]
pub fn locked(e: &postgres::Error) -> bool { e.code().is_some_and(|c| c.code() == "55P03") }
#[cfg(target_arch = "wasm32")]
pub fn locked(e: &postgres::Error) -> bool { e.as_db_error().is_some_and(|d| d.code() == "55P03") }

/// Where a running node logs what the generic messages above leave out.
pub static CONFLICTS: std::sync::OnceLock<&'static crate::log::Log> = std::sync::OnceLock::new();
/// The message names the constraint and the table. The values are only in its detail, which isn't logged.
#[cfg(not(target_arch = "wasm32"))]
pub fn note_conflict(e: &postgres::error::DbError) { if let Some(log) = CONFLICTS.get() { log.warn(&format!("Data conflict {}: {}", e.code().code(), e.message())) } }
#[cfg(target_arch = "wasm32")]
pub fn note_conflict(_: &postgres::DbError) {}

/// Creates or updates tables. Safe to run from several nodes at once.
pub fn migrate(p: &Pool, log: &crate::log::Log) -> Result<()> {
    let mut c = p.get()?;
    #[cfg(target_arch = "wasm32")]
    return migrate_locked(&mut c, log);
    #[cfg(not(target_arch = "wasm32"))]
    {
        with_lock(&mut c, 7271001, log, |c| migrate_locked(c, log))?;
        // Builds before this one wait for 7271001 inside a transaction, and an index build waits for old transactions.
        // A lock of its own keeps the two from waiting for each other.
        with_lock(&mut c, 7271005, log, |c| concurrent_indexes(c, p, log))
    }
}

/// Runs something on one node at a time. Waits without an open transaction, and says who it's waiting for.
#[cfg(not(target_arch = "wasm32"))]
fn with_lock(c: &mut Conn, key: i32, log: &crate::log::Log, f: impl FnOnce(&mut Conn) -> Result<()>) -> Result<()> {
    let started = std::time::Instant::now();
    let mut next = 5;
    while !c.query_one("select pg_try_advisory_lock($1::int::bigint)", &[&key])?.get::<_, bool>(0) {
        if started.elapsed().as_secs() >= next {
            next += 60;
            let pid = c.query_opt("select pid from pg_locks where locktype='advisory' and granted and classid=0 and objid=$1::int::bigint::oid and objsubid=1
                and database=(select oid from pg_database where datname=current_database()) limit 1", &[&key])?.map_or(0, |r| r.get::<_, i32>(0));
            log.warn(&format!("Waiting for another node to finish updating the database (PostgreSQL process {pid})"));
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    let result = f(c);
    // The first error says what went wrong. A lost connection has dropped the lock already.
    let unlocked = c.execute("select pg_advisory_unlock($1::int::bigint)", &[&key]);
    result?;
    unlocked?;
    Ok(())
}

// Both sides of the user-or-group filter need an index for sparse assignments.
// Statistics for lower(id) let the planner start with recent tasks for busy assignees.
const INDEXES: &[(&str, &str, &str)] = &[
    ("pp_monitor_order", "pp_process", "((status='paused') desc, started_at desc)"),
    ("pp_quick_tasks", "pp_process", "(id) where status='active' and held_by='{}' and state ? 'quick'"),
    ("pp_task_open_newest", "pp_task", "(created_at desc,id desc) where status in ('assigned','accepted')"),
    ("pp_task_open_deadline", "pp_task", "(deadline,created_at desc,id desc) where status in ('assigned','accepted')"),
    ("pp_task_open_priority", "pp_task", "(priority,created_at desc,id desc) where status in ('assigned','accepted')"),
    // A whole batch can share a deadline. The worker only needs the first unlocked job.
    ("pp_job_due", "pp_job", "(run_at,id)"),
    ("pp_job_process", "pp_job", "((payload->>'process')) where kind in ('timer','delay','escalation','message')"),
    ("pp_task_handoffs", "pp_audit", "(target,at,id) where action in ('task-accept','task-reassign','task-return')"),
    ("pp_session_expires", "pp_session", "(expires)"),
    ("pp_ui_expires", "pp_ui", "(expires)"),
    ("pp_ui_done_expires", "pp_ui_done", "(expires)"),
    ("pp_bulk_expires", "pp_bulk", "(expires)"),
    ("pp_auth_state_expires", "pp_auth_state", "(expires)"),
    ("pp_api_key_expires", "pp_api_key", "(expires)"),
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
    // A time limit on the database role would cancel a long build on every start.
    c.batch_execute("set statement_timeout=0; set lock_timeout=0")?;
    let mut tries = 0;
    let result = loop {
        match build_indexes(c, pool, log) {
            // An older node updating the same tables can deadlock with a build. PostgreSQL stops one of them.
            Err(e) if tries < 10 && e.downcast_ref::<postgres::Error>().and_then(|e| e.code()) == Some(&postgres::error::SqlState::T_R_DEADLOCK_DETECTED) => {
                tries += 1;
                log.warn("An index build met another node's update. Trying again");
                std::thread::sleep(std::time::Duration::from_secs(1));
            }
            r => break r,
        }
    };
    let restored = c.batch_execute("reset statement_timeout; reset lock_timeout");
    result?;
    restored?;
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
fn build_indexes(c: &mut Conn, pool: &Pool, log: &crate::log::Log) -> Result<()> {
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
