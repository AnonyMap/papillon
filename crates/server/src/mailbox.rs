//! Recurring engine jobs for IMAP inboxes. Network waits hold no database connections.
use crate::{auth, db::Conn, host::PHost, http::{Req, Resp}, proc, store::Obj, App};
use anyhow::{bail, ensure, Context, Result};
use mail_parser::{MessageParser, MimeHeaders};
use papillon_expr::{value::Fields, Value};
use serde_json::json;
use std::{io::{Read, Write}, net::{IpAddr, TcpStream, ToSocketAddrs}, sync::atomic::Ordering, time::Duration};

fn target(app: &App, c: &mut Conn, model: &str, name: &str) -> Result<(auth::User, Obj)> {
    let user = auth::load(c, name)?.context("Run as: enter an active username")?;
    // Anyone can send mail, so its processes run as an ordinary account: an administrator's rights would reach user and group steps
    ensure!(!user.designer(), "Run as: choose an account with the User role. Anyone who can email the mailbox starts processes as it");
    let reg = app.store.fresh(c)?;
    let o = reg.get(model).filter(|o| o.kind == "processModel").context("Choose a process model")?;
    ensure!(auth::level(&reg, &user, &o) >= auth::Level::Viewer, "The user needs access to the process model");
    let m = o.model()?;
    for key in ["sender", "subject", "body", "attachments"] {
        ensure!(m.pvs.iter().any(|p| {
            let ty = p.ty.rsplit(['}', '!', ':']).next().unwrap_or("").to_lowercase();
            p.parameter && p.name.eq_ignore_ascii_case(key) && if key == "attachments" {
                matches!(ty.as_str(), "document?list" | "document[]" | "collaborationdocument?list" | "collaborationdocument[]")
            } else { matches!(ty.as_str(), "text" | "string") }
        }), "The model needs sender, subject and body (Text), and attachments (Document list) as parameters. Check {key}.");
    }
    Ok((user, o))
}

