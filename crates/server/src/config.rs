//! Configuration: `custom.properties`, `passwords.properties`, `topology.xml`,
//! then environment variables, which win.
use anyhow::{bail, ensure, Context, Result};
use papillon_package::xml::{doc, NodeX};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Every setting, its default and what it does. `papillon configure` writes this out.
pub const SETTINGS: &[(&str, &str, &str)] = &[
    ("server.host", "127.0.0.1", "Address to listen on. Use 0.0.0.0 in a container or behind a load balancer"),
    ("server.port", "8080", "HTTP port. Put a TLS proxy in front of it for real use"),
    ("server.url", "", "Public address, e.g. https://apps.example.com. Turns on secure cookies when it starts with https"),
    ("server.trusted-proxy", "false", "Trust X-Forwarded-For for audit logs and login limits. Only turn on behind your own proxy"),
    ("server.trusted-proxy-hops", "1", "How many of your own proxies add to X-Forwarded-For. The client is that many entries from the right"),
    ("server.drain-seconds", "3", "How long to keep serving after a stop request, so a load balancer can move traffic away"),
    ("db.host", "localhost", "PostgreSQL host. Several, separated by commas, for a primary and its standbys: Papillon uses whichever accepts writes"),
    ("db.port", "5432", "PostgreSQL port"),
    ("db.tls", "off", "PostgreSQL TLS: off, require (encryption only), verify (check CA and host)"),
    ("https.ca-file", "", "Additional PEM certificate authorities for outbound HTTPS"),
    ("db.ca-file", "", "PEM certificate authorities for db.tls=verify"),
    ("sso.ldap.ca-file", "", "Additional PEM certificate authorities for LDAP"),
    ("sso.oidc.ca-file", "", "Additional PEM certificate authorities for OpenID Connect"),
    ("db.name", "papillon", "Database name"),
    ("db.user", "papillon", "Database user"),
    ("db.pool", "16", "Maximum regular database connections per node, plus up to eight for OAuth"),
    ("node.name", "", "Name of this node. Defaults to the host name"),
    ("node.roles", "web,engine", "What this node does: web, engine, or both"),
    ("node.forget-hours", "24", "Hours before a node that stopped answering leaves the node list, unless topology.xml names it"),
    ("cleanup.process-days", "0", "Days to keep completed and cancelled processes and their tasks. Zero keeps them indefinitely"),
    ("cleanup.archive-days", "365", "Days to keep process summaries after archival. Zero keeps them indefinitely"),
    ("cleanup.version-days", "0", "Days to keep archived object versions. Zero keeps them indefinitely"),
    ("cleanup.screen-hours", "12", "Hours before a newly opened screen expires"),
    ("account.inactive-days", "0", "Disable non-administrators after this many days without signing in. 0 disables inactivity checks"),
    ("account.inactive-exempt", "", "Comma-separated additional usernames exempt from inactivity, including emergency accounts"),
    ("session.max-concurrent", "0", "Maximum browser sessions per person. 0 for unlimited"),
    ("audit.retention-days", "0", "Remove verified audit prefixes older than this many days. 0 keeps everything"),
    ("password.require-classes", "0", "How many of upper, lower, decimal digit and special character are required"),
    ("password.history", "0", "Number of recent passwords that cannot be reused, including the current password"),
    ("password.min-age-days", "0", "Minimum days between voluntary password changes"),
    ("password.max-age-days", "0", "Days before a local password must be changed. 0 disables expiry"),
    ("session.hours", "8", "Hours before people must sign in again, however active they are"),
    ("session.idle-minutes", "65", "Minutes without activity before people must sign in again"),
    ("session.admin-idle-minutes", "65", "The same, for administrators"),
    ("login.passwords", "true", "Show the username and password form. false shows only the single sign-on buttons, and /suite/?signin=native still has the form"),
    ("branding.logo-requests-per-minute", "120", "Logo requests one address may make each minute, on each node"),
    ("portal.requests-per-minute", "120", "Requests one address may make to public portals each minute, on each node"),
    ("login.notice", "", "Text everyone must accept on the sign-in page before signing in, such as a system use notice. A blank line starts a new paragraph. Empty shows none"),
    ("login.notice-title", "Notice", "Heading above the sign-in notice"),
    ("login.notice-button", "I agree", "The button that accepts the sign-in notice"),
    ("ui.terminology", "papillon", "Product names in the interface. Choose papillon or industry. Reload open pages to see the change"),
    ("deploy.review", "false", "Packages sent through the deployment API wait until an administrator other than the sender approves them in Admin console → Deployments"),
    ("marking.text", "", "A marking shown in a bar at the top and bottom of every page, such as CUI or UNCLASSIFIED. Empty shows none"),
    ("marking.background", "#502b85", "Background colour of the marking bars, as #rrggbb"),
    ("marking.color", "#ffffff", "Text colour of the marking bars, as #rrggbb"),
    ("login.max-failures", "5", "Failed sign-ins before an account is locked for a while"),
    ("login.lockout-minutes", "15", "How long a locked account stays locked"),
    ("password.min-length", "10", "Shortest password that Papillon accepts. At least 8"),
    ("log.dir", "logs", "Log folder, relative to PAPILLON_HOME"),
    ("tracing.endpoint", "", "OTLP/HTTP traces URL without credentials, query or fragment, e.g. http://localhost:4318/v1/traces. Empty turns tracing off"),
    ("log.stdout", "true", "Also write the server log to standard output"),
    ("metrics.allow", "", "Addresses and networks that may read /metrics, such as 10.0.0.0/8, separated by commas. Empty lets anyone who can reach the node read it"),
    ("documents.storage", "database", "Where new document bytes go: database or s3"),
    ("s3.endpoint", "", "S3 endpoint, e.g. https://s3.us-east-1.amazonaws.com"),
    ("s3.bucket", "", "Private document bucket"),
    ("s3.environment-id", "", "Unique UUID shared by this environment’s nodes for S3 marker creation, migration and sweep"),
    ("s3.region", "us-east-1", "S3 signing region"),
    ("upload.max-mb", "75", "Largest upload"),
    ("query.max-kb", "1024", "Most data one entity query may return, in KiB"),
    ("export.max-rows", "100000", "Most rows a record list exports to a spreadsheet"),
    ("procedures.query", "", "Comma-separated stable or immutable appdata functions available to query expressions"),
    ("procedures.save", "", "Comma-separated appdata routines available to save actions"),
    ("records.designers-use-existing-tables", "false", "Allow all designers to map existing appdata tables and views to new record types, including access to their rows"),
    ("records.allow-unenforced-row-security", "false", "Suppress the error for unreadable imported row rules. The row guard still hides those records"),
    ("integrations.allow-local", "false", "Let integrations call this machine, private networks and cloud metadata addresses"),
    ("ai.provider", "", "AI service for prompts and drafting: anthropic, bedrock, vertex (Google Vertex AI), azure (Azure OpenAI) or openai (any OpenAI-compatible server, such as vLLM or Ollama). Empty turns AI off"),
    ("ai.model", "", "Model to ask. Defaults to claude-opus-5-5 for anthropic; required for bedrock, vertex, azure (the deployment name) and openai"),
    ("ai.url", "", "Address of the AI service. Defaults to Anthropic's API or the regional Bedrock or Vertex endpoint; required for openai and azure, e.g. http://vllm.internal:8000/v1 or https://contoso.openai.azure.com/openai/v1"),
    ("ai.region", "", "AWS region for Bedrock or Google Cloud location for Vertex"),
    ("ai.project", "", "Google Cloud project ID or number for Vertex"),
    ("ai.vertex-stream", "false", "Use streamRawPredict on Vertex and assemble the answer before returning it"),
    ("ai.max-tokens", "4096", "Most tokens one answer may use. A request can ask for fewer"),
    ("ai.max-prompt-chars", "200000", "Longest prompt, in characters, that a request may send"),
    ("ai.timeout-seconds", "120", "How long to wait for an answer"),
    ("ai.calls-per-user-hour", "200", "Most AI calls one person, or one process's starter, may make in an hour. 0 for no limit"),
    ("ai.plan-images", "true", "Allow pictures in all AI requests, including application plans, editor drafts and AI integrations. Turn off for a text-only model"),
    ("ai.max-document-mb", "20", "Most documents, in MiB, one AI request may send"),
    ("ai.max-concurrent", "4", "Most AI requests one node sends at once. More wait for a free place, up to 10 seconds"),
    ("ai.fallbacks", "true", "With anthropic, let a model that declines a prompt hand it to another Claude model in the same request"),
    ("webapi.requests-per-minute", "600", "Requests per minute per Web API across all nodes, unless the object sets its own limit"),
    ("process.alerts", "", "Process errors when no recipients are set on the model. Comma-separated usernames or group:UUID, or one =expression. Blank disables the default."),
    ("tasks.email", "true", "Email active assignees when they receive a task"),
    ("smtp.host", "", "Mail server. Empty keeps emails in the outbox without sending them"),
    ("smtp.port", "587", "Mail server port"),
    ("smtp.user", "", "Mail server user"),
    ("smtp.from", "papillon@localhost", "Sender address"),
    ("sso.oidc.issuer", "", "Single sign-on with OpenID Connect, set here rather than in the admin console: the provider's issuer address. Needs sso.oidc.client-id"),
    ("sso.oidc.client-id", "", "The client ID Papillon is registered under. The client secret goes in sso.oidc.client-secret"),
    ("sso.oidc.client-auth", "client_secret", "How Papillon proves who it is to the provider: client_secret, or private_key_jwt with a private key (PEM) in sso.oidc.client-secret. Its public key is at /suite/auth/oidc/configured-oidc/jwks"),
    ("sso.oidc.acr-values", "", "Authentication context to ask the provider for, as acr_values, such as a smart card policy. Space-separated"),
    ("sso.oidc.required-auth", "", "Sign-in methods the provider must confirm, separated by commas: the ID token's acr must be one, or its amr must list one, such as hwk or sc. Empty checks nothing"),
    ("sso.oidc.api-audience", "", "Accept the provider's access tokens for this audience on Papillon's APIs, for services (non-person entities). Must differ from the client ID. Needs sso.oidc.api-group"),
    ("sso.oidc.api-user-claim", "sub", "Claim in those access tokens that names the Papillon account, such as sub or client_id"),
    ("sso.oidc.api-group", "", "A Papillon group, by name, of the accounts that may use access tokens"),
    ("sso.oidc.name", "Single sign-on", "What the sign-in button says"),
    ("sso.oidc.scopes", "openid profile email", "Scopes to ask for. Must start with openid"),
    ("sso.oidc.username-claim", "preferred_username", "Claim matched to Papillon usernames: preferred_username, email or upn are common"),
    ("sso.oidc.groups-claim", "", "Claim with the person's groups, for the settings below"),
    ("sso.oidc.create-users", "true", "Create an account the first time someone signs in"),
    ("sso.oidc.admin-groups", "", "Provider groups, separated by commas, whose members are Papillon administrators"),
    ("sso.oidc.designer-groups", "", "Provider groups, separated by commas, whose members are designers. Everyone else is a user"),
    ("sso.oidc.managed-groups", "", "Papillon groups, by name and separated by commas, kept in step with the groups claim"),
    ("sso.oidc.auth-group", "", "A Papillon group, by name, whose members can only sign in this way"),
];
pub const SECRETS: &[(&str, &str)] = &[("s3.access-key", "S3 access key"), ("s3.secret-key", "S3 secret key"), ("db.password", "Database password"), ("sso.oidc.client-secret", "OpenID Connect client secret. Empty for a public client"), ("smtp.password", "Mail server password"), ("secret.key", "Encrypts stored credentials and Encrypted Text. Must be the same on every node. Back it up"), ("ai.api-key", "Key for the AI service: an Anthropic API key, a Bedrock API key or the bearer token of an OpenAI-compatible server"), ("ai.aws-access-key", "AWS access key for Bedrock, when there is no ai.api-key"), ("ai.aws-secret-key", "AWS secret key for Bedrock"), ("ai.aws-session-token", "AWS session token for temporary Bedrock credentials")];

