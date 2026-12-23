//! The `papillon` command: server, operations and deployment client in one binary.
// The sample in a browser leaves some of this unused
#![cfg_attr(target_arch = "wasm32", allow(unused_imports, unused_variables, dead_code))]
#[cfg(not(target_arch = "wasm32"))]
mod legacy_tables;
mod procedures;
mod documents;
mod office;
mod pick;
mod replies;
mod excel;
mod word;
mod slides;
mod plugins;
mod components;
mod scripts;
mod timings;
mod health;
mod terms;
mod course;
mod admin; mod auth; mod portal; mod scim; mod sso; mod config; mod db; mod deploy; mod design; mod host; mod http; mod news; mod log; mod proc; mod records; mod store; mod studio; mod ui;
mod merge; mod styled;
mod pins;
// The sample talks to a PostgreSQL in the same page, through a small stand-in for the postgres crate
#[cfg(target_arch = "wasm32")]
extern crate papillon_pglite as postgres;
// A server has these; the sample that runs in a browser has `browser` in their place
#[cfg(target_arch = "wasm32")]
mod browser;
#[cfg(not(target_arch = "wasm32"))]
mod cli;
#[cfg(not(target_arch = "wasm32"))]
mod secrets;
mod cidr;
mod ruletests;
#[cfg(not(target_arch = "wasm32"))]
mod net;
#[cfg(not(target_arch = "wasm32"))]
pub mod ai;
#[cfg(not(target_arch = "wasm32"))]
mod oauth;
#[cfg(not(target_arch = "wasm32"))]
mod multipart;
#[cfg(not(target_arch = "wasm32"))]
mod s3;
#[cfg(not(target_arch = "wasm32"))]
mod mailbox;
#[cfg(not(target_arch = "wasm32"))]
mod totp;
#[cfg(not(target_arch = "wasm32"))]
mod tls;
#[cfg(not(target_arch = "wasm32"))]
mod web;
#[cfg(not(target_arch = "wasm32"))]
mod trace;
#[cfg(not(target_arch = "wasm32"))]
pub use cli::run;
use anyhow::{Context, Result};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

