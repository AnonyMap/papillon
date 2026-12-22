//! OAuth for outbound integrations. Environment credentials never enter object XML.
use crate::{
    auth,
    host::PHost,
    http::{deny, Req, Resp},
    net,
    store::Obj,
    App,
};
use anyhow::{bail, ensure, Context, Result};
use base64::{
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
    Engine,
};
use serde_json::{json, Value as J};
use sha2::{Digest, Sha256};
use std::{io::Read, sync::{Condvar, Mutex}, time::Duration};
use url::Url;

struct Client {
    system: String,
    user: String,
    fingerprint: String,
    id: String,
    secret: String,
    token: Url,
    authorize: Option<Url>,
    scope: String,
    basic: bool,
}

fn endpoint(raw: &str, local: bool) -> Result<Url> {
    let url = Url::parse(raw).context("Enter a complete OAuth URL")?;
    ensure!(
        url.scheme() == "https"
            || (local
                && url.scheme() == "http"
                && matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))),
        "OAuth needs HTTPS"
    );
    ensure!(
        url.username().is_empty() && url.password().is_none() && url.fragment().is_none(),
        "Unexpected credentials or fragment in OAuth URL"
    );
    Ok(url)
}

impl Client {
    fn load(h: &PHost, system: &Obj, base: &str) -> Result<Self> {
        h.may_use(system)?;
        ensure!(
            system.kind == "connectedSystem",
            "Choose a connected system"
        );
        // Read the credentials and their destination in the same database snapshot.
        let mut settings = std::collections::HashMap::new();
        for row in h.c.borrow_mut().query(
            "select key,value,secret from pp_override where uuid=$1",
            &[&system.uuid],
        )? {
            let key: String = row.get(0);
            let value: String = match row.get::<_, Option<Vec<u8>>>(2) {
                Some(data) => auth::decrypt(h.app.cfg.get("secret.key"), &data)?,
                None => row.get(1),
            };
            settings.insert(key, value);
        }
        let get = |k: &str| settings.get(k).cloned().unwrap_or_default();
        ensure!(
            settings.get("baseUrl").is_none_or(|s| s == base),
            "Connected system changed. Try again"
        );
        let id = get("clientId");
        let secret = get("clientSecret");
        let scope = get("scope");
        let basic = get("clientAuth") != "post";
        let local = h.app.cfg.on("integrations.allow-local");
        endpoint(base, local)?;
        let token = endpoint(&get("tokenUrl"), local)?;
        let code = system.data["shared"]["authType"] == "OAuthAuthorizationCode";
        let authorize = if code {
            Some(endpoint(&get("authorizationUrl"), local)?)
        } else {
            None
        };
        ensure!(
            !id.is_empty() && (code || !secret.is_empty()),
            "Configure the OAuth client on this connected system"
        );
        let fingerprint = auth::sha(
            &json!([
                base,
                id,
                secret,
                token.as_str(),
                authorize.as_ref().map(Url::as_str),
                scope,
                basic
            ])
            .to_string(),
        );
        Ok(Self {
            system: system.uuid.clone(),
            user: if code {
                h.user.username.clone()
            } else {
                String::new()
            },
            fingerprint,
            id,
            secret,
            token,
            authorize,
            scope,
            basic,
        })
    }

