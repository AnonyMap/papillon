use crate::config::{Config, SECRETS, SETTINGS};
use crate::{admin, db, deploy};
use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand};
use serde_json::{json, Value as J};
use std::io::{BufRead, IsTerminal, Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Parser)]
#[command(name = "papillon", version, about = "Self-hosted low-code platform that reads and writes Appian application packages", after_help = "Settings live in $PAPILLON_HOME/conf (default: ./run/conf). Environment variables such as PAPILLON_DB_HOST win over files.")]
struct Cli { #[command(subcommand)] cmd: Cmd }
#[derive(Subcommand)]
enum Cmd {
    /// Create or change this node's configuration
    Configure { /// Take values from --set and the environment instead of asking
        #[arg(long)] unattended: bool, /// name=value, can be repeated
        #[arg(long = "set")] set: Vec<String> },
    /// List every setting with its value and meaning
    Settings,
    /// Check the configuration, database and cluster, and say what is wrong
    Doctor,
    /// Preview schema 6 embedded values in the configured database without changing it
    CheckEmbedded { #[arg(long)] json: bool },
    /// Create or update database tables, then exit
    Migrate { #[command(subcommand)] kind: Option<Migration> },
    /// Maintain the database encryption key offline
    Secret { #[command(subcommand)] cmd: SecretCmd },
    /// Move current and archived document bytes to S3, or back to PostgreSQL
    MigrateDocuments {
        #[arg(long)] to_database: bool,
        /// Claim a dedicated bucket even with orphaned keys, or upgrade its matching legacy marker
        #[arg(long, conflicts_with = "to_database")] adopt: bool,
        /// Adopt the bucket even if it has files this database doesn't know
        #[arg(long, requires = "adopt")] yes: bool,
    },
    /// Maintain the document store
    Documents { #[command(subcommand)] cmd: DocumentsCmd },
    /// Run in the foreground
    Serve,
    /// Run in the background
    Start,
    /// Stop a node started with `start`, letting open requests finish
    Stop,
    Restart,
    /// Show this node and the cluster
    Status,
    /// Exit with 0 if a node is ready for traffic
    Health { #[arg(long)] url: Option<String>,
        /// Fetch the full admin risk report instead of probing readiness
        #[arg(long)] json: bool,
        #[arg(long, env = "PAPILLON_API_KEY", hide_env_values = true)] key: Option<String> },
    /// Ask the AI service in the ai.* settings, to check it works
    Ai {
        #[arg(default_value = "Reply with the single word: ready")] prompt: String,
        /// Ask for a structured answer with this field, as in the Answer section: name or name=description. Repeat for more
        #[arg(long = "field")] fields: Vec<String>,
    },
    /// Show a log: server, audit or deployments
    Logs { #[arg(default_value = "server")] name: String, #[arg(short, long)] follow: bool, #[arg(short = 'n', long, default_value_t = 50)] lines: usize },
    /// Verify the database audit chain
    Audit { #[command(subcommand)] cmd: AuditCmd },
    /// Review this node's configured safeguards
    Security { #[command(subcommand)] cmd: SecurityCmd },
    /// Set up and check a training database
    Starter { #[command(subcommand)] cmd: StarterCmd },
    /// Manage people
    User { #[command(subcommand)] cmd: UserCmd },
    /// Manage API keys
    Key { #[command(subcommand)] cmd: KeyCmd },
    /// Save the database and configuration to one file
    Backup { file: Option<PathBuf> },
    /// Replace the database with a backup
    Restore { file: PathBuf, /// Confirm that current data will be replaced
        #[arg(long)] yes: bool },
    /// Check installed table mappings, or inspect a package offline
    Check { package: Option<PathBuf>, #[arg(long)] json: bool },
    /// Run saved rule and decision cases in an application by UUID
    Test { app: String, #[arg(long)] junit: Option<PathBuf>, #[command(flatten)] to: Target },
    /// Deploy to a running environment through its deployment API
    Deploy { #[command(subcommand)] cmd: DeployCmd },
}
#[derive(Subcommand)]
enum Migration {
    /// Seal older process and task values with the configured key
    EncryptedText {
        /// Close all screens, losing unsent edits and old plaintext copies
        #[arg(long)] discard_screens: bool,
    },
}
#[derive(Subcommand)]
enum SecretCmd {
    /// Re-encrypt database secrets. Install the new key on all nodes after success
    Rotate { #[arg(long)] new_key_file: PathBuf },
}
#[derive(Subcommand)]
enum StarterCmd {
    /// Check saved Wheel Desk work in this database (all ten Associate labs by default)
    Check {
        /// Show only this lab (1–10)
        #[arg(long, value_parser = clap::value_parser!(u8).range(1..=10), conflicts_with="all")]
        lab: Option<u8>,
        /// Show every Associate lab
        #[arg(long)] all: bool,
    },
    /// Load Kestrel Cycleworks and print three one-time passwords (training only)
    Install,
}
#[derive(Subcommand)]
enum AuditCmd { Verify }
#[derive(Subcommand)]
enum SecurityCmd {
    /// Report local policy checks, not an authorization decision
    Check { #[arg(long)] json: bool, #[arg(long, default_value="dod", value_parser=["dod","fedramp-moderate"])] profile: String }
}
#[derive(Subcommand)]
enum UserCmd { List, /// Add someone. Prints a one-time password unless --password-stdin is used
    Add { name: String, #[arg(long, default_value = "user")] role: String, #[arg(long, default_value = "")] email: String, #[arg(long, default_value = "")] first_name: String, #[arg(long, default_value = "")] last_name: String, #[arg(long)] password_stdin: bool, /// Add them to this group, by name. Can be repeated
        #[arg(long)] group: Vec<String>,
        /// First day the account is unavailable (YYYY-MM-DD, UTC)
        #[arg(long)] expires: Option<chrono::NaiveDate> },
    /// Set a new password, clear lockouts and sign them out everywhere
    Reset { name: String, #[arg(long)] password_stdin: bool } }
#[derive(Subcommand)]
enum DocumentsCmd {
    /// Delete unreferenced Papillon objects from this environment's dedicated S3 bucket
    Sweep { #[arg(long)] dry_run: bool },
}
#[derive(Subcommand)]
enum KeyCmd { List, /// Create a key that acts as a user. The key is shown once
    Add { name: String, #[arg(long)] user: String, /// Expire after this many days (default: never)
        #[arg(long)] days: Option<i32> }, Revoke { id: String } }
#[derive(clap::Args)]
struct Target { /// Address of the environment
    #[arg(long, env = "PAPILLON_URL", default_value = "http://localhost:8080")] url: String, /// API key
    #[arg(long, env = "PAPILLON_API_KEY", hide_env_values = true)] key: String }
#[derive(clap::Args)]
struct Source {
    #[arg(long, env = "PAPILLON_FROM_URL")] from_url: String,
    #[arg(long, env = "PAPILLON_FROM_KEY", hide_env_values = true)] from_key: String,
    /// Application or object UUIDs to export
    #[arg(required = true)] uuids: Vec<String>,
}
#[derive(Subcommand)]
enum DeployCmd {
    /// Compare a ZIP or live source with the target
    Compare { #[arg(long)] package: Option<PathBuf>, #[arg(long, env = "PAPILLON_FROM_URL")] from_url: Option<String>,
        #[arg(long, env = "PAPILLON_FROM_KEY", hide_env_values = true)] from_key: Option<String>,
        #[arg(conflicts_with = "package", required_unless_present = "package")] uuids: Vec<String>, #[command(flatten)] to: Target },
    /// Export directly to another environment after a target inspection
    Promote { #[command(flatten)] from: Source, #[arg(long)] customization: Option<PathBuf>, #[arg(long)] name: Option<String>, #[command(flatten)] to: Target },
    /// Check a package against the environment without changing it
    Inspect { package: PathBuf, #[arg(long)] customization: Option<PathBuf>, #[command(flatten)] to: Target },
    Import { package: PathBuf, #[arg(long)] customization: Option<PathBuf>, #[arg(long)] name: Option<String>, #[command(flatten)] to: Target },
    /// Export an application or objects by UUID, optionally with admin console settings
    Export {
        #[arg(required_unless_present = "admin_console_setting")] uuids: Vec<String>,
        /// Include branding, calendars, css-profiles, settings or an editable setting name. Repeat for more.
        #[arg(long)] admin_console_setting: Vec<String>,
        #[arg(short, long)] out: PathBuf, #[command(flatten)] to: Target
    },
}

pub fn run() -> Result<()> {
    #[cfg(feature = "fips")]
    crate::tls::install_fips()?;
    match Cli::parse().cmd {
        Cmd::Configure { unattended, set } => configure(unattended, set),
        Cmd::Settings => settings(),
        Cmd::Doctor => doctor(),
        Cmd::Health { json: true, url, key } => {
            let key = key.context("Set PAPILLON_API_KEY to an administrator key for the risk report")?;
            let url = match url.or_else(|| std::env::var("PAPILLON_URL").ok()) { Some(u) => u, None => local(&crate::tls::load_config()?) };
            let (status, body) = get(&format!("{}/suite/api/admin/health",url.trim_end_matches('/')), Some(&key))?;
            if status != 200 { bail!("Health report returned HTTP {status}: {body}") }
            let report: J = serde_json::from_str(&body)?;
            println!("{report}");
            Ok(())
        }
        Cmd::Secret { cmd: SecretCmd::Rotate { new_key_file } } => {
            let next = std::fs::read_to_string(new_key_file)?;
            crate::secrets::maintain(&Config::load()?, Some(next.trim()), false)
        }
        Cmd::CheckEmbedded { json } => {
            let c = Config::load()?;
            let mut db = c.pg().connect(crate::tls::postgres(&c)?).context("Can't connect to PostgreSQL")?;
            crate::records::preview::check(&mut db, json)
        }
        Cmd::Migrate { kind: Some(Migration::EncryptedText { discard_screens }) } =>
            crate::secrets::maintain(&Config::load()?, None, discard_screens),
        Cmd::Migrate { kind: None } => {
            let c = Config::load()?;
            let p = db::pool(&c)?;
            // An explicit migrate always applies the whole schema, for example to restore a dropped index
            let _ = p.get()?.execute("delete from pp_setting where key='schema-sql'", &[]);
            db::migrate(&p, &crate::log::Log::new(&c.log_dir(), true))?;
            crate::store::seed(&p)?;
            println!("The database is up to date (schema {})", db::SCHEMA_VERSION);
            Ok(())
        }
        Cmd::Documents { cmd: DocumentsCmd::Sweep { dry_run } } => crate::s3::sweep(&crate::tls::load_config()?, dry_run),
        Cmd::MigrateDocuments { to_database, adopt, yes } => crate::s3::migrate(&crate::tls::load_config()?, to_database, adopt, yes),
        Cmd::Serve => crate::serve(),
        Cmd::Start => start(),
        Cmd::Stop => stop(),
        Cmd::Restart => { stop()?; start() }
        Cmd::Status => status(),
        Cmd::Health { url, .. } => { let c = crate::tls::load_config()?; let u = url.unwrap_or_else(|| local(&c)); let (code, j) = get(&format!("{}/health/ready", u.trim_end_matches('/')), None)?; println!("{j}"); if code == 200 { Ok(()) } else { bail!("not ready") } }
        Cmd::Ai { prompt, fields } => {
            let c = crate::tls::load_config()?;
            if !crate::ai::enabled(&c) { bail!("AI is turned off: set ai.provider (anthropic, bedrock, vertex, azure or openai) and the other ai.* settings") }
            let fields: Vec<(String, String)> = fields.iter().map(|f| f.split_once('=').map_or((f.trim().to_string(), String::new()), |(n, d)| (n.trim().to_string(), d.trim().to_string()))).collect();
            let a = crate::ai::ask(&c, &crate::ai::Ask { system: String::new(), prompt, max_tokens: if fields.is_empty() { 256 } else { 4096 }, fields, docs: vec![] })?;
            match &a.data { Some(d) => println!("{}", serde_json::to_string_pretty(d)?), None => println!("{}", a.text.trim()) }
            eprintln!("{} {}: {} tokens in, {} out", c.get("ai.provider"), a.model, a.input_tokens, a.output_tokens);
            Ok(())
        }
        Cmd::Logs { name, follow, lines } => logs(&name, follow, lines),
        Cmd::Audit { cmd: AuditCmd::Verify } => {
            let (_,p) = pool()?;
            if let Some(id) = broken_link(&mut p.get()?)? { bail!("Audit chain broken at row {id}") }
            println!("Audit chain intact");
            Ok(())
        }
        Cmd::Security { cmd: SecurityCmd::Check { json,profile } } => security_check(&profile,json),
        Cmd::Starter { cmd: StarterCmd::Check { lab, .. } } => {
            let (cfg, p) = pool()?;
            let report = crate::course::check(&cfg, &mut p.get()?)?;
            let mut out = std::io::stdout().lock();
            writeln!(out, "{}", report.heading)?;
            for l in report.labs {
                if lab.is_some_and(|n| usize::from(n) != l.number) { continue }
                let status = if l.missing.is_empty() { "Done" } else { "Missing" };
                writeln!(out, "Lab {} · {status} · {}", l.number, l.title)?;
                for item in l.done { writeln!(out, "  Done · {item}")? }
                for item in l.missing { writeln!(out, "  Missing · {item}")? }
            }
            Ok(())
        }
        Cmd::Starter { cmd: StarterCmd::Install } => starter(),
        Cmd::User { cmd } => user(cmd),
        Cmd::Key { cmd } => key(cmd),
        Cmd::Backup { file } => backup(file),
        Cmd::Restore { file, yes } => restore(&file, yes),
        Cmd::Check { package: Some(package), json } => check(&package, json),
        Cmd::Check { package: None, json } => {
            let (_, pool) = pool()?;
            let mut c = pool.get()?;
            let reg = crate::store::Store::default().fresh(&mut c)?;
            let messages = crate::legacy_tables::warnings(&mut c, &reg)?;
            if json { println!("{}", json!({"warnings": messages})) }
            else if messages.is_empty() { println!("No legacy data store rows found.") }
            else { for m in messages { println!("WARNING  {m}") } }
            Ok(())
        },
        Cmd::Test { app, junit, to } => {
            crate::tls::load_config()?;
            if app.is_empty() || !app.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')) { bail!("Supply an application UUID") }
            let url = format!("{}/suite/api/studio/apps/{app}/tests", to.url.trim_end_matches('/'));
            let response = crate::tls::http().redirects(0).build().post(&url)
                .set("appian-api-key", &to.key).set("Content-Type", "application/json").send_bytes(b"{}")?;
            if response.status() != 200 { bail!("Test runner returned HTTP {}", response.status()) }
            let report: J = serde_json::from_reader(response.into_reader())?;
            if !report["rules"].is_array() || !report["ok"].is_boolean() { bail!("Unexpected test report") }
            if let Some(path) = junit {
                std::fs::write(&path, crate::ruletests::junit(&app, &report)).with_context(|| format!("Writing {}", path.display()))?;
            }
            println!("{report}");
            if report["total"] == 0 { bail!("No test cases to run") }
            if report["ok"] != true { bail!("{} of {} test cases passed", report["passed"], report["total"]) }
            Ok(())
        }
        Cmd::Deploy { cmd } => { crate::tls::load_config()?; deploy_cmd(cmd) }
    }
}
fn local(c: &Config) -> String { let h = c.get("server.host"); format!("http://{}:{}", if h == "0.0.0.0" { "127.0.0.1" } else { h }, c.get("server.port")) }
fn get(url: &str, key: Option<&str>) -> Result<(u16, String)> {
    let mut r = crate::tls::http().redirects(0).build().get(url).timeout(std::time::Duration::from_secs(10));
    if let Some(k) = key { r = r.set("appian-api-key", k) }
    match r.call() { Ok(r) | Err(ureq::Error::Status(_, r)) => Ok((r.status(), r.into_string()?)), Err(e) => bail!("Can't reach {url}: {e}") }
}
fn write_private(p: &Path, t: &str) -> Result<()> {
    // Written beside the old file, then swapped, so a crash can't leave half a file
    let tmp = p.with_extension("new");
    let _ = std::fs::remove_file(&tmp);
    std::fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(&tmp)?.write_all(t.as_bytes())?;
    std::fs::rename(&tmp, p)?;
    Ok(())
}
fn props(p: &Path) -> Result<std::collections::BTreeMap<String, String>> { if p.exists() { crate::config::parse_props(&std::fs::read_to_string(p)?).with_context(|| format!("{} has a mistake", p.display())) } else { Ok(Default::default()) } }

fn configure(unattended: bool, set: Vec<String>) -> Result<()> {
    let home = Config::home();
    let conf = home.join("conf");
    std::fs::create_dir_all(&conf)?;
    let (cp, pp) = (conf.join("custom.properties"), conf.join("passwords.properties"));
    let (mut c, mut p) = (props(&cp)?, props(&pp)?);
    for s in &set {
        let (k, v) = s.split_once('=').with_context(|| format!("--set {s}: expected name=value"))?;
        if SECRETS.iter().any(|x| x.0 == k) { p.insert(k.into(), v.into()); } else if SETTINGS.iter().any(|x| x.0 == k) { c.insert(k.into(), v.into()); } else { bail!("Unknown setting “{k}”. Run `papillon settings` to list them all") }
    }
    if !unattended {
        if !std::io::stdin().is_terminal() { bail!("There is no terminal to ask questions in. Use --unattended with --set name=value") }
        println!("Configuring Papillon in {}\nPress Enter to keep the value in brackets.\n", home.display());
        for (k, q) in [("server.host", "Listen on address"), ("server.port", "HTTP port"), ("server.url", "Public address (https://..., empty if there isn't one yet)"), ("db.host", "PostgreSQL host"), ("db.port", "PostgreSQL port"), ("db.name", "Database name"), ("db.user", "Database user"), ("node.name", "Name of this node (empty for the host name)"), ("node.roles", "Roles of this node")] {
            let cur = c.get(k).cloned().unwrap_or_else(|| SETTINGS.iter().find(|s| s.0 == k).unwrap().1.into());
            let a = ask(&format!("{q} [{cur}]: "))?;
            if !a.is_empty() { c.insert(k.into(), a); }
        }
        let a = secret(&format!("Database password{}: ", if p.contains_key("db.password") { " [unchanged]" } else { "" }))?;
        if !a.is_empty() { p.insert("db.password".into(), a); }
    }
    if let Some(url) = c.get("tracing.endpoint") { crate::config::validate_tracing_endpoint(url)?; }
    let new_key = !p.contains_key("secret.key");
    if new_key { p.insert("secret.key".into(), crate::auth::token()); }
    let mut t = String::from("# Papillon settings for this node. Run `papillon settings` to see them in use.\n# Passwords belong in passwords.properties.\n");
    for (k, d, h) in SETTINGS { t += &format!("\n# {h}\n{}\n", match c.get(*k) { Some(v) => format!("{k}={v}"), None => format!("#{k}={d}") }); }
    write_private(&cp, &t)?;
    write_private(&pp, &SECRETS.iter().map(|(k, h)| format!("# {h}\n{}\n", p.get(*k).map_or(format!("#{k}="), |v| format!("{k}={v}")))).collect::<String>())?;
    let tp = conf.join("topology.xml");
    if !tp.exists() { std::fs::write(&tp, "<!-- Nodes in this cluster. Every node gets the same copy of this file.\n     A node can run the web role, the engine role (timers and background jobs), or both.\n     With two or more of each, the cluster survives losing a node.\n<topology>\n  <node name=\"papillon-1\" host=\"10.0.0.11\" port=\"8080\" roles=\"web,engine\"/>\n  <node name=\"papillon-2\" host=\"10.0.0.12\" port=\"8080\" roles=\"web,engine\"/>\n</topology>\n-->\n<topology/>\n")?; }
    let cfg = Config::load()?;
    println!("Wrote {}", conf.display());
    if new_key { println!("Made a new secret.key. Copy passwords.properties to every node, and keep a backup: stored credentials can't be read without it.") }
    match cfg.pg().connect(crate::tls::postgres(&cfg)?) { Ok(_) => println!("The database connection works."), Err(e) => println!("Couldn't connect to the database yet: {e}") }
    println!("Next: papillon migrate, papillon user add admin --role admin, papillon start");
    Ok(())
}
fn ask(q: &str) -> Result<String> { print!("{q}"); std::io::stdout().flush()?; let mut s = String::new(); std::io::stdin().lock().read_line(&mut s)?; Ok(s.trim().into()) }
fn secret(q: &str) -> Result<String> { let off = Command::new("stty").arg("-echo").stdin(Stdio::inherit()).status().is_ok_and(|s| s.success()); let r = ask(q); if off { let _ = Command::new("stty").arg("echo").stdin(Stdio::inherit()).status(); println!() } r }
fn settings() -> Result<()> {
    let c = Config::load()?;
    let mut db = db::pool(&c).and_then(|p| Ok(p.get()?)).ok();
    if db.is_none() { eprintln!("Database unavailable. Showing file, environment and built-in settings only.") }
    for (k, d, h) in SETTINGS {
        let v = match &mut db {
            Some(conn) => c.effective(conn, k).unwrap_or_else(|_| c.get(k).into()),
            None => c.get(k).into(),
        };
        println!("{k} = {}{}\n    {h}", if v.is_empty() { "(empty)" } else { &v }, if v == *d { "" } else { "   (changed)" })
    }
    for (k, h) in SECRETS { println!("{k} = {}\n    {h}", if c.get(k).is_empty() { "(not set)" } else { "(set)" }) }
    println!("\nAs environment variables: PAPILLON_DB_HOST=..., or PAPILLON_DB_PASSWORD_FILE=/run/secrets/... to read a file");
    Ok(())
}
fn doctor() -> Result<()> {
    let mut bad = 0;
    let mut say = |ok: bool, m: String| { println!("{} {m}", if ok { "ok   " } else { "PROBLEM" }); if !ok { bad += 1 } };
    let c = match Config::load() { Ok(c) => { say(true, format!("configuration in {}", c.home.display())); c } Err(e) => { say(false, format!("{e:#}")); bail!("Fix the configuration first") } };
    say(c.get("secret.key").len() >= 16, "secret.key is set".into());
    let p = c.home.join("conf/passwords.properties");
    if let Ok(m) = std::fs::metadata(&p) { say(m.permissions().mode() & 0o077 == 0, "only you can read passwords.properties".into()) }
    say(std::fs::create_dir_all(c.log_dir()).is_ok() && std::fs::write(c.log_dir().join(".probe"), "").is_ok(), format!("can write logs to {}", c.log_dir().display()));
    let _ = std::fs::remove_file(c.log_dir().join(".probe"));
    if !c.topology.nodes.is_empty() { say(c.topology.nodes.iter().any(|n| n.name == c.node()), format!("this node ({}) is listed in topology.xml", c.node())) }
    if !c.get("server.url").starts_with("https") { println!("note  server.url isn't https, so sign-in cookies work over plain HTTP") }
    if c.on("records.allow-unenforced-row-security") { println!("note  unreadable imported row rules return no rows for non-administrators") }
    match c.pg().connect(crate::tls::postgres(&c)?) {
        Err(e) => say(false, format!("PostgreSQL at {}:{}: {e}", c.get("db.host"), c.get("db.port"))),
        Ok(mut d) => {
            let v: i32 = d.query_one("select current_setting('server_version_num')::int", &[])?.get(0);
            say(v >= 130000, format!("PostgreSQL {}", v / 10000));
            let max: i32 = d.query_one("select current_setting('max_connections')::int", &[])?.get(0);
            let want = c.int("db.pool") as i32 * c.topology.nodes.len().max(1) as i32;
            say(want < max, format!("{want} regular connections for configured nodes, PostgreSQL limit {max}. Budget separately for OAuth, additional replicas and rollouts"));
            match d.query_opt("select value from pp_setting where key='schema'", &[]) { Ok(Some(_)) => { say(true, "database tables exist".into()); let j: i64 = d.query_one("select count(*) from pp_job where run_at='infinity'", &[])?.get(0); say(j == 0, format!("{j} background jobs have given up")); } _ => say(false, "database tables are missing. Run `papillon migrate`".into()) }
        }
    }
    match get(&format!("{}/health/ready", local(&c)), None) { Ok((200, _)) => say(true, format!("this node answers at {}", local(&c))), Ok((s, b)) => say(false, format!("this node answers with {s}: {b}")), Err(_) => println!("note  this node isn't running") }
    if bad > 0 { bail!("{bad} problem{} found", if bad == 1 { "" } else { "s" }) }
    Ok(())
}

fn pidfile(c: &Config) -> PathBuf { c.home.join("papillon.pid") }
/// The recorded process, only if it is still a Papillon server.
fn running(c: &Config) -> Option<i32> {
    let p: i32 = std::fs::read_to_string(pidfile(c)).ok()?.trim().parse().ok()?;
    let cmd = std::fs::read(format!("/proc/{p}/cmdline")).ok()?;
    let a: Vec<&[u8]> = cmd.split(|b| *b == 0).collect();
    if !(a.first()?.ends_with(b"papillon") && a.get(1) == Some(&&b"serve"[..])) { return None }
    // A stale pid file can name a reused pid that now belongs to another node's server.
    // If its environment can't be read (another user), keep the old behaviour and let kill report it.
    let Ok(env) = std::fs::read(format!("/proc/{p}/environ")) else { return Some(p) };
    use std::os::unix::ffi::OsStrExt;
    let theirs = env.split(|b| *b == 0).find_map(|v| v.strip_prefix(b"PAPILLON_HOME="))?;
    let theirs = std::path::Path::new(std::ffi::OsStr::from_bytes(theirs));
    let theirs = if theirs.is_relative() { std::fs::read_link(format!("/proc/{p}/cwd")).ok()?.join(theirs) } else { theirs.to_path_buf() };
    let same = |x: &Path| std::fs::canonicalize(x).ok();
    (same(&theirs)? == same(&c.home)?).then_some(p)
}
fn start() -> Result<()> {
    let c = Config::load()?;
    if let Some(p) = running(&c) { println!("Already running (process {p})"); return Ok(()) }
    std::fs::create_dir_all(c.log_dir())?;
    if pidfile(&c).exists() {
        crate::log::Log::new(&c.log_dir(), false).warn("Previous node left a PID file but is no longer running. Starting again.");
    }
    let out = std::fs::OpenOptions::new().create(true).append(true).open(c.log_dir().join("startup.log"))?;
    use std::os::unix::process::CommandExt;
    let mut ch = Command::new(std::env::current_exe()?).arg0("papillon").arg("serve").env("PAPILLON_HOME", &c.home).env("PAPILLON_LOG_STDOUT", "false").stdin(Stdio::null()).stdout(out.try_clone()?).stderr(out).process_group(0).spawn()?;
    std::fs::write(pidfile(&c), ch.id().to_string())?;
    for _ in 0..140 {
        std::thread::sleep(std::time::Duration::from_millis(500));
        if let Some(s) = ch.try_wait()? { let _ = std::fs::remove_file(pidfile(&c)); let l = std::fs::read_to_string(c.log_dir().join("startup.log")).unwrap_or_default(); bail!("It stopped straight away ({s}): {}", l.lines().last().unwrap_or("see logs/server.log")) }
        if get(&format!("{}/health/ready", local(&c)), None).is_ok_and(|r| r.0 == 200 && r.1.contains(&format!("\"node\":\"{}\"", c.node()))) { println!("Running at {} (process {})", local(&c), ch.id()); return Ok(()) }
    }
    bail!("It started but isn't ready. See `papillon logs`")
}
fn stop() -> Result<()> {
    let c = Config::load()?;
    let Some(p) = running(&c) else { println!("Not running"); let _ = std::fs::remove_file(pidfile(&c)); return Ok(()) };
    Command::new("kill").arg(p.to_string()).status()?;
    for _ in 0..(c.int("server.drain-seconds") + 60) * 2 { std::thread::sleep(std::time::Duration::from_millis(500)); if running(&c).is_none() { let _ = std::fs::remove_file(pidfile(&c)); println!("Stopped"); return Ok(()) } }
    bail!("Process {p} is still finishing its work")
}
fn pool() -> Result<(Config, db::Pool)> { let c = Config::load()?; c.pg().connect(crate::tls::postgres(&c)?).with_context(|| format!("Can't connect to PostgreSQL at {}:{}", c.get("db.host"), c.get("db.port")))?; let p = db::pool(&c)?; Ok((c, p)) }
fn status() -> Result<()> {
    let (c, p) = pool()?;
    println!("This node: {} ({})", c.node(), match get(&format!("{}/health/ready", local(&c)), None) { Ok((200, _)) => "ready".into(), Ok((s, _)) => format!("answers {s}"), Err(_) => "not running".to_string() });
    let mut d = p.get()?;
    println!("\n{:<24}{:<28}{:<12}{:<10}STATE", "NODE", "ADDRESS", "ROLES", "VERSION");
    let mut seen = vec![];
    for r in d.query("select name,address,roles,version,extract(epoch from now()-seen_at)::bigint from pp_node order by name", &[])? { let n: String = r.get(0); let s: i64 = r.get(4); println!("{:<24}{:<28}{:<12}{:<10}{}", n, r.get::<_, String>(1), r.get::<_, String>(2), r.get::<_, String>(3), if s <= 30 { "up".into() } else if s > 1_000_000_000 { "stopped".into() } else { format!("DOWN, last seen {s}s ago") }); seen.push(n) }
    for n in c.topology.nodes.iter().filter(|n| !seen.contains(&n.name)) { println!("{:<24}{:<28}{:<12}{:<10}never started", n.name, format!("{}:{}", n.host, n.port), n.roles, "") }
    let x = d.query_one("select (select count(*) from pp_process where status='active'),(select count(*) from pp_process where status='paused'),(select count(*) from pp_job_queue where not held and run_at<now()-interval '1 minute'),(select count(*) from pp_job where run_at='infinity')", &[])?;
    println!("\nProcesses: {} active, {} paused by errors\nBackground jobs: {} late, {} given up", x.get::<_, i64>(0), x.get::<_, i64>(1), x.get::<_, i64>(2), x.get::<_, i64>(3));
    Ok(())
}
fn logs(name: &str, follow: bool, n: usize) -> Result<()> {
    let f = match name { "server" => "server.log", "audit" => "audit.csv", "deployments" => "deployments.csv", "startup" => "startup.log", _ => bail!("Choose server, audit, deployments or startup") };
    let p = Config::load()?.log_dir().join(f);
    if !p.exists() { bail!("{} doesn't exist yet", p.display()) }
    let mut c = Command::new("tail"); c.arg("-n").arg(n.to_string()); if follow { c.arg("-F"); } c.arg(p).status()?;
    Ok(())
}
fn stdin_pw(on: bool) -> Result<Option<String>> { if !on { return Ok(None) } let mut s = String::new(); std::io::stdin().read_line(&mut s)?; Ok(Some(s.trim_end_matches(['\r', '\n']).into())) }
/// Only the bundled design objects are accepted here. Unlike a general deployment,
/// the objects, seed tables and accounts must all commit together.
fn starter() -> Result<()> {
    let package = papillon_package::read(include_bytes!("../../../examples/kestrel.zip"))?;
    if package.problems.iter().any(|p| p.error) || !package.scripts.is_empty() {
        bail!("Invalid Kestrel starter package")
    }
    let (_, p) = pool()?;
    let mut c = p.get()?;
    let mut t = c.transaction()?;
    // Serialize the collision checks with other object writers (store::save).
    t.execute("select pg_advisory_xact_lock(7271002)", &[])?;
    for o in &package.objects {
        if t.query_opt("select 1 from pp_object where uuid=$1 or (not deleted and
            (lower(name)=lower($2) or (kind='site' and lower(data->>'urlStub')=lower($3)))) limit 1",
            &[&o.uuid, &o.name, &o.data["urlStub"].as_str()])?.is_some() {
            bail!("{} already exists or uses an existing address. Install the starter once in a fresh training database", o.name)
        }
        crate::store::save(&mut t, o, "cli", Some(0))?;
    }
    t.batch_execute(include_str!("../../../examples/kestrel.sql"))
        .context("Could not create the Kestrel tables. Use a fresh training database")?;
    let mut passwords = Vec::new();
    for (name, first, last, group) in [
        ("kc_iona", "Iona", "Finch", "KC Dispatchers"),
        ("kc_teo", "Teo", "Larch", "KC Mechanics"),
        ("kc_val", "Val", "Brook", "KC Supervisors"),
    ] {
        let g = package.objects.iter().find(|o| o.kind == "group" && o.name == group)
            .context("Missing Kestrel group")?;
        let pw = admin::insert_user(&mut t, name, first, last, &format!("{name}@example.invalid"),
            "user", None, "", "", None, std::slice::from_ref(&g.uuid), "cli")?;
        passwords.push((name, group, pw));
    }
    crate::store::audit(&mut t, "cli", "starter-install", "Kestrel Cycleworks", "200 cycles, 400 visits")?;
    t.commit()?;
    println!("Installed Kestrel Cycleworks. Open Kestrel Workshop on Home.");
    for (name, group, pw) in passwords {
        println!("{name} ({group}) one-time password: {pw}");
    }
    Ok(())
}
fn user(cmd: UserCmd) -> Result<()> {
    let (_, p) = pool()?;
    let mut c = p.get()?;
    match cmd {
        UserCmd::List => for r in c.query("select username,role,active and (expires_on is null or expires_on>(now() at time zone 'UTC')::date),email,expires_on::text from pp_user order by 1", &[])? { println!("{:<28}{:<10}{:<10}{}{}", r.get::<_, String>(0), r.get::<_, String>(1), if r.get(2) { "active" } else { "off" }, r.get::<_, String>(3), r.get::<_,Option<String>>(4).map(|d|format!(" expires {d}")).unwrap_or_default()) },
        UserCmd::Add { name, role, email, first_name, last_name, password_stdin, group, expires } => {
            let mut ids = vec![];
            for g in &group { let r = c.query("select uuid from pp_object where kind='group' and not deleted and lower(name)=lower($1)", &[g])?; match r.as_slice() { [x] => ids.push(x.get::<_, String>(0)), [] => bail!("There is no group named {g}"), _ => bail!("Several groups are named {g}") } }
            let g = stdin_pw(password_stdin)?; let pw = admin::create_user(&mut c, &name, &first_name, &last_name, &email, &role, g.as_deref(), "", "", expires.map(|d| d.to_string()).as_deref(), &ids,"cli")?; println!("Added {name} ({role})"); if g.is_none() { println!("One-time password: {pw}") } }
        UserCmd::Reset { name, password_stdin } => { let g = stdin_pw(password_stdin)?; let pw = admin::reset(&mut c, &name, g.as_deref(),"cli")?; println!("Password changed for {name}"); if g.is_none() { println!("One-time password: {pw}") } }
    }
    Ok(())
}
fn key(cmd: KeyCmd) -> Result<()> {
    let (_, p) = pool()?;
    let mut c = p.get()?;
    match cmd {
        KeyCmd::List => for r in c.query("select id,name,username,coalesce(last_used::text,'never used'),coalesce(expires::text,'never') || case when expires <= now() then ' (expired)' else '' end from pp_api_key order by created_at", &[])? { println!("{}  {:<24}{:<20}{}  expires: {}", r.get::<_, String>(0), r.get::<_, String>(1), r.get::<_, String>(2), r.get::<_, String>(3), r.get::<_, String>(4)) },
        KeyCmd::Add { name, user, days } => println!("{}", admin::add_key(&mut c, &name, &user, days,"cli")?),
        KeyCmd::Revoke { id } => if !admin::revoke_key(&mut c,&id,"cli")? { bail!("There is no key with that id") } else { println!("Revoked") },
    }
    Ok(())
}

fn pg_tool(c: &Config, t: &str) -> Result<Command> {
    if Command::new(t).arg("--version").stdout(Stdio::null()).stderr(Stdio::null()).status().is_err() { bail!("{t} isn't installed. Install PostgreSQL's client tools, or run this inside the Papillon container, which has them") }
    let mut x = Command::new(t);
    x.env("PGSSLMODE", match c.get("db.tls") { "off" => "disable", "require" => "require", _ => "verify-full" });
    if c.get("db.tls") == "verify" { x.env("PGSSLROOTCERT", c.home.join(c.get("db.ca-file"))); }
    // libpq takes the same list of hosts, and with it the primary
    x.env("PGPASSWORD", c.get("db.password")).env("PGTARGETSESSIONATTRS", if c.db_hosts().len() > 1 { "read-write" } else { "any" }).args(["-h", c.db_hosts().join(",").as_str(), "-p", c.get("db.port"), "-U", c.get("db.user")]);
    Ok(x)
}
fn backup(file: Option<PathBuf>) -> Result<()> {
    let c = Config::load()?;
    let out = file.unwrap_or_else(|| PathBuf::from(format!("papillon-{}.tar", chrono::Utc::now().format("%Y%m%d-%H%M%S"))));
    if out.exists() { bail!("{} already exists", out.display()) }
    let d = std::env::temp_dir().join(format!("papillon-backup-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&d)?; std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o700))?;
    let r = (|| -> Result<()> {
        if !pg_tool(&c, "pg_dump")?.args(["-Fc", "--no-owner", "-f"]).arg(d.join("database.dump")).arg(c.get("db.name")).status()?.success() { bail!("pg_dump failed, so there is no backup") }
        std::fs::create_dir(d.join("conf"))?;
        for f in ["custom.properties", "passwords.properties", "topology.xml"] { let p = c.home.join("conf").join(f); if p.exists() { std::fs::copy(&p, d.join("conf").join(f))?; } }
        // Create it private before writing secrets into it
        std::fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(&out)?;
        if !Command::new("tar").arg("-cf").arg(std::path::absolute(&out)?).arg("-C").arg(&d).args(["database.dump", "conf"]).status()?.success() { bail!("tar failed, so the backup is incomplete") }
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(&d);
    if r.is_err() { let _ = std::fs::remove_file(&out); }
    r?;
    println!("Saved {} ({} KB). It holds everything in the database, so store it safely.", out.display(), std::fs::metadata(&out)?.len() / 1024);
    println!("{}", if c.home.join("conf/passwords.properties").exists() { "It also holds this node's passwords and secret.key." } else { "Passwords and secret.key come from the environment here, so they aren't in it. Back them up separately." });
    Ok(())
}
fn restore(file: &Path, yes: bool) -> Result<()> {
    let c = Config::load()?;
    if !file.exists() { bail!("{} doesn't exist", file.display()) }
    if !yes { bail!("This replaces everything in database {} on {}. Stop all nodes, then run it again with --yes", c.get("db.name"), c.get("db.host")) }
    let mut d = c.pg().connect(crate::tls::postgres(&c)?)?;
    if d.query_opt("select name from pp_node where seen_at > now() - interval '30 seconds' limit 1", &[]).ok().flatten().is_some() { bail!("A node is still running. Stop every node first") }
    let t = std::env::temp_dir().join(format!("papillon-restore-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&t)?; std::fs::set_permissions(&t, std::fs::Permissions::from_mode(0o700))?;
    let r = (|| -> Result<()> {
        if !Command::new("tar").arg("-xf").arg(file).arg("-C").arg(&t).arg("database.dump").status()?.success() { bail!("{} isn't a Papillon backup", file.display()) }
        replace_database(&c, &t.join("database.dump"))
    })();
    let _ = std::fs::remove_dir_all(&t);
    r?;
    println!("The database is restored. The configuration files weren't touched: if this is a new machine, copy conf/ out of the backup, because stored credentials need the old secret.key.");
    Ok(())
}

/// Replaces the database's contents in one transaction. pg_restore alone can't: it stops at the first table that a newer
/// version added with a reference to an older one. So its script runs through psql, with what depends on a table going too.
fn replace_database(c: &Config, dump: &Path) -> Result<()> {
    use std::io::{BufRead, Write};
    // The script for large objects has a transaction of its own, which would end ours. pg_restore does those itself. Papillon makes none
    let list = pg_tool(c, "pg_restore")?.arg("-l").arg(dump).output()?;
    if !list.status.success() { bail!("pg_restore couldn't read the backup") }
    if String::from_utf8_lossy(&list.stdout).lines().any(|l| !l.starts_with(';') && l.contains(" BLOB")) {
        if !pg_tool(c, "pg_restore")?.args(["--clean", "--if-exists", "--no-owner", "--single-transaction", "-d", c.get("db.name")]).arg(dump).status()?.success() { bail!("pg_restore failed. It ran in one transaction, so the database is unchanged") }
        return Ok(())
    }
    let mut to = pg_tool(c, "psql")?.args(["-X", "-q", "-v", "ON_ERROR_STOP=1", "-d", c.get("db.name"), "-f", "-"]).stdin(Stdio::piped()).stdout(Stdio::null()).spawn()?;
    let mut from = pg_tool(c, "pg_restore")?.args(["--clean", "--if-exists", "--no-owner", "-f", "-"]).arg(dump).stdout(Stdio::piped()).spawn()?;
    let copied = (|| -> Result<()> {
        let mut out = std::io::BufWriter::new(to.stdin.take().context("psql has no input")?);
        // Papillon's own tables all go, also those the backup doesn't know
        out.write_all(b"begin;\ndo $$ declare t text; begin for t in select format('%I.%I', schemaname, tablename) from pg_tables where schemaname='public' and starts_with(tablename, 'pp_') loop execute 'drop table if exists '||t||' cascade'; end loop; end $$;\n")?;
        let mut script = std::io::BufReader::new(from.stdout.take().context("pg_restore has no output")?);
        // The script starts with everything it drops, before any data
        let (mut line, mut dropping, mut schemas) = (vec![], true, true);
        while { line.clear(); script.read_until(b'\n', &mut line)? > 0 } {
            // A view that others depend on is emptied there, not dropped
            if dropping && line.starts_with(b"CREATE ") && !line.starts_with(b"CREATE OR REPLACE VIEW ") { dropping = false }
            if dropping { line = with_cascade(line) }
            if line.starts_with(b"COPY ") { schemas = false }
            if schemas { line = keep_schema(line) }
            out.write_all(&line)?;
        }
        if !from.wait()?.success() { bail!("pg_restore couldn't read the backup") }
        // Without this last line psql ends without keeping anything
        out.write_all(b"\ncommit;\n")?;
        out.flush()?;
        Ok(())
    })();
    let _ = from.kill(); let _ = from.wait();
    let done = to.wait()?.success();
    if copied.is_err() || !done { bail!("The restore failed. It ran in one transaction, so the database is unchanged{}", copied.err().map(|e| format!(" ({e:#})")).unwrap_or_default()) }
    Ok(())
}
/// Dropping a schema would take tables made since the backup with it, and what people put in them.
fn keep_schema(line: Vec<u8>) -> Vec<u8> {
    if line.starts_with(b"DROP SCHEMA ") { return vec![b'\n'] }
    match line.strip_prefix(b"CREATE SCHEMA ") { Some(name) => [b"CREATE SCHEMA IF NOT EXISTS ", name].concat(), None => line }
}
fn with_cascade(line: Vec<u8>) -> Vec<u8> {
    let table = line.starts_with(b"DROP TABLE IF EXISTS ") || line.starts_with(b"DROP VIEW IF EXISTS ") || line.starts_with(b"DROP MATERIALIZED VIEW IF EXISTS ")
        || line.starts_with(b"DROP FUNCTION IF EXISTS ") || line.starts_with(b"DROP TYPE IF EXISTS ") || line.starts_with(b"DROP SEQUENCE IF EXISTS ")
        || (line.starts_with(b"ALTER TABLE IF EXISTS ") && line.windows(27).any(|w| w == b" DROP CONSTRAINT IF EXISTS "));
    match line.strip_suffix(b";\n") { Some(l) if table => [l, b" CASCADE;\n"].concat(), _ => line }
}
#[test]
fn restores_drop_what_depends_on_a_table() {
    let f = |s: &str| String::from_utf8(with_cascade(s.into())).unwrap();
    assert_eq!(f("DROP TABLE IF EXISTS public.pp_user;\n"), "DROP TABLE IF EXISTS public.pp_user CASCADE;\n");
    assert_eq!(f("ALTER TABLE IF EXISTS ONLY public.a DROP CONSTRAINT IF EXISTS a_pkey;\n"), "ALTER TABLE IF EXISTS ONLY public.a DROP CONSTRAINT IF EXISTS a_pkey CASCADE;\n");
    let k = |s: &str| String::from_utf8(keep_schema(s.into())).unwrap();
    assert_eq!([k("DROP SCHEMA IF EXISTS appdata;\n"), k("CREATE SCHEMA appdata;\n"), k("CREATE TABLE appdata.a (\n")], ["\n", "CREATE SCHEMA IF NOT EXISTS appdata;\n", "CREATE TABLE appdata.a (\n"]);
    assert_eq!(f("DROP INDEX IF EXISTS public.i;\n"), "DROP INDEX IF EXISTS public.i;\n");
    assert_eq!(f("ALTER TABLE IF EXISTS public.a ALTER COLUMN id DROP DEFAULT;\n"), "ALTER TABLE IF EXISTS public.a ALTER COLUMN id DROP DEFAULT;\n");
}

fn check(p: &Path, as_json: bool) -> Result<()> {
    let k = papillon_package::read(&std::fs::read(p).with_context(|| format!("cannot read {}", p.display()))?)?;
    let mut kinds = std::collections::BTreeMap::new();
    for o in &k.objects { *kinds.entry(o.kind.clone()).or_insert(0) += 1 }
    let gaps = deploy::gaps(&k.objects);
    let bad: std::collections::HashSet<&str> = gaps.iter().map(|g| g.0.uuid.as_str()).collect();
    if as_json { println!("{}", serde_json::to_string_pretty(&json!({ "appianVersion": k.source_version, "databaseScripts": k.scripts.keys().collect::<Vec<_>>(), "objects": kinds, "unreadable": k.problems.iter().filter(|x| x.error).map(|x| json!({ "name": x.name, "message": x.message })).collect::<Vec<_>>(), "gaps": gaps.iter().map(|(o, m)| json!({ "kind": o.kind, "name": o.name, "uuid": o.uuid, "message": m, "advice": deploy::advice(m, "papillon") })).collect::<Vec<_>>() }))?); return Ok(()) }
    println!("Package from Appian {}", k.source_version.as_deref().unwrap_or("(unknown version)"));
    for name in k.scripts.keys() { println!("  SQL    {name}") }
    for (a, n) in &kinds { println!("  {n:>5}  {a}") }
    for x in &k.problems { println!("  {}  {}: {}", if x.error { "ERROR" } else { "note " }, x.name, x.message) }
    println!("\n{} of {} objects have no known compatibility warnings.", k.objects.len() - bad.len(), k.objects.len());
    if !gaps.is_empty() { println!("\nCompatibility warnings:"); let mut by: std::collections::BTreeMap<&str, Vec<&str>> = Default::default(); for (o, m) in &gaps { by.entry(m).or_default().push(&o.name) } let mut l: Vec<_> = by.into_iter().collect(); l.sort_by_key(|x| std::cmp::Reverse(x.1.len())); for (m, o) in l { println!("  {m}. {}\n      {}{}", deploy::advice(m, "papillon"), o.iter().take(4).copied().collect::<Vec<_>>().join(", "), if o.len() > 4 { format!(" and {} more", o.len() - 4) } else { String::new() }) } }
    Ok(())
}

fn send(to: &Target, path: &str, action: &str, j: J, files: &[(&str, Vec<u8>)]) -> Result<J> {
    let b = format!("papillon{}", uuid::Uuid::new_v4().simple());
    let mut body = format!("--{b}\r\nContent-Disposition: form-data; name=\"json\"\r\nContent-Type: application/json\r\n\r\n{j}\r\n").into_bytes();
    for (i, (n, d)) in files.iter().enumerate() { body.extend(format!("--{b}\r\nContent-Disposition: form-data; name=\"file{i}\"; filename=\"{n}\"\r\nContent-Type: application/octet-stream\r\n\r\n").as_bytes()); body.extend_from_slice(d); body.extend(b"\r\n") }
    body.extend(format!("--{b}--\r\n").as_bytes());
    let r = crate::tls::http().redirects(0).build().post(&format!("{}/suite/deployment-management/v2/{path}", to.url.trim_end_matches('/'))).set("appian-api-key", &to.key).set("Action-Type", action).set("Content-Type", &format!("multipart/form-data; boundary={b}")).send_bytes(&body);
    match r { Ok(r) => Ok(serde_json::from_str(&r.into_string()?)?), Err(ureq::Error::Status(c, r)) => { let t = r.into_string().unwrap_or_default(); bail!("{} refused ({c}): {}", to.url, serde_json::from_str::<J>(&t).ok().and_then(|j| j["error"].as_str().map(Into::into)).unwrap_or(t)) } Err(e) => bail!("Can't reach {}: {e}", to.url) }
}
fn wait(to: &Target, what: &str, id: &str) -> Result<J> {
    let u = format!("{}/suite/deployment-management/v2/{what}/{id}", to.url.trim_end_matches('/'));
    loop { let (c, t) = get(&u, Some(&to.key))?; if c != 200 { bail!("{t}") } let j: J = serde_json::from_str(&t)?; if j["status"] != "IN_PROGRESS" { return Ok(j) } std::thread::sleep(std::time::Duration::from_secs(1)) }
}
impl Source {
    fn download(self) -> Result<Vec<u8>> {
        download(&Target { url: self.from_url, key: self.from_key }, self.uuids, &[], "Transfer".into())
    }
}
fn download(to: &Target, uuids: Vec<String>, selected: &[String], name: String) -> Result<Vec<u8>> {
    let mut request = json!({ "exportType": "package", "uuids": uuids, "name": name });
    if !selected.is_empty() { request["adminConsoleSettings"] = json!(selected); }
    let r = send(to, "deployments", "export", request, &[])?;
    let id = r["uuid"].as_str().unwrap_or("").to_string();
    let r = wait(to, "deployments", &id)?;
    let u = format!("{}/suite/deployment-management/v2/deployments/{id}", to.url.trim_end_matches('/'));
    if r["status"] != "COMPLETED" { bail!("{}", get(&format!("{u}/log"), Some(&to.key))?.1) }
    let mut b = vec![];
    crate::tls::http().redirects(0).build().get(&format!("{u}/package-zip")).set("appian-api-key", &to.key).call()?.into_reader().read_to_end(&mut b)?;
    if !selected.is_empty() && !papillon_package::read(&b)?.files.contains_key(papillon_package::ADMIN_SETTINGS) {
        bail!("The source server did not include the requested admin console settings")
    }
    Ok(b)
}
fn show_settings(report: &J) {
    for row in report["settingChanges"].as_array().into_iter().flatten() {
        println!("{:<12} {} {} -> {}", row["status"].as_str().unwrap_or("?"), row["name"], row["old"], row["new"]);
        if let Some(reason) = row["warning"].as_str().or_else(|| row["error"].as_str()) { println!("  {reason}") }
    }
}
fn inspect(to: &Target, j: J, f: &[(&str, Vec<u8>)]) -> Result<()> {
    let r = send(to, "inspections", "import", j, f)?;
    let r = wait(to, "inspections", r["uuid"].as_str().unwrap_or(""))?;
    let s = &r["summary"];
    println!("{}: {} objects, {} unchanged", r["status"].as_str().unwrap_or(""), s["objectsExpected"]["total"], s["objectsExpected"]["skipped"]);
    show_settings(s);
    for row in s["databaseScripts"].as_array().into_iter().flatten() { println!("  SQL    {} {}", row["status"], row["fileName"]) }
    for (k, m) in [("errors", "errorMessage"), ("warnings", "warningMessage")] { for e in s["problems"][k].as_array().into_iter().flatten() { println!("  {:<8} {}: {}", &k[..k.len() - 1], e["objectName"].as_str().unwrap_or(""), e[m].as_str().unwrap_or("")) } }
    if r["status"] != "COMPLETED" || s["problems"]["totalErrors"].as_i64().unwrap_or(1) > 0 { bail!("The package has errors") }
    Ok(())
}
fn import(to: &Target, j: J, f: Vec<(&str, Vec<u8>)>) -> Result<()> {
    let r = send(to, "deployments", "import", j, &f)?;
    let id = r["uuid"].as_str().unwrap_or("").to_string();
    let r = wait(to, "deployments", &id)?;
    println!("{}", get(&format!("{}/suite/deployment-management/v2/deployments/{id}/log", to.url.trim_end_matches('/')), Some(&to.key))?.1);
    println!("{}", r["status"].as_str().unwrap_or(""));
    if r["status"] != "COMPLETED" { bail!("The deployment didn't fully succeed") }
    Ok(())
}
fn deploy_cmd(cmd: DeployCmd) -> Result<()> {
    let base = |p: &Path| p.file_name().and_then(|n| n.to_str()).unwrap_or("package.zip").replace('"', "");
    let body = |zip: Vec<u8>, c: &Option<PathBuf>, name: Option<String>| -> Result<(J, Vec<(&'static str, Vec<u8>)>)> {
        let mut j = json!({ "packageFileName": "package.zip" });
        let mut f = vec![("package.zip", zip)];
        if let Some(c) = c { j["customizationFileName"] = json!("customization.properties"); f.push(("customization.properties", std::fs::read(c).with_context(|| format!("can't read {}", c.display()))?)) }
        if let Some(n) = name { j["name"] = json!(n) }
        Ok((j, f))
    };
    match cmd {
        DeployCmd::Inspect { package, customization, to } => {
            let (j, f) = body(std::fs::read(&package)?, &customization, None)?;
            inspect(&to, j, &f)?;
        }
        DeployCmd::Import { package, customization, name, to } => {
            let (j, f) = body(std::fs::read(&package)?, &customization, Some(name.unwrap_or_else(|| base(&package))))?;
            import(&to, j, f)?;
        }
        DeployCmd::Compare { package, from_url, from_key, uuids, to } => {
            let zip = match package {
                Some(path) => std::fs::read(path)?,
                None => Source { from_url: from_url.context("Set --from-url")?, from_key: from_key.context("Set --from-key")?, uuids }.download()?,
            };
            let report = send(&to, "comparisons", "import", json!({"packageFileName":"package.zip"}), &[("package.zip", zip)])?;
            for row in report["objects"].as_array().context("Missing comparison results")? {
                println!("{:<12} {} {} {}", row["status"].as_str().unwrap_or("?"), row["uuid"], row["kind"], row["name"]);
            }
            show_settings(&report);
            for problem in report["problems"].as_array().into_iter().flatten() { eprintln!("{}", problem["message"]) }
        }
        DeployCmd::Promote { from, customization, name, to } => {
            let zip = from.download()?;
            let (j, f) = body(zip, &customization, name.or_else(|| Some("Promotion".into())))?;
            inspect(&to, j.clone(), &f)?;
            import(&to, j, f)?;
        }
        DeployCmd::Export { uuids, admin_console_setting, out, to } => {
            let b = download(&to, uuids, &admin_console_setting, base(&out))?;
            std::fs::write(&out, b)?;
            println!("Saved {}. It follows the package format but hasn't been tried against a live Appian environment, so inspect it there first.", out.display());
        }
    }
    Ok(())
}

fn broken_link(c: &mut db::Conn) -> Result<Option<i64>> {
    Ok(c.query_one("select pp_broken_link()", &[])?.get(0))
}

// These thresholds are Papillon review presets. An assessor chooses the actual
// organization-defined parameters and verifies controls outside this node.
fn security_check(profile: &str, as_json: bool) -> Result<()> {
    let (cfg,p) = pool()?;
    let mut c = p.get()?;
    let n = |key| cfg.int(key);
    let mut checks = vec![];
    let mut add = |name: &str, control: &str, status: &str, detail: String| {
        checks.push(json!({"name":name,"control":control,"status":status,"detail":detail}));
    };
    let result = |ok| if ok { "pass" } else { "fail" };
    let https = url::Url::parse(cfg.get("server.url")).is_ok_and(|u| u.scheme()=="https" && u.has_host());
    let (state,detail) = if !https { ("fail","Set an https:// server.url".to_string()) } else {
        // Ask the address people use, with the certificate checked, rather than trusting the setting
        let live = format!("{}/health/live",cfg.get("server.url").trim_end_matches('/'));
        match crate::tls::http().redirects(0).timeout(std::time::Duration::from_secs(5)).build().get(&live).call() {
            Ok(_) => ("pass",format!("{live} answers over TLS with a trusted certificate")),
            Err(e) => ("warn",format!("server.url is HTTPS, but {live} didn't answer from here: {}",match e { ureq::Error::Status(code,_) => format!("status {code}"), ureq::Error::Transport(t) => t.kind().to_string() })),
        }
    };
    add("https","SC-8(1)",state,detail);
    add("notice","AC-8",result(!cfg.effective(&mut c,"login.notice")?.trim().is_empty()),"Sign-in notice configured".into());
    let dod = profile=="dod";
    let (length,classes,history) = if dod { (15,4,5) } else { (12,3,5) };
    // login.passwords=false hides a form but leaves native login available.
    let off = !c.query_one("select exists(select from pp_user where active and password is not null and pp_local_password(username,idp) and (expires_on is null or expires_on>(now() at time zone 'UTC')::date))",&[])?.get::<_,bool>(0);
    let strong = n("password.min-length")>=length && n("password.require-classes")>=classes && n("password.history")>=history
        && (!dod || (1..=60).contains(&n("password.max-age-days")) && n("password.min-age-days")>=1);
    add("passwords","IA-5(1)",result(off || strong),if off { "No active local passwords".into() } else {
        format!("Require length >= {length}, classes >= {classes}, history >= {history}{}",if dod { ", age 1–60 days" } else { "" })
    });
    add("idle","AC-11",result(n("session.idle-minutes")<=15 && n("session.admin-idle-minutes")<=15),"Both idle limits <= 15 minutes".into());
    add("lockout","AC-7",result(n("login.max-failures")<=if dod {3} else {5} && n("login.lockout-minutes")>=15),
        format!("At most {} failures, lock for at least 15 minutes",if dod {3} else {5}));
    // Administrators and the exempt list stay active however long they're unused, so someone has to look at them
    let exempt = cfg.get("account.inactive-exempt").split(',').map(|s| s.trim().to_lowercase()).collect::<Vec<_>>();
    let idle: Vec<String> = c.query("select username from pp_user where active and (role='admin' or lower(username)=any($1))
        and coalesce(last_sign_in,created_at)<=now()-interval '35 days' order by lower(username)", &[&exempt])?.iter().map(|r| r.get(0)).collect();
    if !(1..=35).contains(&n("account.inactive-days")) { add("inactive","AC-2(3)","fail","Disable after 1–35 days".into()) }
    else if idle.is_empty() { add("inactive","AC-2(3)","pass","Disable after 1–35 days. No exempt account or administrator is past that now".into()) }
    else { add("inactive","AC-2(3)","warn",format!("Accounts exempt from inactivity and unused for 35 days: {}",idle.join(", "))) }
    add("sessions","AC-10",result(n("session.max-concurrent")>0),"Finite browser session limit".into());
    let ai = !crate::ai::enabled(&cfg) || n("ai.calls-per-user-hour")>0 && n("ai.max-concurrent")>0 && n("ai.max-tokens")>0;
    add("ai","SC-5",result(ai),"AI disabled or calls, concurrency and tokens limited".into());
    let siem = Command::new("/usr/bin/systemctl").args(["is-active","papillon-siem.service"]).output();
    let state = match siem { Ok(o) if o.status.success() => "pass", Ok(o) if o.status.code()==Some(3) => "fail", _ => "warn" };
    add("siem","AU-6",state,"papillon-siem.service active. Verify delivery or external forwarding separately".into());
    let (state,detail) = match broken_link(&mut c) {
        Ok(None) => ("pass","Audit chain intact. Detects changes made outside Papillon, not a database owner rebuilding the chain: keep the SIEM copy".into()),
        Ok(Some(id)) => ("fail",format!("Broken link at row {id}")),
        Err(_) => ("fail","Could not verify audit chain".into()),
    };
    add("audit","AU-9",state,detail);
    let keep = n("audit.retention-days");
    add("retention","AU-11",result(keep==0 || keep>=if dod {365} else {90}),format!("Keep database audit records {} (0 keeps everything)",if dod {"at least 365 days"} else {"at least 90 days"}));
    add("fips","SC-13",result(cfg!(feature="fips")),"Built with the FIPS TLS provider".into());
    if as_json { println!("{}",json!({"profile":profile,"checks":checks})) }
    else {
        println!("Papillon {profile} review");
        for row in &checks { println!("{:<5} {:<10} {:<12} {}",row["status"].as_str().unwrap(),row["control"].as_str().unwrap(),row["name"].as_str().unwrap(),row["detail"].as_str().unwrap()); }
    }
    // A failed check fails the command, so scripts and the evidence bundle notice
    let failed = checks.iter().filter(|r| r["status"]=="fail").count();
    if failed > 0 { bail!("{failed} of {} checks failed", checks.len()) }
    Ok(())
}
