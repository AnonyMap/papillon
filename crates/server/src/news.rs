//! Feed visibility, record tags and in-app mentions.
use crate::{auth::Level, host::PHost, http::{deny, Http, Req, Resp}, records, ui};
use anyhow::{anyhow, Result};
use papillon_expr::ExprError;
use serde_json::{json, Value as J};

fn sees_entry(h: &PHost, v: &Option<J>) -> bool {
    let named = |k: &str, f: &dyn Fn(&str) -> bool| v.as_ref().is_some_and(|v| v[k].as_array().into_iter().flatten().filter_map(J::as_str).any(f));
    v.is_none() || h.user.admin() || named("users", &|x| x.eq_ignore_ascii_case(&h.user.username)) || named("groups", &|x| h.user.groups.contains(x))
}

// Keep only references. A name or a copy of the row would outlive its access rules.
pub fn tags(h: &PHost, raw: &J) -> Result<J, ExprError> {
    let bad = || ExprError::new("Choose up to ten records you can read, each with a recordType and identifier");
    let items = raw.as_array().filter(|v| v.len() <= 10).ok_or_else(bad)?;
    let mut out = vec![];
    for item in items {
        let rt = &item["recordType"];
        let rt = rt.as_str().or_else(|| rt["id"].as_str()).ok_or_else(bad)?;
        let id = &item["identifier"];
        let id = if id.is_i64() { id.to_string() } else { id.as_str().ok_or_else(bad)?.to_owned() };
        if id.is_empty() || id.len() > 512 { return Err(bad()) }
        out.push(json!({"recordType":rt, "identifier":id}));
    }
    let tags = J::Array(out);
    if !visible(h, &tags) { return Err(bad()) }
    Ok(tags)
}

// Entries posted before record tags carried their type hold bare identifiers: those name no record and hide nothing
fn visible(h: &PHost, tags: &J) -> bool {
    tags.as_array().is_none_or(|items| items.iter().all(|tag| match tag["recordType"].as_str() {
        None => true,
        Some(rt) => h.reg.get(rt).is_some() && matches!(ui::row(h, rt, &tag["identifier"], vec![]), Ok(Some(_))),
    }))
}