    fn exchange<'a>(
        &'a self,
        app: &App,
        mut fields: Vec<(&str, &'a str)>,
        previous: Option<&str>,
    ) -> Result<(String, Vec<u8>, i32)> {
        let mut req = net::agent_no_redirects(app.cfg.on("integrations.allow-local"))
            .post(self.token.as_str())
            .timeout(Duration::from_secs(20));
        if self.basic && !self.secret.is_empty() {
            let encode =
                |x: &str| url::form_urlencoded::byte_serialize(x.as_bytes()).collect::<String>();
            let credentials =
                STANDARD.encode(format!("{}:{}", encode(&self.id), encode(&self.secret)));
            req = req.set("Authorization", &format!("Basic {credentials}"));
        } else {
            fields.push(("client_id", &self.id));
            if !self.secret.is_empty() {
                fields.push(("client_secret", &self.secret));
            }
        }
        let response = req.send_form(&fields).map_err(|_| {
            anyhow::anyhow!(
                "OAuth token request failed. Check credentials or reconnect your account"
            )
        })?;
        ensure!(
            response.status() == 200,
            "OAuth token endpoint did not return success"
        );
        let value: J = serde_json::from_reader(response.into_reader().take(1024 * 1024))
            .context("Invalid OAuth token response")?;
        ensure!(
            value["token_type"]
                .as_str()
                .is_none_or(|s| s.eq_ignore_ascii_case("bearer")),
            "Only bearer tokens are supported"
        );
        let token = value["access_token"]
            .as_str()
            .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_graphic()))
            .context("No usable OAuth access token")?;
        let refresh = value["refresh_token"].as_str().or(previous);
        let seconds = value["expires_in"]
            .as_i64()
            .or_else(|| value["expires_in"].as_str()?.parse().ok())
            .unwrap_or(3600)
            .clamp(1, 31536000);
        let data = auth::encrypt(
            app.cfg.get("secret.key"),
            &json!([token, refresh]).to_string(),
        )?;
        Ok((token.into(), data, seconds as i32))
    }

    fn save(&self, c: &mut impl postgres::GenericClient, data: &[u8], seconds: i32) -> Result<()> {
        c.execute("insert into pp_oauth(system_id,username,fingerprint,tokens,expires) values($1,$2,$3,$4,clock_timestamp()+make_interval(secs=>$5::int))
            on conflict(system_id,username) do update set fingerprint=$3,tokens=$4,expires=excluded.expires",
            &[&self.system,&self.user,&self.fingerprint,&data,&seconds])?;
        Ok(())
    }
}

/// One request per account fetches a token, and at most four per system at once. The rest wait their turn.
struct Turn(String, String);
static TURNS: Mutex<Vec<(String, String)>> = Mutex::new(vec![]);
static DONE: Condvar = Condvar::new();
impl Turn {
    fn take(system: &str, user: &str, longest: Duration) -> Result<Self> {
        let busy = |l: &mut Vec<(String, String)>| {
            l.iter().any(|(s, u)| s == system && u == user) || l.iter().filter(|(s, _)| s == system).count() >= 4
        };
        let (mut turns, late) = DONE.wait_timeout_while(TURNS.lock().unwrap(), longest, busy).unwrap();
        ensure!(!late.timed_out(), "The OAuth server is slow to answer. Retry shortly");
        turns.push((system.into(), user.into()));
        Ok(Self(system.into(), user.into()))
    }
}
impl Drop for Turn {
    fn drop(&mut self) {
        TURNS.lock().unwrap().retain(|(s, u)| *s != self.0 || *u != self.1);
        DONE.notify_all();
    }
}
#[test]
fn a_slow_system_only_holds_up_itself() {
    let brief = Duration::from_millis(20);
    let mut held: Vec<_> = ["ana", "ben", "cy", "dee"].iter().map(|u| Turn::take("slow", u, brief).unwrap()).collect();
    assert!(Turn::take("slow", "eve", brief).is_err());
    let _other = Turn::take("other", "ana", brief).unwrap();
    assert!(Turn::take("other", "ana", brief).is_err());
    let first = held.remove(0);
    let waiting = std::thread::spawn(|| Turn::take("slow", "eve", Duration::from_secs(5)).is_ok());
    std::thread::sleep(brief);
    drop(first);
    assert!(waiting.join().unwrap());
}