pub struct App { pub cfg: config::Config, pub pool: db::Pool, #[cfg(not(target_arch = "wasm32"))] pub oauth_pool: db::Pool, pub store: store::Store, pub log: log::Log, pub draining: AtomicBool, pub requests: AtomicU64, pub request_ms: AtomicU64 }

/// Runs this node until it is told to stop.
#[cfg(not(target_arch = "wasm32"))]
pub fn serve() -> Result<()> {
    let cfg = tls::load_config()?;
    if cfg.get("secret.key").len() < 16 { anyhow::bail!("secret.key is missing or too short. Run `papillon configure`, or set PAPILLON_SECRET_KEY") }
    let log = log::Log::new(&cfg.log_dir(), cfg.on("log.stdout"));
    log.info(&format!("Papillon {} starting, home {}", env!("CARGO_PKG_VERSION"), cfg.home.display()));
    tls::providers(&cfg)?;
    let pool = wait_for_db(&cfg, &log)?;
    records::live_pool(cfg.int("db.pool") as usize);
    db::migrate(&pool, &log)?;
    secrets::check_key(&mut *pool.get()?, cfg.get("secret.key"))?;
    store::seed(&pool)?;
    { let mut c = pool.get()?; sso::from_config(&cfg, &mut c).context("Single sign-on settings")?; }
    let app: &'static App = Box::leak(Box::new(App { oauth_pool: db::oauth_pool(&cfg)?, cfg, pool, store: Default::default(), log, draining: AtomicBool::new(false), requests: AtomicU64::new(0), request_ms: AtomicU64::new(0) }));
    let _ = db::CONFLICTS.set(&app.log);
    trace::start(app)?;
    first_admin(app)?;
    { let mut c = app.pool.get()?; let r = app.store.fresh(&mut c)?; app.log.info(&format!("{} design objects loaded", r.all().count()));
      match legacy_tables::warnings(&mut c, &r) {
          Ok(messages) => for m in messages { app.log.warn(&m) },
          Err(e) => app.log.warn(&format!("Could not check for legacy tables: {e:#}")),
      }
      // Older nodes count jobs they don't know (such as mail with attachments or Reply-To) as failing, and in the end park them
      let n = c.execute("update pp_job set attempts=0, error=null, run_at=now() where error like 'unknown job %' and kind = any($1)", &[&proc::JOB_KINDS])?;
      if n > 0 { app.log.info(&format!("{n} jobs an older node didn't know are queued again")) }
    }
    let addr = format!("{}:{}", app.cfg.get("server.host"), app.cfg.get("server.port"));
    beat(app)?;
    { let n = crate::deploy::close_interrupted(&mut app.pool.get()?)?; if n > 0 { app.log.warn(&format!("{n} deployments were cut off when their server stopped")) } }
    std::thread::spawn(move || loop { std::thread::sleep(std::time::Duration::from_secs(5)); if let Err(e) = beat(app) { app.log.error(&format!("heartbeat failed: {e:#}")) } });
    let engine = app.cfg.role("engine");
    if engine { deep(move || mailbox::worker(app)); }
    let workers: Vec<_> = if engine { (0..2).map(|i| deep(move || work(app, i == 0))).collect() } else { vec![] };
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().thread_stack_size(papillon_expr::STACK).max_blocking_threads((app.cfg.int("db.pool") as usize * 2).max(16)).build()?;
    // Engine-only nodes still answer health checks
    let r = rt.block_on(web::serve(app, &addr));
    app.draining.store(true, Ordering::SeqCst);
    for w in workers { let _ = w.join(); }
    // A node topology.xml expects shows as stopped. Any other leaves the list: Kubernetes never reuses a pod's name.
    // Hold the heartbeat lock so a beat already under way can't mark us seen after this
    if let Ok(mut c) = app.pool.get() {
        let _beat = BEAT.lock();
        STOPPED.store(true, Ordering::SeqCst);
        let q = if app.cfg.topology.nodes.iter().any(|t| t.name == app.cfg.node()) { "update pp_node set seen_at='epoch' where name=$1" } else { "delete from pp_node where name=$1" };
        let _ = c.execute(q, &[&app.cfg.node()]);
    }
    app.log.info("stopped");
    r
}
/// The database may start after us, for example in a container stack.
#[cfg(not(target_arch = "wasm32"))]
fn wait_for_db(cfg: &config::Config, log: &log::Log) -> Result<db::Pool> {
    for i in 1.. {
        match cfg.pg().connect(tls::postgres(cfg)?) {
            Ok(_) => break,
            // A wrong password or missing database won't fix itself
            Err(e) if e.as_db_error().is_some_and(|d| d.code() != &postgres::error::SqlState::CANNOT_CONNECT_NOW) || i >= 30 => return Err(e).with_context(|| format!("Can't use PostgreSQL at {}:{} as {}", cfg.get("db.host"), cfg.get("db.port"), cfg.get("db.user"))),
            Err(e) => { log.warn(&format!("waiting for PostgreSQL ({i}/30): {e}")); std::thread::sleep(std::time::Duration::from_secs(2)) }
        }
    }
    db::pool(cfg)
}
#[cfg(not(target_arch = "wasm32"))]
fn first_admin(app: &App) -> Result<()> {
    let mut c = app.pool.get()?;
    c.batch_execute("begin; select pg_advisory_xact_lock(7271003)")?;
    if c.query_one("select count(*) from pp_user", &[])?.get::<_, i64>(0) == 0 {
        let p = match std::env::var("PAPILLON_ADMIN_PASSWORD_FILE") { Ok(f) => Some(std::fs::read_to_string(&f).with_context(|| format!("can't read {f}"))?.trim().to_string()), Err(_) => std::env::var("PAPILLON_ADMIN_PASSWORD").ok() };
        match p { Some(p) => { admin::add_user(&mut c, "admin", "", "", "", "admin", Some(&p))?; app.log.info("created the first administrator, named admin") } None => app.log.warn("there are no users yet. Run `papillon user add admin --role admin`") }
    }
    c.batch_execute("commit")?;
    Ok(())
}
/// Taken by each heartbeat and by shutdown, so a stopping node stays marked stopped
static BEAT: std::sync::Mutex<()> = std::sync::Mutex::new(());
static STOPPED: AtomicBool = AtomicBool::new(false);
/// A thread with room for deeply nested rules.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn deep(f: impl FnOnce() + Send + 'static) -> std::thread::JoinHandle<()> {
    std::thread::Builder::new().stack_size(papillon_expr::STACK).spawn(f).expect("start a thread")
}
fn beat(app: &App) -> Result<()> {
    let mut c = app.pool.get()?;
    let _beat = BEAT.lock();
    // Draining nodes keep beating: they still run work. Only the final stop ends it.
    if STOPPED.load(Ordering::SeqCst) { return Ok(()) }
    // The alarm's cause may also stop this read. The node must keep beating regardless
    if let Err(e) = crate::store::end_alarm_when_linked(&mut *c) { app.log.error(&format!("audit chain check failed: {e:#}")) }
    let expected: Vec<&str> = app.cfg.topology.nodes.iter().map(|t| t.name.as_str()).collect();
    let forget = app.cfg.effective(&mut c, "node.forget-hours")?.parse::<u64>().unwrap_or(0).clamp(1, 100_000) as i32;
    c.execute("delete from pp_node where seen_at > 'epoch' and seen_at < now() - make_interval(hours => $1) and not name = any($2)", &[&forget, &expected])?;
    c.execute("insert into pp_node (name,address,roles,version,started_at,seen_at,overrides,pause_beat) values ($1,$2,$3,$4,now(),now(),$6,now()) on conflict (name) do update set pause_beat=now(),address=$2, roles=$3, version=$4, overrides=$6, seen_at=now(), started_at=case when $5 then now() else pp_node.started_at end",
        &[&app.cfg.node(), &format!("{}:{}", config::hostname(), app.cfg.get("server.port")), &app.cfg.get("node.roles"), &env!("CARGO_PKG_VERSION"), &!STARTED.swap(true, Ordering::SeqCst), &app.cfg.overrides()])?;
    Ok(())
}
static STARTED: AtomicBool = AtomicBool::new(false);
#[cfg(not(target_arch = "wasm32"))]
fn work(app: &'static App, tidy: bool) {
    let mut last = std::time::Instant::now() - std::time::Duration::from_secs(3600);
    while !app.draining.load(Ordering::SeqCst) {
        if tidy && last.elapsed().as_secs() > 600 { last = std::time::Instant::now(); if let Err(e) = app.pool.get().map_err(Into::into).and_then(|mut c| proc::cleanup(&mut c, &app.cfg)) { crate::store::note_failure(&e); app.log.error(&format!("cleanup failed: {e:#}")) } }
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| proc::work(app, !tidy)));
        match r { Ok(Ok(true)) => {} Ok(Ok(false)) => std::thread::sleep(std::time::Duration::from_millis(500)), Ok(Err(e)) => { crate::store::note_failure(&e); app.log.error(&format!("job worker: {e:#}")); std::thread::sleep(std::time::Duration::from_secs(3)) } Err(_) => { app.log.error("job worker crashed and was restarted"); std::thread::sleep(std::time::Duration::from_secs(3)) } }
    }
}