// Posts and comments are cheap to write and each one can notify people: keep one person to a sensible pace
fn too_fast(h: &PHost) -> Result<bool> {
    let n: i64 = h.c.borrow_mut().query_one("select (select count(*) from pp_feed_entry where lower(author)=lower($1) and at > now() - interval '1 minute')
        + (select count(*) from pp_feed_comment where lower(author)=lower($1) and at > now() - interval '1 minute')", &[&h.user.username])?.get(0);
    Ok(n >= 20)
}

// One pending notification per thread. Match whole usernames, excluding email addresses.
pub fn notify(h: &PHost, entry: i64, message: &str) -> Result<(), ExprError> {
    let word = |c: char| c.is_alphanumeric() || matches!(c, '_' | '.' | '-');
    let names: Vec<_> = message.match_indices('@').filter(|(i, _)| !message[..*i].ends_with(word))
        .map(|(i, _)| message[i+1..].split(|c| !word(c)).next().unwrap_or("").trim_end_matches('.').to_lowercase())
        .filter(|n| !n.is_empty()).collect();
    let mut names = names; names.sort(); names.dedup();
    if names.len() > 20 { return Err(ExprError::new("Mention up to 20 people at a time")) }
    if !names.is_empty() {
        h.c.borrow_mut().execute("insert into pp_mention(username,entry)
            select username,$1 from pp_user where active and lower(username)=any($2) and lower(username)<>lower($3)
            on conflict(username,entry) do update set id=excluded.id", &[&entry, &names, &h.user.username]).map_err(records::db)?;
    }
    Ok(())
}

pub fn alerts(h: &PHost) -> Result<Vec<J>> {
    let rows = h.c.borrow_mut().query("select m.id,e.id,e.feed,e.viewers,e.tags from pp_mention m join pp_feed_entry e on e.id=m.entry
        where m.username=$1 order by m.id desc limit 1000", &[&h.user.username])?;
    let mut alerts = vec![];
    for r in rows {
        if alerts.len() == 50 { break }
        let Some(feed) = h.reg.get(&r.get::<_, String>(2)).filter(|f| f.kind == "tempoFeed" && h.can(f) >= Level::Viewer) else { continue };
        if sees_entry(h, &r.get(3)) && visible(h, &r.get(4)) {
            alerts.push(json!({"id":r.get::<_,i64>(0), "entry":r.get::<_,i64>(1), "feed":feed.name}));
        }
    }
    Ok(alerts)
}

pub fn post(h: &PHost, j: &J) -> Result<Resp> {
    let Some(feed) = h.reg.get(j["feed"].as_str().unwrap_or("")).filter(|f| f.kind == "tempoFeed" && h.can(f) >= Level::Viewer)
        else { return deny(404, "Choose a feed you can see") };
    let msg = j["message"].as_str().unwrap_or("").trim();
    if msg.is_empty() || msg.chars().count() > 10000 { return deny(400, "Write a post of up to 10,000 characters") }
    if too_fast(h)? { return deny(429, "You've posted a lot in the last minute. Wait a moment and try again") }
    let tags = tags(h, j.get("tags").unwrap_or(&json!([]))).map_err(|e| anyhow!(Http(400, e.to_string())))?;
    let id = h.c.borrow_mut().query_one("insert into pp_feed_entry(feed,author,message,tags) values ($1,$2,$3,$4) returning id",
        &[&feed.uuid, &h.user.username, &msg, &tags])?.get(0);
    notify(h, id, msg).map_err(|e| anyhow!(Http(400, e.to_string())))?;
    Ok(Resp::json(json!({"id":id})))
}

pub fn list(h: &PHost, r: &Req) -> Result<Resp> {
    let feeds: Vec<_> = h.reg.of("tempoFeed").into_iter().filter(|f| h.can(f) >= Level::Viewer).collect();
    let want = r.q("feed").filter(|f| !f.is_empty());
    let ids: Vec<String> = feeds.iter().filter(|f| want.as_deref().is_none_or(|w| w == f.uuid)).map(|f| f.uuid.clone()).collect();
    let before = r.q("before").and_then(|b| b.parse::<i64>().ok()).unwrap_or(i64::MAX);
    let tag = match (r.q("type"), r.q("id")) {
        (Some(rt), Some(id)) => Some(json!([{"recordType":rt,"identifier":id}])),
        (None, None) => None,
        _ => return deny(400, "Choose a record"),
    };
    let entry = r.q("entry").and_then(|id| id.parse::<i64>().ok());
    let rows = h.c.borrow_mut().query("select e.id, e.feed, e.author, e.message, e.viewers, e.at, coalesce(nullif(trim(u.first_name || ' ' || u.last_name), ''), e.author), e.tags from pp_feed_entry e left join pp_user u on lower(u.username)=lower(e.author) where e.feed = any($1) and e.id < $2 and ($3::jsonb is null or tags @> $3) and ($4::bigint is null or e.id=$4) order by e.id desc limit 200", &[&ids, &before, &tag, &entry])?;
    let mut shown = vec![];
    for row in &rows {
        if sees_entry(h, &row.get(4)) && visible(h, &row.get(7)) { shown.push(row); }
        if shown.len() == 30 { break }
    }
    let next = if shown.len() == 30 { shown.last().map(|r| r.get::<_, i64>(0)) }
        else if rows.len() == 200 { rows.last().map(|r| r.get(0)) } else { None };
    let eids: Vec<i64> = shown.iter().map(|r| r.get(0)).collect();
    let comments = h.c.borrow_mut().query("select c.entry, c.author, c.message, c.at, coalesce(nullif(trim(u.first_name || ' ' || u.last_name), ''), c.author) from pp_feed_comment c left join pp_user u on lower(u.username)=lower(c.author) where c.entry = any($1) order by c.id", &[&eids])?;
    let name = |id: &str| feeds.iter().find(|f| f.uuid == id).map(|f| f.name.clone()).unwrap_or_default();
    let entries: Vec<J> = shown.iter().map(|r| { let id: i64 = r.get(0); json!({ "id": id, "tags": r.get::<_, J>(7), "feed": name(&r.get::<_, String>(1)), "author": r.get::<_, String>(6), "message": r.get::<_, String>(3), "at": r.get::<_, chrono::DateTime<chrono::Utc>>(5),
        "comments": comments.iter().filter(|c| c.get::<_, i64>(0) == id).map(|c| json!({ "author": c.get::<_, String>(4), "message": c.get::<_, String>(2), "at": c.get::<_, chrono::DateTime<chrono::Utc>>(3) })).collect::<Vec<_>>() }) }).collect();
    Ok(Resp::json(json!({ "feeds": feeds.iter().filter(|f| f.data["showInCatalog"] != false).map(|f| json!({ "uuid": f.uuid, "name": f.name, "description": f.description })).collect::<Vec<_>>(), "entries": entries, "next": next, "more": next.is_some() })))
}

pub fn comment(h: &PHost, id: &str, j: &J) -> Result<Resp> {
    let id: i64 = id.parse().map_err(|_| anyhow!(Http(404, "There is no such entry".into())))?;
    let msg = j["message"].as_str().unwrap_or("").trim().to_string();
    if msg.is_empty() || msg.chars().count() > 4000 { return deny(400, "Write a comment of up to 4,000 characters") }
    if too_fast(h)? { return deny(429, "You've posted a lot in the last minute. Wait a moment and try again") }
    let r = h.c.borrow_mut().query_opt("select feed, viewers, tags from pp_feed_entry where id=$1", &[&id])?;
    let Some(r) = r else { return deny(404, "There is no such entry") };
    let feed = h.reg.get(&r.get::<_, String>(0)).filter(|f| f.kind == "tempoFeed" && h.can(f) >= Level::Viewer);
    let v: Option<J> = r.get(1);
    if feed.is_none() || !sees_entry(h, &v) || !visible(h, &r.get(2)) { return deny(404, "There is no such entry") }
    h.c.borrow_mut().execute("insert into pp_feed_comment(entry,author,message) values ($1,$2,$3)", &[&id, &h.user.username, &msg])?;
    notify(h, id, &msg).map_err(|e| anyhow!(Http(400, e.to_string())))?;
    Ok(Resp::json(json!({ "ok": true })))
}