pub fn route(app: &App, r: &Req, u: &auth::User, path: &[&str], c: &mut Conn) -> Result<Resp> {
    let note = |action, id| app.log.audit(&u.username, &r.ip, action, id);
    match (r.method.as_str(), path) {
        ("GET", []) => {
            let models: Vec<_> = app.store.fresh(c)?.of("processModel").iter().map(|o| json!({"id":o.uuid,"name":o.name})).collect();
            let boxes: Vec<serde_json::Value> = c.query("select jsonb_build_object('id',id,'host',host,'port',port,'tls',tls,'username',username,
                'model',model,'runAs',run_as,'enabled',enabled,'checked',checked,'error',error,'lastUid',last_uid,'authservId',authserv_id,'senders',senders) from pp_mailbox order by host,username", &[])?
                .iter().map(|r| r.get(0)).collect();
            return Ok(Resp::json(json!({"mailboxes": boxes, "models": models})))
        }
        ("POST", []) | ("PUT", [_]) => {
            let j = r.json()?;
            let get = |k: &str| j[k].as_str().unwrap_or("").trim();
            let (model, name) = (get("model"), get("runAs"));
            let (user, _) = target(app, c, model, name)?;
            let enabled = j["enabled"].as_bool().context("Choose whether to poll")?;
            let verifier = get("authservId");
            ensure!(verifier.bytes().all(|b| b.is_ascii_alphanumeric() || b".-_".contains(&b)), "Use the mail server's Authentication-Results identifier");
            let senders = senders(&j["senders"])?;
            let pw = j["password"].as_str().unwrap_or("");
            ensure!(!pw.contains(['\r','\n','\0']), "Invalid password");
            let secret = (!pw.is_empty()).then(|| auth::encrypt(app.cfg.get("secret.key"), pw)).transpose()?;
            if let [id] = path {
                // A saved password and UID cursor belong to one endpoint only.
                let mut t = c.transaction()?;
                ensure!(t.execute("update pp_mailbox set secret=coalesce($2,secret),model=$3,run_as=$4,enabled=$5,authserv_id=$6,senders=$7,
                    due=now(),revision=revision+1,error=null,checked=null where id=$1", &[id,&secret,&model,&user.username,&enabled,&verifier,&senders])? == 1, "Mailbox no longer exists");
                crate::store::audit(&mut t, &u.username, "mailbox.change", id, &format!("runs as {}{}{}", user.username, if enabled { "" } else { ", off" }, if senders.is_empty() { "" } else { ", listed senders only" }))?;
                t.commit()?;
                note("mailbox.change", id);
            } else {
                let host = get("host").to_ascii_lowercase();
                let port = j["port"].as_i64().filter(|n| (1..=65535).contains(n)).context("Check the port")? as i32;
                let tls = j["tls"].as_bool().context("Choose a connection type")?;
                let login = get("username");
                ensure!(!host.is_empty() && !host.contains(char::is_whitespace) && !login.is_empty() && !login.contains(['\r','\n','\0']), "Enter an IMAP server and username");
                ensure!(tls || host.parse::<IpAddr>().is_ok_and(|a| a.is_loopback()), "Use TLS except on a loopback address");
                let id = uuid::Uuid::new_v4().to_string();
                let secret = secret.context("Enter the mailbox password")?;
                let mut t = c.transaction()?;
                ensure!(t.execute("insert into pp_mailbox(id,host,port,tls,username,secret,model,run_as,enabled,authserv_id,senders)
                    values($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11) on conflict do nothing", &[&id,&host,&port,&tls,&login,&secret,&model,&user.username,&enabled,&verifier,&senders])? == 1, "That mailbox is already configured");
                crate::store::audit(&mut t, &u.username, "mailbox.add", &id, &format!("{host}, runs as {}", user.username))?;
                t.commit()?;
                note("mailbox.add", &id);
                return Ok(Resp::json(json!({"id": id})))
            }
        }
        ("DELETE", [id]) => {
            let mut t = c.transaction()?;
            t.execute("delete from pp_mailbox where id=$1", &[id])?;
            crate::store::audit(&mut t, &u.username, "mailbox.delete", id, "")?;
            t.commit()?;
            note("mailbox.delete", id);
        }
        _ => bail!("Unknown mailbox action"),
    }
    Ok(Resp::json(json!({"ok":true})))
}

pub fn worker(app: &App) {
    while !app.draining.load(Ordering::SeqCst) {
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(app))) {
            Ok(Ok(true)) => continue,
            Ok(Ok(false)) => (),
            Ok(Err(e)) => match crate::db::pressure(&e) {
                Some(p) => app.log.incident(p.cause, &p.detail("mailbox worker", &e), true),
                None => app.log.error("Mailbox worker failed. Retrying."),
            },
            Err(_) => app.log.error("Mailbox worker failed. Retrying."),
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

fn work(app: &App) -> Result<bool> {
    let Some(row) = app.pool.get()?.query_opt("update pp_mailbox set due=now()+interval '1 minute',revision=revision+1
        where id=(select id from pp_mailbox where enabled and due<=now() order by due limit 1 for update skip locked)
        returning id,revision,host,port,tls,username,secret,model,run_as,validity,last_uid,authserv_id,senders", &[])? else { return Ok(false) };
    let (id, rev): (&str, i64) = (row.get(0), row.get(1));
    // Only publish fixed messages. IMAP errors can quote credentials or message contents.
    let error = poll(app, &row).err().map(|e| e.to_string());
    app.pool.get()?.execute("update pp_mailbox set checked=now(),error=$3,due=now()+interval '30 seconds'
        where id=$1 and revision=$2", &[&id,&rev,&error])?;
    Ok(true)
}

fn poll(app: &App, row: &postgres::Row) -> Result<()> {
    let host: &str = row.get(2);
    let port = row.get::<_, i32>(3) as u16;
    let timeout = Duration::from_secs(8);
    let socket = (host, port).to_socket_addrs().context("Check the server name")?
        .take(4).find_map(|a| TcpStream::connect_timeout(&a, timeout).ok()).context("Cannot connect to the IMAP server")?;
    socket.set_read_timeout(Some(timeout))?;
    socket.set_write_timeout(Some(timeout))?;
    if row.get::<_, bool>(4) {
        let roots = rustls::RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        let config = crate::tls::builder()?.with_root_certificates(roots).with_no_client_auth();
        let tls = rustls::ClientConnection::new(config.into(), host.to_owned().try_into().context("Invalid TLS hostname")?)?;
        receive(app, row, rustls::StreamOwned::new(tls, socket))
    } else {
        ensure!(socket.peer_addr()?.ip().is_loopback(), "TLS required");
        receive(app, row, socket)
    }
}

fn receive(app: &App, row: &postgres::Row, stream: impl Read + Write) -> Result<()> {
    let mut client = imap::Client::new(stream);
    client.read_greeting().context("Check IMAP and the TLS certificate")?;
    let pw = auth::decrypt(app.cfg.get("secret.key"), row.get(6)).context("Check secret.key")?;
    let mut session = client.login(row.get::<_, &str>(5), pw).map_err(|_| anyhow::anyhow!("IMAP sign-in failed"))?;
    let inbox = session.examine("INBOX").context("Cannot read INBOX")?;
    let validity = i64::from(inbox.uid_validity.context("Missing UIDVALIDITY")?);
    ensure!(row.get::<_, Option<i64>>(9).is_none_or(|v| v == validity), "INBOX identity changed. Check for old mail before recreating this mailbox.");
    let last: i64 = row.get(10);
    let mut ids: Vec<_> = session.uid_search(format!("UID {}:*", last+1)).context("Cannot search INBOX")?
        .into_iter().filter(|id| i64::from(*id) > last).collect();
    ids.sort_unstable();
    let max = app.cfg.int("upload.max-mb").min(75) * 1024 * 1024;
    // A turned-off account or a changed model isn't any message's fault: mail waits until someone fixes the mailbox
    target(app, &mut app.pool.get()?, row.get(7), row.get(8))?;
    for uid in ids.into_iter().take(10) {
        if app.draining.load(Ordering::SeqCst) { break }
        let sizes = session.uid_fetch(uid.to_string(), "(UID RFC822.SIZE)").context("Cannot check message size")?;
        let size = sizes.iter().find(|m| m.uid == Some(uid)).and_then(|m| m.size).context("Missing message size")?;
        // A message that can never be taken is skipped, so one bad email doesn't stop the mailbox
        if u64::from(size) > max { skip(app, row, validity, uid.into(), "it is over the size limit")?; continue }
        // A big message on a slow line takes longer than the claim. Another node would start on it too, and neither would finish
        let secs = 60.0 + f64::from(size) / 50_000.0;
        ensure!(app.pool.get()?.execute("update pp_mailbox set due=now()+make_interval(secs => $3) where id=$1 and revision=$2", &[&row.get::<_, &str>(0), &row.get::<_, i64>(1), &secs])? == 1, "Mailbox changed");
        let data = session.uid_fetch(uid.to_string(), "(UID BODY.PEEK[])").context("Cannot fetch message")?;
        let raw = data.iter().find(|m| m.uid == Some(uid)).and_then(|m| m.body()).context("Missing message")?;
        if raw.len() as u64 > max { skip(app, row, validity, uid.into(), "it is over the size limit")?; continue }
        if !listed(raw, row.get(11), row.get(12)) { skip(app, row, validity, uid.into(), "its sender isn't on the mailbox's list")?; continue }
        if let Err(e) = deliver(app, row, validity, uid.into(), raw) {
            if passing(&e) {
                return Err(e).with_context(|| format!("Cannot start process for UID {uid}. Check the model parameters, user and message."))
            }
            skip(app, row, validity, uid.into(), "the process couldn't start with it")?;
        }
    }
    let _ = session.logout();
    Ok(())
}

/// The addresses and domains a mailbox takes mail from, one per line or comma. Empty takes everyone.
fn senders(j: &serde_json::Value) -> Result<String> {
    let text = j.as_str().unwrap_or("");
    let list: Vec<String> = text.split([',', '\n', ' ', ';']).map(|s| s.trim().trim_start_matches('@').to_ascii_lowercase()).filter(|s| !s.is_empty()).collect();
    ensure!(list.len() <= 200, "List at most 200 senders");
    for s in &list {
        ensure!(s.len() <= 254 && s.matches('@').count() <= 1 && !s.ends_with('@') && s.contains('.')
            && s.bytes().all(|b| b.is_ascii_alphanumeric() || b".-_+@".contains(&b)), "{s} isn't an email address or domain");
    }
    Ok(list.join(", "))
}
/// Whether a message's sender is on the list. With a trusted mail server, the sender must also be one DMARC vouched for,
/// as anyone can write any From address.
fn listed(raw: &[u8], trusted: &str, senders: &str) -> bool {
    if senders.is_empty() { return true }
    let Some(mail) = MessageParser::default().parse(raw) else { return false };
    let sender = mail.from().and_then(|a| a.first()).and_then(|a| a.address()).unwrap_or_default().to_ascii_lowercase();
    if !trusted.is_empty() && authentication_results(&mail, trusted, &sender)["fromAuthenticated"] != true { return false }
    let Some((_, domain)) = sender.rsplit_once('@') else { return false };
    senders.split(", ").any(|s| if s.contains('@') { s == sender } else { s == domain })
}
#[test]
fn listed_senders() {
    let raw = b"From: Ana <Ana@Example.org>\r\nAuthentication-Results: mx; dmarc=pass header.from=example.org\r\n\r\nbody";
    assert!(listed(raw, "", ""));
    assert!(listed(raw, "", "example.org"));
    assert!(listed(raw, "", "ana@example.org, other.org"));
    assert!(!listed(raw, "", "bo@example.org"));
    assert!(!listed(raw, "", "sub.example.org"));
    assert!(listed(raw, "mx", "example.org"));
    assert!(!listed(raw, "gateway", "example.org"));
    assert!(!listed(b"Subject: none\r\n\r\n", "", "example.org"));
    assert_eq!(senders(&json!("@Example.org\n ana@other.org, ")).unwrap(), "example.org, ana@other.org");
    assert!(senders(&json!("a@b@c.org")).is_err());
    assert!(senders(&json!("localhost")).is_err());
}

const UNREADY: &str = "The mailbox's account or process model isn't ready";
/// Database, storage and mailbox trouble is worth retrying; anything about the message itself isn't.
fn passing(e: &anyhow::Error) -> bool {
    e.chain().any(|x| x.downcast_ref::<postgres::Error>().is_some_and(|e| e.code().is_none_or(|c| !about_the_data(c.code())))
        || x.is::<r2d2::Error>() || x.is::<crate::s3::Unavailable>() || ["Mailbox changed", UNREADY].contains(&x.to_string().as_str()))
}
/// Whether PostgreSQL refused the values themselves: bad data (class 22) or a broken constraint (23). Sending them again can't help.
fn about_the_data(state: &str) -> bool { state.starts_with("22") || state.starts_with("23") }
#[test]
fn only_passing_trouble_holds_a_mailbox() {
    assert!(about_the_data("22P05") && about_the_data("23505"));
    assert!(!about_the_data("40P01") && !about_the_data("57P01") && !about_the_data("53300"));
    assert!(passing(&anyhow::anyhow!("Mailbox changed")));
    assert!(passing(&anyhow::anyhow!("The user is inactive").context(UNREADY).context("again")));
    assert!(!passing(&anyhow::anyhow!("Too many attachments")));
}
fn skip(app: &App, row: &postgres::Row, validity: i64, uid: i64, why: &str) -> Result<()> {
    let id: &str = row.get(0);
    ensure!(app.pool.get()?.execute("update pp_mailbox set validity=$3,last_uid=$4 where id=$1 and revision=$2 and last_uid<$4",
        &[&id, &row.get::<_, i64>(1), &validity, &uid])? == 1, "Mailbox changed");
    app.log.warn(&format!("Mailbox {id} skipped message UID {uid}: {why}. It stays in INBOX."));
    Ok(())
}

fn deliver(app: &App, row: &postgres::Row, validity: i64, uid: i64, raw: &[u8]) -> Result<()> {
    let mail = MessageParser::default().parse(raw).context("Invalid message")?;
    let mut c = app.pool.get()?;
    let (user, o) = target(app, &mut c, row.get(7), row.get(8)).context(UNREADY)?;
    let h = PHost::new(app, c, user)?;
    h.begin()?;
    // Fence out expired workers and edits, even when two nodes fetched the same message.
    ensure!(h.c.borrow_mut().execute("update pp_mailbox set validity=$3,last_uid=$4 where id=$1 and revision=$2 and last_uid<$4",
        &[&row.get::<_, &str>(0), &row.get::<_, i64>(1), &validity, &uid])? == 1, "Mailbox changed");
    let mut docs = vec![];
    ensure!(mail.attachment_count() <= 256, "Too many attachments");
    for part in mail.attachments() {
        let id = uuid::Uuid::new_v4().to_string();
        let file = part.attachment_name().unwrap_or("attachment").rsplit(['/', '\\']).next().unwrap_or_default();
        let file: String = file.chars().filter(|c| !c.is_control()).take(255).collect();
        let file = if file.trim().is_empty() { "attachment".to_string() } else { file };
        let (name, ext) = file.rsplit_once('.').unwrap_or((&file, ""));
        let bytes = part.contents();
        crate::documents::insert(&h.app.cfg, &mut h.c.borrow_mut(), &id, name, ext, None, bytes, &h.user.username)?;
        docs.push(Value::obj("document", id));
    }
    let sender = mail.from().and_then(|a| a.first()).and_then(|a| a.address()).unwrap_or_default();
    let text = |v: &str| Value::text(v.replace('\0', ""));
    let mut inputs = Fields::from([
        ("sender".into(), text(sender)),
        ("subject".into(), text(mail.subject().unwrap_or_default())),
        ("body".into(), text(&mail.body_text(0).unwrap_or_default())),
        ("attachments".into(), Value::list(docs)),
    ]);
    if o.model()?.pvs.iter().any(|p| p.parameter && p.name.eq_ignore_ascii_case("authenticationResults")) {
        let results = authentication_results(&mail, row.get(11), sender);
        inputs.insert("authenticationResults".into(), Value::from_json(&results));
    }
    proc::start(&h, &o, &inputs, None)?;
    h.commit()
}

// Read only the topmost result. The configured gateway must remove inbound
// claims bearing its own ID. Never search lower headers for a better result.
fn authentication_results(mail: &mail_parser::Message, trusted: &str, sender: &str) -> serde_json::Value {
    let empty = json!({"spf":false,"dkim":false,"dmarc":false,"fromAuthenticated":false});
    if trusted.is_empty() { return empty }
    // header_raw searches in reverse order. Select the first field before
    // decoding so a malformed first value cannot expose a lower one.
    let Some(h) = mail.headers().iter().find(|h| h.name.as_str().eq_ignore_ascii_case("Authentication-Results")) else { return empty };
    let Ok(raw) = std::str::from_utf8(&mail.raw_message[h.offset_start as usize..h.offset_end as usize]) else { return empty };
    // Semicolons inside comments or quoted properties do not start checks.
    let mut clean = String::new();
    let (mut depth, mut quoted, mut escaped) = (0, false, false);
    for ch in raw.chars() {
        if escaped { escaped = false; continue }
        match ch {
            '\\' if quoted || depth > 0 => escaped = true,
            '"' if depth == 0 => { quoted = !quoted; clean.push('"'); }
            '(' if !quoted => { depth += 1; clean.push(' '); }
            ')' if !quoted && depth > 0 => depth -= 1,
            ')' if !quoted => return empty,
            _ if depth == 0 && !quoted => clean.push(ch.to_ascii_lowercase()),
            _ => (),
        }
    }
    if depth != 0 || quoted { return empty }
    let mut parts = clean.split(';');
    if !parts.next().unwrap_or("").trim().eq_ignore_ascii_case(trusted) { return empty }
    let (mut spf, mut dkim, mut dmarc, mut aligned) = (false, false, None, false);
    for part in parts {
        let Some((method, value)) = part.split_once('=') else { continue };
        let mut tokens = value.split_ascii_whitespace();
        let pass = tokens.next() == Some("pass");
        match method.trim() {
            "spf" => spf |= pass,
            "dkim" => dkim |= pass,
            "dmarc" => {
                if dmarc.replace(pass).is_some() { return empty }
                let mut domains = tokens.filter_map(|v| v.strip_prefix("header.from="));
                if let (Some(domain), Some((_, from))) = (domains.next(), sender.rsplit_once('@')) {
                    aligned = !domain.is_empty() && domain.eq_ignore_ascii_case(from) && domains.next().is_none();
                }
            }
            _ => (),
        }
    }
    let single = mail.headers().iter().filter(|h| h.name.as_str().eq_ignore_ascii_case("From")).count() == 1
        && mail.from().is_some_and(|from| from.iter().count() == 1);
    let dmarc = dmarc.unwrap_or(false);
    json!({"spf":spf,"dkim":dkim,"dmarc":dmarc,"fromAuthenticated":dmarc && aligned && single})
}

#[test]
fn trusted_from_domain() {
    let conflict = b"From: a@example.org\r\nAuthentication-Results: mx; dmarc=fail\r\nAuthentication-Results: mx; dmarc=pass header.from=example.org\r\n\r\n";
    let message = MessageParser::default().parse(conflict).unwrap();
    assert_eq!(authentication_results(&message, "mx", "a@example.org")["dmarc"], false);
    let raw = b"From: a@example.org\r\nAuthentication-Results: mx; SPF = pass;\r\n DKIM=pass; dmarc=pass (policy) header.from=example.org\r\n\r\nbody";
    let mail = MessageParser::default().parse(raw).unwrap();
    assert_eq!(authentication_results(&mail, "MX", "a@example.org")["fromAuthenticated"], true);
    for (id, sender) in [("", "a@example.org"), ("other", "a@example.org"), ("mx", "a@other.org")] {
        assert_eq!(authentication_results(&mail, id, sender)["fromAuthenticated"], false);
    }
    let mail = MessageParser::default().parse(b"From: a@example.org\r\nAuthentication-Results: mx; spf=pass (x; dmarc=pass header.from=example.org )\r\n\r\n").unwrap();
    assert_eq!(authentication_results(&mail, "mx", "a@example.org")["fromAuthenticated"], false);
}
