//! Recurring engine jobs for IMAP inboxes. Network waits hold no database connections.
use crate::{auth, db::Conn, host::PHost, http::{Req, Resp}, proc, store::Obj, App};
use anyhow::{bail, ensure, Context, Result};
use mail_parser::{MessageParser, MimeHeaders};
use papillon_expr::{value::Fields, Value};
use serde_json::json;
use std::{io::{Read, Write}, net::{IpAddr, TcpStream, ToSocketAddrs}, sync::atomic::Ordering, time::Duration};

fn target(app: &App, c: &mut Conn, model: &str, name: &str) -> Result<(auth::User, Obj)> {
    let user = auth::load(c, name)?.context("Choose an active user")?;
    // Anyone can send mail, so its processes run as an ordinary account: an administrator's rights would reach user and group steps
    ensure!(!user.designer(), "Choose an account with the User role. Anyone who can email the mailbox starts processes as it");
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
                'model',model,'runAs',run_as,'enabled',enabled,'checked',checked,'error',error,'lastUid',last_uid) from pp_mailbox order by host,username", &[])?
                .iter().map(|r| r.get(0)).collect();
            return Ok(Resp::json(json!({"mailboxes": boxes, "models": models})))
        }
        ("POST", []) | ("PUT", [_]) => {
            let j = r.json()?;
            let get = |k: &str| j[k].as_str().unwrap_or("").trim();
            let (model, name) = (get("model"), get("runAs"));
            let (user, _) = target(app, c, model, name)?;
            let enabled = j["enabled"].as_bool().context("Choose whether to poll")?;
            let pw = j["password"].as_str().unwrap_or("");
            ensure!(!pw.contains(['\r','\n','\0']), "Invalid password");
            let secret = (!pw.is_empty()).then(|| auth::encrypt(app.cfg.get("secret.key"), pw)).transpose()?;
            if let [id] = path {
                // A saved password and UID cursor belong to one endpoint only.
                ensure!(c.execute("update pp_mailbox set secret=coalesce($2,secret),model=$3,run_as=$4,enabled=$5,
                    due=now(),revision=revision+1,error=null,checked=null where id=$1", &[id,&secret,&model,&user.username,&enabled])? == 1, "Mailbox no longer exists");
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
                ensure!(c.execute("insert into pp_mailbox(id,host,port,tls,username,secret,model,run_as,enabled)
                    values($1,$2,$3,$4,$5,$6,$7,$8,$9) on conflict do nothing", &[&id,&host,&port,&tls,&login,&secret,&model,&user.username,&enabled])? == 1, "That mailbox is already configured");
                note("mailbox.add", &id);
                return Ok(Resp::json(json!({"id": id})))
            }
        }
        ("DELETE", [id]) => {
            c.execute("delete from pp_mailbox where id=$1", &[id])?;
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
            Ok(Err(_)) | Err(_) => app.log.error("Mailbox worker failed. Retrying."),
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

fn work(app: &App) -> Result<bool> {
    let Some(row) = app.pool.get()?.query_opt("update pp_mailbox set due=now()+interval '1 minute',revision=revision+1
        where id=(select id from pp_mailbox where enabled and due<=now() order by due limit 1 for update skip locked)
        returning id,revision,host,port,tls,username,secret,model,run_as,validity,last_uid", &[])? else { return Ok(false) };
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
        // Use the same ring provider as the other network clients.
        #[allow(deprecated)]
        let provider = rustls::crypto::ring::default_provider();
        let config = rustls::ClientConfig::builder_with_provider(provider.into())
            .with_safe_default_protocol_versions()?.with_root_certificates(roots).with_no_client_auth();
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
    for uid in ids.into_iter().take(10) {
        if app.draining.load(Ordering::SeqCst) { break }
        let sizes = session.uid_fetch(uid.to_string(), "(UID RFC822.SIZE)").context("Cannot check message size")?;
        let size = sizes.iter().find(|m| m.uid == Some(uid)).and_then(|m| m.size).context("Missing message size")?;
        // A message that can never be taken is skipped, so one bad email doesn't stop the mailbox
        if u64::from(size) > max { skip(app, row, validity, uid.into(), "it is over the size limit")?; continue }
        let data = session.uid_fetch(uid.to_string(), "(UID BODY.PEEK[])").context("Cannot fetch message")?;
        let raw = data.iter().find(|m| m.uid == Some(uid)).and_then(|m| m.body()).context("Missing message")?;
        if raw.len() as u64 > max { skip(app, row, validity, uid.into(), "it is over the size limit")?; continue }
        if let Err(e) = deliver(app, row, validity, uid.into(), raw) {
            // Database and mailbox changes are worth retrying; anything about the message itself isn't
            if e.chain().any(|x| x.downcast_ref::<postgres::Error>().is_some() || x.to_string() == "Mailbox changed") {
                return Err(e).with_context(|| format!("Cannot start process for UID {uid}. Check the model parameters, user and message."))
            }
            skip(app, row, validity, uid.into(), "the process couldn't start with it")?;
        }
    }
    let _ = session.logout();
    Ok(())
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
    let (user, o) = target(app, &mut c, row.get(7), row.get(8))?;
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
        h.c.borrow_mut().execute("insert into pp_document(id,name,ext,size,bytes,created_by) values ($1,$2,$3,$4,$5,$6)",
            &[&id,&name,&ext,&(bytes.len() as i64),&bytes,&h.user.username])?;
        docs.push(Value::obj("document", id));
    }
    let sender = mail.from().and_then(|a| a.first()).and_then(|a| a.address()).unwrap_or_default();
    let text = |v: &str| Value::text(v.replace('\0', ""));
    let inputs = Fields::from([
        ("sender".into(), text(sender)),
        ("subject".into(), text(mail.subject().unwrap_or_default())),
        ("body".into(), text(&mail.body_text(0).unwrap_or_default())),
        ("attachments".into(), Value::list(docs)),
    ]);
    proc::start(&h, &o, &inputs, None)?;
    h.commit()
}