pub fn bearer(h: &PHost, system: &Obj, base: &str, url: &str) -> Result<String> {
    let client = Client::load(h, system, base)?;
    ensure!(
        Url::parse(base)?.origin() == Url::parse(url)?.origin(),
        "OAuth request left the connected system"
    );
    // Even a cache hit must see disconnects committed after a request's
    // REPEATABLE READ snapshot. Rotation must also survive preview rollback.
    let keys: &[&(dyn postgres::types::ToSql + Sync)] = &[&system.uuid, &client.user, &client.fingerprint];
    let lookup = "select tokens,expires>clock_timestamp()+interval '5 seconds' from pp_oauth
                  where system_id=$1 and username=$2 and fingerprint=$3";
    let decode = |row: &postgres::Row| -> Result<J> {
        Ok(serde_json::from_str(&auth::decrypt(h.app.cfg.get("secret.key"), row.get(0))?)?)
    };
    let access = |saved: &J| -> Result<String> {
        Ok(saved[0].as_str().context("Invalid saved token")?.into())
    };
    let connection = || {
        h.app
            .oauth_pool
            .get_timeout(Duration::from_secs(2))
            .context("No free connection for OAuth. Retry shortly")
    };
    if let Some(row) = connection()?.query_opt(lookup, keys)? {
        if row.get::<_, bool>(1) { return access(&decode(&row)?) }
    }
    // Wait for a slow token endpoint here, without a connection, so it can't use up those other systems need
    let _turn = Turn::take(&system.uuid, &client.user, Duration::from_secs(25))?;
    let mut c = connection()?;
    let mut tx = c.transaction()?;
    // Serialize rotations across nodes, without locking the grant row.
    // Disconnect and replacement grants must remain possible during exchange.
    tx.execute(
        "select pg_advisory_xact_lock(hashtext($1),hashtext($2))",
        &[&system.uuid, &client.user],
    )?;
    let row = tx.query_opt(lookup, keys)?;
    let saved = row.as_ref().map(decode).transpose()?.unwrap_or(J::Null);
    if row.as_ref().is_some_and(|r| r.get::<_, bool>(1)) { return access(&saved) }
    let refresh = saved[1].as_str();
    let mut fields = if client.authorize.is_none() {
        vec![("grant_type", "client_credentials")]
    } else if let Some(r) = refresh {
        vec![("grant_type", "refresh_token"), ("refresh_token", r)]
    } else {
        bail!("Connect this system under Your account → Connected systems")
    };
    if client.authorize.is_none() && !client.scope.is_empty() {
        fields.push(("scope", &client.scope));
    }
    let (token, data, seconds) = client.exchange(h.app, fields, refresh)?;
    if let Some(old) = row {
        let previous: &[u8] = old.get(0);
        let updated = tx.execute(
            "update pp_oauth set tokens=$4,expires=clock_timestamp()+make_interval(secs=>$5::int)
             where system_id=$1 and username=$2 and fingerprint=$3 and tokens=$6",
            &[&system.uuid, &client.user, &client.fingerprint, &data, &seconds, &previous],
        )?;
        ensure!(updated == 1, "OAuth grant changed during refresh. Retry or reconnect");
    } else {
        // Only client credentials can start without an existing grant.
        client.save(&mut tx, &data, seconds)?;
    }
    tx.commit()?;
    Ok(token)
}

