//! One level under an event comment. The screen supplies the source, never the caller.
use crate::{auth, host::PHost, http::deny, records::Table, ui};
use anyhow::Result;
use papillon_expr::{Ctx, Value};
use serde_json::{json, Value as J};

fn thread(source: &J, comment: &str) -> String {
    auth::sha(&json!([source["type"], source["id"], source["field"], comment]).to_string())
}
/// Where the replies are kept. They stay when the comment is edited. The time of the event keeps them away from
/// another record that gets the same key after a delete outside Papillon.
fn discussion(source: &J) -> String {
    auth::sha(&json!([source["type"], source["id"], source["field"], source["timestamp"], source["at"]]).to_string())
}

pub fn identify(event: &mut J, source: &Value, id: &Value, page: i64) {
    let Some(Value::Obj(field)) = source.field("comment") else { return };
    let Some(Value::Obj(rt)) = source.field("recordType") else { return };
    let Some(Value::Obj(timestamp)) = source.field("timestamp") else { return };
    let comment = event["comment"].as_str().unwrap_or("");
    if field.kind != "recordField" || comment.trim().is_empty() || id.is_empty() { return }
    let key = json!({"type":rt.id, "id":id.to_json(), "field":field.id, "timestamp":timestamp.id, "at":event["at"]});
    // The text people see is part of what they reply to, so a reply to an older text is refused.
    // Replies from before 23 December 2026, and from nodes that still run that version, are kept under it.
    event["thread"] = json!(thread(&key, comment));
    event["source"] = key;
    event["canReply"] = json!(source.field("allowUsersToReply").is_none_or(Value::truthy));
    event["page"] = json!(page);
}

// Read all threads for the visible page in one round trip, including read-only lists.
pub fn attach(h: &PHost, events: &mut [J]) -> Result<()> {
    let keys: Vec<String> = events.iter().filter(|e| e["thread"].is_string())
        .flat_map(|e| [discussion(&e["source"]), e["thread"].as_str().unwrap_or("").into()]).collect();
    if keys.is_empty() { return Ok(()) }
    let mut replies = std::collections::HashMap::<String, Vec<(i64, J)>>::new();
    for row in h.c.borrow_mut().query("select thread, author, message, (at at time zone 'UTC')::text, id
        from pp_event_reply where thread=any($1) order by id", &[&keys])? {
        replies.entry(row.get(0)).or_default().push((row.get(4), json!({"actor":row.get::<_,String>(1),
            "comment":row.get::<_,String>(2), "at":row.get::<_,String>(3)})));
    }
    for e in events {
        // Keep the record identifiers used for notification checks on the server.
        let source = e.as_object_mut().and_then(|obj| obj.remove("source")).unwrap_or(J::Null);
        if let Some(key) = e["thread"].as_str() {
            let mut all: Vec<_> = [discussion(&source).as_str(), key].iter().filter_map(|k| replies.get(*k)).flatten().collect();
            all.sort_by_key(|r| r.0);
            e["replies"] = all.into_iter().map(|r| r.1.clone()).collect();
        }
    }
    Ok(())
}

// Recheck the fields as well as the row. Alerts from before discussions had a time name the comment's text.
fn visible(h: &PHost, source: &J, key: &str) -> Result<bool> {
    let field = Value::obj("recordField", source["field"].as_str().unwrap_or(""));
    let timestamp = source["timestamp"].as_str().map(|f| Value::obj("recordField", f));
    let fields = [Some(field.clone()), timestamp.clone()].into_iter().flatten().collect();
    let Some(row) = ui::row(h, source["type"].as_str().unwrap_or(""), &source["id"], fields)? else { return Ok(false) };
    let ctx = Ctx::new(h);
    let v = ctx.index(&row, &field)?;
    if v.to_text().trim().is_empty() { return Ok(false) }
    let Some(timestamp) = timestamp else { return Ok(thread(source, &v.to_text()) == key) };
    let Value::DateTime(at) = ctx.index(&row, &timestamp)? else { return Ok(false) };
    Ok(source["at"] == at.to_string() && discussion(source) == key)
}