#[derive(Clone, Debug)]
pub struct Config { pub home: PathBuf, map: BTreeMap<String, String>, sources: BTreeMap<String, &'static str>, pub topology: Topology }
#[derive(Clone, Debug, Default)]
pub struct Topology { pub nodes: Vec<TopoNode> }
#[derive(Clone, Debug)]
pub struct TopoNode { pub name: String, pub host: String, pub port: u16, pub roles: String }

pub fn parse_props(text: &str) -> Result<BTreeMap<String, String>> {
    let mut m = BTreeMap::new();
    for (i, l) in text.lines().enumerate() {
        let l = l.trim();
        if l.is_empty() || l.starts_with('#') { continue }
        let Some((k, v)) = l.split_once('=') else { bail!("line {}: expected name=value", i + 1) };
        m.insert(k.trim().trim_start_matches("papillon.").to_string(), v.trim().to_string());
    }
    Ok(m)
}
impl Topology {
    pub fn parse(text: &str) -> Result<Self> {
        let d = doc(text)?;
        let r = d.root_element();
        if r.tag_name().name() != "topology" { bail!("the top element must be <topology>") }
        let mut t = Topology::default();
        for n in r.kids("node") {
            let host = n.attr("host").context("a <node> has no host")?;
            let t2 = TopoNode { name: n.attr("name").unwrap_or_else(|| host.clone()), port: n.attr("port").map_or(Ok(8080), |p| p.parse()).context("a node's port isn't a number")?, roles: n.attr("roles").unwrap_or_else(|| "web,engine".into()), host };
            if let Some(b) = t2.roles.split(',').find(|r| !matches!(r.trim(), "web" | "engine")) { bail!("node {}: unknown role “{b}”. Use web, engine or both", t2.name) }
            if t.nodes.iter().any(|x| x.name == t2.name) { bail!("two nodes are named {}", t2.name) }
            t.nodes.push(t2);
        }
        if !t.nodes.is_empty() {
            for role in ["web", "engine"] { if !t.nodes.iter().any(|n| n.roles.contains(role)) { bail!("no node has the {role} role") } }
        }
        Ok(t)
    }
}
fn hex_colour(v: &str) -> bool { v.len() == 7 && v.starts_with('#') && v[1..].chars().all(|c| c.is_ascii_hexdigit()) }
/// Only these non-secret defaults can be changed from the console. Read them at
/// the point of use so a second node sees a committed change on its next request.
pub fn editable(k: &str) -> bool {
    matches!(k, "webapi.requests-per-minute" | "process.alerts" | "ui.terminology" | "tasks.email" | "query.max-kb" | "export.max-rows" | "cleanup.screen-hours" | "node.forget-hours" | "login.notice" | "login.notice-title" | "login.notice-button" | "marking.text" | "marking.background" | "marking.color" | "deploy.review" | "records.designers-use-existing-tables")
}
pub fn validate_default(k: &str, value: &str) -> Result<()> {
    let max = match k {
        "ui.terminology" => return if matches!(value, "papillon" | "industry") { Ok(()) } else { bail!("Choose papillon or industry") },
        "process.alerts" => {
            if value.len() > 4096 { bail!("Keep the recipients under 4096 bytes") }
            if let Some(expr) = value.trim().strip_prefix('=') { papillon_expr::parser::parse(expr)?; }
            return Ok(())
        }
        "tasks.email" | "deploy.review" | "records.designers-use-existing-tables" => return if matches!(value, "true" | "false") { Ok(()) } else { bail!("Choose true or false") },
        "login.notice" => return if value.chars().count() <= 20_000 { Ok(()) } else { bail!("Keep the notice under 20,000 characters") },
        "login.notice-title" | "login.notice-button" => return if (1..=100).contains(&value.trim().chars().count()) { Ok(()) } else { bail!("Enter 1 to 100 characters") },
        "marking.text" => return if value.chars().count() <= 200 && !value.chars().any(char::is_control) { Ok(()) } else { bail!("Keep the marking to one line under 200 characters") },
        "marking.background" | "marking.color" => return if hex_colour(value) { Ok(()) } else { bail!("Enter a colour like #502b85") },
        "query.max-kb" => return if value.parse::<u32>().is_ok_and(|n| n > 0) { Ok(()) } else { bail!("Enter a whole number above 0") },
        "webapi.requests-per-minute" | "export.max-rows" => 1_000_000,
        "cleanup.screen-hours" => 365_000,
        "node.forget-hours" => 100_000,
        _ => bail!("This setting cannot be changed in the console"),
    };
    if !value.parse::<u32>().is_ok_and(|n| (1..=max).contains(&n)) { bail!("Enter a whole number between 1 and {max}") }
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
pub fn validate_tracing_endpoint(endpoint: &str) -> Result<()> {
    if !endpoint.is_empty() && !url::Url::parse(endpoint).is_ok_and(|u|
        matches!(u.scheme(), "http" | "https") && u.has_host() && u.username().is_empty()
        && u.password().is_none() && u.query().is_none() && u.fragment().is_none()) {
        bail!("tracing.endpoint must be an HTTP or HTTPS URL without credentials, a query string or a fragment")
    }
    Ok(())
}

impl Config {
    pub fn source(&self, k: &str) -> &'static str { self.sources.get(k).copied().unwrap_or("Default") }
    /// Heartbeats report only the origin of explicit overrides, never their values.
    pub fn overrides(&self) -> serde_json::Value {
        let mut fixed = serde_json::json!({});
        for (k, source) in &self.sources {
            if editable(k) {
                fixed[k] = if *source == "Environment" { "env" } else { "file" }.into();
            }
        }
        fixed
    }
    pub fn saved(&self, c: &mut postgres::Client, k: &str) -> Result<Option<String>> {
        if !editable(k) { return Ok(None) }
        Ok(c.query_opt("select value from pp_setting where key=$1", &[&format!("config.{k}")])?
            .and_then(|r| r.get::<_, serde_json::Value>(0).as_str().map(str::to_owned))
            .filter(|s| validate_default(k, s).is_ok()))
    }
    pub fn effective(&self, c: &mut crate::db::Conn, k: &str) -> Result<String> {
        self.effective_on(c, k)
    }
    pub fn effective_on(&self, c: &mut postgres::Client, k: &str) -> Result<String> {
        if !self.sources.contains_key(k) {
            if let Some(v) = self.saved(c, k)? { return Ok(v) }
        }
        Ok(self.get(k).to_owned())
    }
    pub fn home() -> PathBuf { std::env::var_os("PAPILLON_HOME").map(PathBuf::from).unwrap_or_else(|| std::env::current_dir().unwrap_or_default().join("run")) }
    pub fn load() -> Result<Self> { let c = Self::from_dir(&Self::home())?; crate::auth::configure(&c); Ok(c) }
    pub fn from_dir(home: &Path) -> Result<Self> {
        let mut map: BTreeMap<String, String> = SETTINGS.iter().map(|(k, d, _)| (k.to_string(), d.to_string())).collect();
        let mut sources = BTreeMap::new();
        for f in ["custom.properties", "passwords.properties"] {
            let p = home.join("conf").join(f);
            if p.exists() {
                let props = parse_props(&std::fs::read_to_string(&p)?).with_context(|| format!("{} has a mistake", p.display()))?;
                sources.extend(props.keys().map(|k| (k.clone(), f)));
                map.extend(props);
            }
        }
        let known = |k: &str| SETTINGS.iter().any(|s| s.0 == k) || SECRETS.iter().any(|s| s.0 == k);
        if let Some(k) = map.keys().find(|k| !known(k)) { bail!("Unknown setting “{k}”. Run `papillon settings` to list them all") }
        for k in SETTINGS.iter().map(|s| s.0).chain(SECRETS.iter().map(|s| s.0)) {
            // db.pool becomes PAPILLON_DB_POOL; PAPILLON_DB_PASSWORD_FILE reads a mounted secret
            let e = format!("PAPILLON_{}", k.to_uppercase().replace(['.', '-'], "_"));
            if let Ok(f) = std::env::var(format!("{e}_FILE")) { sources.insert(k.to_string(), "Environment"); map.insert(k.into(), std::fs::read_to_string(&f).with_context(|| format!("can't read {f}, named by {e}_FILE"))?.trim().into()); }
            if let Ok(v) = std::env::var(&e) { sources.insert(k.to_string(), "Environment"); map.insert(k.into(), v); }
        }
        let tp = home.join("conf/topology.xml");
        let topology = if tp.exists() { Topology::parse(&std::fs::read_to_string(&tp)?).with_context(|| format!("{} has a mistake", tp.display()))? } else { Topology::default() };
        // Older versions accepted any endpoint. One that's no longer allowed turns tracing off rather than
        // stopping the node from starting after an upgrade
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(e) = map.get("tracing.endpoint").filter(|e| validate_tracing_endpoint(e).is_err()) {
            eprintln!("WARN tracing is off: {}", validate_tracing_endpoint(e).unwrap_err());
            map.insert("tracing.endpoint".into(), String::new());
        }
        let c = Config { home: home.into(), map, sources, topology };
        for e in c.get("metrics.allow").split(',').map(str::trim).filter(|e| !e.is_empty()) { crate::cidr::network(e).context("metrics.allow")?; }
        ensure!(matches!(c.int("audit.retention-days"), 0 | 90..), "audit.retention-days must be 0 (keep everything) or at least 90");
        for k in ["query.max-kb", "webapi.requests-per-minute", "process.alerts", "ui.terminology", "marking.text", "marking.background", "marking.color"] { validate_default(k, c.get(k)).with_context(|| format!("{k} is not valid"))?; }
        for k in ["server.port", "db.port", "smtp.port"] { c.get(k).parse::<u16>().with_context(|| format!("{k} must be a port number"))?; }
        ensure!(matches!(c.get("server.trusted-proxy-hops").parse::<u8>(), Ok(1..=10)), "server.trusted-proxy-hops must be 1 to 10");
        if !matches!(c.get("documents.storage"), "database" | "s3") { bail!("documents.storage must be database or s3") }
        #[cfg(not(target_arch = "wasm32"))]
        if c.get("documents.storage") == "s3" { crate::s3::Store::new(&c)?; }
        if !matches!(c.get("db.tls"), "off" | "require" | "verify") { bail!("db.tls must be off, require or verify") }
        if c.get("db.tls") == "verify" && c.get("db.ca-file").is_empty() { bail!("db.tls=verify needs db.ca-file") }
        if c.int("db.pool") < 4 { bail!("db.pool must be at least 4") }
        for k in ["db.pool", "session.hours", "upload.max-mb", "session.idle-minutes", "session.admin-idle-minutes", "login.max-failures", "login.lockout-minutes", "portal.requests-per-minute", "branding.logo-requests-per-minute", "export.max-rows"] { if c.int(k) < 1 { bail!("{k} must be a whole number above 0") } }
        for k in ["cleanup.process-days", "cleanup.archive-days", "cleanup.version-days", "cleanup.screen-hours"] {
            let min = if k == "cleanup.screen-hours" { 1 } else { 0 };
            if !c.get(k).parse::<u32>().is_ok_and(|n| (min..=365000).contains(&n)) { bail!("{k} must be a whole number between {min} and 365000") }
        }
        if c.int("upload.max-mb") > 1023 { bail!("upload.max-mb must be at most 1023 MiB") }
        for k in ["account.inactive-days", "session.max-concurrent", "audit.retention-days", "password.require-classes", "password.history", "password.min-age-days", "password.max-age-days"] {
            let max = match k { "password.require-classes" => 4, "password.history" => 100, _ => 365000 };
            if !c.get(k).parse::<u32>().is_ok_and(|x| x <= max) { bail!("{k} must be a whole number between 0 and {max}") }
        }
        if c.int("password.max-age-days") != 0 && c.int("password.min-age-days") >= c.int("password.max-age-days") { bail!("password.min-age-days must be below password.max-age-days") }
        if c.int("password.min-length") < 8 { bail!("password.min-length must be at least 8") }
        #[cfg(not(target_arch = "wasm32"))]
        crate::ai::validate(&c)?;
        if c.get("ai.calls-per-user-hour").parse::<u32>().is_err() { bail!("ai.calls-per-user-hour must be a whole number") }
        if let Some(b) = c.get("node.roles").split(',').find(|r| !matches!(r.trim(), "web" | "engine")) { bail!("node.roles: unknown role “{b}”. Use web, engine or both") }
        Ok(c)
    }
    pub fn get(&self, k: &str) -> &str { self.map.get(k).map_or("", |s| s.as_str()) }
    pub fn int(&self, k: &str) -> u64 { self.get(k).parse().unwrap_or(0) }
    pub fn on(&self, k: &str) -> bool { self.get(k) == "true" }
    /// The PostgreSQL hosts in `db.host`, in order.
    pub fn db_hosts(&self) -> Vec<String> { self.get("db.host").split(',').map(|h| h.trim().to_string()).filter(|h| !h.is_empty()).collect() }
    pub fn role(&self, r: &str) -> bool { self.get("node.roles").split(',').any(|x| x.trim() == r) }
    pub fn node(&self) -> String { let n = self.get("node.name"); if n.is_empty() { hostname() } else { n.into() } }
    pub fn log_dir(&self) -> PathBuf { self.home.join(self.get("log.dir")) }
    #[cfg(not(target_arch = "wasm32"))]
    pub fn pg(&self) -> postgres::Config {
        let mut c = postgres::Config::new();
        use postgres::config::SslMode;
        c.ssl_mode(if self.get("db.tls") == "off" { SslMode::Disable } else { SslMode::Require });
        let hosts = self.db_hosts();
        for h in &hosts { c.host(h); }
        // With standbys listed too, only the primary will do: after a failover, new connections find the promoted one
        if hosts.len() > 1 { c.target_session_attrs(postgres::config::TargetSessionAttrs::ReadWrite); }
        c.port(self.int("db.port") as u16).dbname(self.get("db.name")).user(self.get("db.user")).password(self.get("db.password")).application_name(&format!("papillon {}", self.node())).connect_timeout(std::time::Duration::from_secs(5))
            // A server that loses power or its network doesn't say goodbye. Notice within half a minute, not after hours
            .keepalives_idle(std::time::Duration::from_secs(15)).keepalives_interval(std::time::Duration::from_secs(5)).keepalives_retries(3)
            .tcp_user_timeout(std::time::Duration::from_secs(30));
        c
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn hostname() -> String { hostname::get().map(|h| h.to_string_lossy().into()).unwrap_or_else(|_| "node".into()) }
#[cfg(target_arch = "wasm32")]
pub fn hostname() -> String { "browser".into() }

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn entity_query_limit() {
        let k = "query.max-kb";
        assert!(editable(k));
        assert_eq!(SETTINGS.iter().find(|s| s.0 == k).unwrap().1, "1024");
        for value in ["1", "1024", "4096"] { validate_default(k, value).unwrap(); }
        for value in ["", "0", "-1", "1.5", "1 MiB", "4294967296"] { assert!(validate_default(k, value).is_err()); }
    }
    #[test] fn security_policy_ranges() {
        let d = std::env::temp_dir().join(format!("pp-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(d.join("conf")).unwrap();
        for (input, setting) in [("password.require-classes=5","password.require-classes"), ("password.history=101","password.history"),
            ("password.min-age-days=30\npassword.max-age-days=30","password.min-age-days"),
            ("session.max-concurrent=-1","session.max-concurrent"), ("account.inactive-days=invalid","account.inactive-days"),
            ("audit.retention-days=-1","audit.retention-days")] {
            std::fs::write(d.join("conf/custom.properties"), input).unwrap();
            assert!(Config::from_dir(&d).unwrap_err().to_string().contains(setting));
        }
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test] fn topology_rules() {
        assert_eq!(Topology::parse("<topology><node host='a'/><node host='b' port='9' roles='web'/></topology>").unwrap().nodes[1].port, 9);
        for (x, m) in [("<topology><node/></topology>", "no host"), ("<topology><node host='a' roles='db'/></topology>", "unknown role"), ("<topology><node host='a' roles='web'/></topology>", "engine role"), ("<topology><node host='a'/><node host='a'/></topology>", "two nodes"), ("<x/>", "<topology>")] { let e = Topology::parse(x).unwrap_err().to_string(); assert!(e.contains(m), "{e}"); }
    }
    #[test] fn unknown_and_bad_settings_are_refused() {
        let d = std::env::temp_dir().join(format!("pp-{}", uuid::Uuid::new_v4())); std::fs::create_dir_all(d.join("conf")).unwrap();
        for (t, m) in [("query.max-kb=0", "query.max-kb"), ("ui.terminology=other", "ui.terminology"), ("db.tls=prefer", "db.tls"), ("metrics.allow=10.0.0.0/40", "metrics.allow"), ("marking.background=red", "marking.background"), ("db.tls=verify", "db.ca-file"), ("cleanup.archive-days=-1", "cleanup.archive-days"), ("cleanup.process-days=-1", "cleanup.process-days"), ("cleanup.version-days=4294967297", "cleanup.version-days"), ("cleanup.screen-hours=0", "cleanup.screen-hours"), ("upload.max-mb=1024", "upload.max-mb"), ("upload.max-mb=18446744073709551615", "upload.max-mb"), ("db.prot=1", "Unknown setting"), ("db.port=abc", "port number"), ("nonsense", "mistake")] { std::fs::write(d.join("conf/custom.properties"), t).unwrap(); let e = format!("{:#}", Config::from_dir(&d).unwrap_err()); assert!(e.contains(m), "{e}"); }
        std::fs::write(d.join("conf/custom.properties"), "papillon.server.port=9001\n# note\n").unwrap(); assert_eq!(Config::from_dir(&d).unwrap().int("server.port"), 9001);
        std::fs::remove_dir_all(d).unwrap();
    }
}