pub fn route(h: &PHost, r: &Req, path: &[&str], csrf: Option<&str>) -> Result<Resp> {
    let Some(csrf) = csrf else {
        return deny(403, "Use your browser session to connect");
    };
    let session = auth::sha(csrf);
    let user = &h.user.username;
    let load = |id: &str| -> Result<Client> {
        let o = h.reg.get(id).context("Unknown connected system")?;
        let base = h
            .secret(id, "baseUrl")
            .unwrap_or_else(|| o.data["shared"]["baseUrl"].as_str().unwrap_or("").into());
        let client = Client::load(h, &o, &base)?;
        ensure!(
            client.authorize.is_some(),
            "Choose an authorization code system"
        );
        Ok(client)
    };
    match (r.method.as_str(), path) {
        ("GET", []) => {
            let mut list = vec![];
            for o in h.reg.of("connectedSystem") {
                if o.data["shared"]["authType"] != "OAuthAuthorizationCode"
                    || h.can(&o) < auth::Level::Viewer
                {
                    continue;
                }
                if let Ok(client) = load(&o.uuid) {
                    let connected=h.c.borrow_mut().query_opt("select 1 from pp_oauth where system_id=$1 and username=$2 and fingerprint=$3",&[&o.uuid,user,&client.fingerprint])?.is_some();
                    list.push(json!({"id":o.uuid,"name":o.name,"connected":connected,"provider":client.authorize.unwrap().origin().ascii_serialization()}));
                }
            }
            Ok(Resp::json(json!(list)))
        }
        ("POST", [id]) => {
            let client = load(id)?;
            let mut auth_url = client.authorize.unwrap();
            // The address the provider sends people back to mustn't come from a request header
            if h.app.cfg.get("server.url").is_empty() && !h.app.cfg.on("integrations.allow-local") {
                return Err(anyhow::anyhow!(crate::http::Http(400, "Set server.url to this server's public HTTPS address before connecting with OAuth".into())));
            }
            let redirect = format!(
                "{}/suite/api/oauth/callback",
                r.base(h.app).trim_end_matches('/')
            );
            endpoint(&redirect, h.app.cfg.on("integrations.allow-local"))?;
            let state = auth::token();
            let verifier = auth::token();
            let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
            auth_url.query_pairs_mut().extend_pairs([
                ("response_type", "code"),
                ("client_id", &client.id),
                ("redirect_uri", &redirect),
                ("state", &state),
                ("scope", &client.scope),
                ("code_challenge", &challenge),
                ("code_challenge_method", "S256"),
            ]);
            let mut c = h.c.borrow_mut();
            c.execute("delete from pp_oauth_state where expires<now() or (session_id=$1 and system_id=$2)",&[&session,id])?;
            c.execute("insert into pp_oauth_state(state,session_id,system_id,verifier,redirect,fingerprint) values ($1,$2,$3,$4,$5,$6)",&[&auth::sha(&state),&session,id,&verifier,&redirect,&client.fingerprint])?;
            Ok(Resp::json(json!({"url":auth_url.as_str()})))
        }
        ("GET", ["callback"]) => {
            let state = r.q("state").context("Missing OAuth state")?;
            let row=h.c.borrow_mut().query_opt("delete from pp_oauth_state where state=$1 and session_id=$2 and expires>now() returning system_id,verifier,redirect,fingerprint",&[&auth::sha(&state),&session])?.context("Invalid or expired OAuth request")?;
            let client = load(row.get(0))?;
            ensure!(
                client.fingerprint == row.get::<_, String>(3),
                "Settings changed. Reconnect your account"
            );
            let code = r.q("code").context("Authorization was cancelled")?;
            let (_, data, seconds) = client.exchange(
                h.app,
                vec![
                    ("grant_type", "authorization_code"),
                    ("code", &code),
                    ("code_verifier", row.get(1)),
                    ("redirect_uri", row.get(2)),
                ],
                None,
            )?;
            client.save(&mut **h.c.borrow_mut(), &data, seconds)?;
            Ok(Resp::text("")
                .code(303)
                .with("location", "/suite/")
                .with("referrer-policy", "no-referrer"))
        }
        ("DELETE", [id]) => {
            h.c.borrow_mut().execute(
                "delete from pp_oauth where system_id=$1 and username=$2",
                &[id, user],
            )?;
            h.c.borrow_mut().execute(
                "delete from pp_oauth_state where system_id=$1 and session_id=$2",
                &[id, &session],
            )?;
            Ok(Resp::json(json!({"ok":true})))
        }
        _ => deny(404, "Unknown OAuth request"),
    }
}