pub fn post(h: &PHost, page: &J, request: &J) -> Result<J> {
    let message = request["message"].as_str().unwrap_or("").trim();
    if message.is_empty() || message.chars().count() > 2000 || message.contains('\0') { return deny(400, "Write a reply of up to 2,000 characters") }
    let Some(event) = page["events"].as_array().and_then(|a| a.iter().find(|e| e["canReply"] == true && e["thread"] == request["thread"])) else {
        return deny(403, "This comment is unavailable. Refresh the history.")
    };
    let source = &event["source"];
    let (key, older) = (discussion(source), event["thread"].as_str().unwrap());
    let key = key.as_str();
    // A delete must either see this reply or finish before we try to post it.
    let rt = h.readable_record(&Value::obj("recordType", source["type"].as_str().unwrap_or("")))?;
    if Table::source_rule(&rt).is_none() {
        let table = Table::record(&h.reg, &rt)?;
        if !table.lock_row(&mut **h.c.borrow_mut(), &Value::from_json(&source["id"]))? {
            return deny(403, "This comment is unavailable. Refresh the history.")
        }
    }
    let me = &h.user.username;
    // Order simultaneous replies, so the second writer sees the first participant.
    h.c.borrow_mut().execute("select pg_advisory_xact_lock(hashtextextended($1, 7312))", &[&key])?;
    // Everyone else in the discussion is told about this reply below, so their alerts for older ones can go
    if h.c.borrow_mut().execute("update pp_event_reply set thread=$1 where thread=$2", &[&key, &older])? > 0 {
        h.c.borrow_mut().execute("delete from pp_reply_alert where thread=$1", &[&older])?;
    }
    let participants = h.c.borrow_mut().query("select author from pp_event_reply where thread=$1 order by id", &[&key])?;
    // The answer to the first press may have been lost.
    let press = request["key"].as_str().filter(|k| k.len() <= 64 && !k.contains('\0'));
    if let Some(r) = h.c.borrow_mut().query_opt("select message,(at at time zone 'UTC')::text from pp_event_reply where thread=$1 and author=$2 and key=$3 limit 1", &[&key, me, &press])? {
        return Ok(json!({"actor":me, "comment":r.get::<_,String>(0), "at":r.get::<_,String>(1)}))
    }
    if participants.len() >= 100 { return deny(400, "This comment already has 100 replies") }
    let mut names: std::collections::BTreeSet<String> = participants.iter().map(|r| r.get(0)).collect();
    if let Some(name) = event["actor"].as_str().filter(|n| !n.is_empty()) { names.insert(name.into()); }
    let row = h.c.borrow_mut().query_one("insert into pp_event_reply(thread,author,message,key,rt,record_id) values ($1,$2,$3,$4,$5,$6) returning id,(at at time zone 'UTC')::text",
        &[&key, me, &message, &press, &rt.uuid, &source["id"]])?;
    let id: i64 = row.get(0);
    for name in names {
        if name.eq_ignore_ascii_case(me) { continue }
        let Some(user) = auth::load(&mut h.c.borrow_mut(), &name)? else { continue };
        let reader = h.scoped(h.current.clone(), user);
        if visible(&reader, source, key).unwrap_or(false) {
            h.c.borrow_mut().execute("insert into pp_reply_alert(username,thread,source,reply) values ($1,$2,$3,$4)
                on conflict(username,thread) do update set reply=excluded.reply,source=excluded.source", &[&reader.user.username, &key, source, &id])?;
        }
    }
    Ok(json!({"actor":me, "comment":message, "at":row.get::<_,String>(1)}))
}

pub fn alerts(h: &PHost) -> Result<Vec<J>> {
    let rows = h.c.borrow_mut().query("select a.reply,a.thread,a.source,r.author,r.message from pp_reply_alert a
        join pp_event_reply r on r.id=a.reply where a.username=$1 order by a.reply desc limit 200", &[&h.user.username])?;
    let (mut out, mut gone, mut failed) = (vec![], vec![], false);
    for r in rows {
        let source: J = r.get(2);
        match visible(h, &source, r.get(1)) {
            Ok(true) => {
                out.push(json!({"id":r.get::<_,i64>(0), "actor":r.get::<_,String>(3), "comment":r.get::<_,String>(4)}));
                if out.len() == 50 { break }
            }
            Ok(false) => gone.push(r.get::<_,String>(1)),
            Err(_) => failed = true,
        }
    }
    // Alerts for comments this person can't see any more would crowd out the others.
    // A failed check says nothing about access, and may have ended the transaction.
    if !gone.is_empty() && !failed {
        h.c.borrow_mut().execute("delete from pp_reply_alert where username=$1 and thread=any($2)", &[&h.user.username, &gone])?;
    }
    Ok(out)
}
