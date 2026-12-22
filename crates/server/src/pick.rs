//! What a picker field suggests, and what may be chosen from it.
use crate::{auth::Level, host::PHost, ui::row};
use anyhow::{bail, Context, Result};
use papillon_expr::{value::Fields, Ctx, Env, Host, Value};
use serde_json::{json, Value as J};

type Choice = (Value, String);
const LIMIT: usize = 25;

fn kind(c: &Value) -> String { c.field("#t").map(Value::to_text).unwrap_or_default() }
/// Pickers whose choices are found again on the server, so the browser never names a value itself.
pub fn by_label(kind: &str) -> bool { matches!(kind, "pickerFieldCustom" | "pickerFieldRecords") }
fn filter(c: &Value, k: &str) -> Option<String> { c.field(k).filter(|v| !v.is_empty()).map(|v| if let Value::Obj(o) = v { o.id.clone() } else { v.to_text() }) }

/// A record's title as its record type writes it, or None when this person can't see the record.
pub fn record_title(h: &PHost, ctx: &Ctx, rt: &crate::store::Obj, id: &Value) -> Result<Option<String>> {
    let src = rt.data["titleExpr"].as_str().unwrap_or("");
    let Some(r) = row(h, &rt.uuid, &id.to_json(), title_fields(ctx, rt))? else { return Ok(None) };
    Ok(Some(title(ctx, rt, src, &r, id)))
}
fn title(ctx: &Ctx, rt: &crate::store::Obj, src: &str, r: &Value, id: &Value) -> String {
    let env = Env::root();
    crate::ui::record_values(&env, rt, r, id);
    ctx.run(src, &env).map(|v| v.to_text()).ok().filter(|t| !t.is_empty()).unwrap_or_else(|| format!("{} {}", rt.name, id.to_text()))
}
fn title_fields(ctx: &Ctx, rt: &crate::store::Obj) -> Vec<Value> {
    let mut out = vec![];
    if let Ok(e) = papillon_expr::parse(rt.data["titleExpr"].as_str().unwrap_or("")) { ctx.record_fields(&e, &mut out, &mut Default::default()) }
    out.retain(|f| matches!(f, Value::Obj(o) if o.kind == "recordField" && o.id.starts_with(&rt.uuid)));
    out
}
fn map(f: &[(&str, Value)]) -> Value { Value::map(f.iter().map(|(k, v)| (k.to_string(), v.clone())).collect()) }

fn records(h: &PHost, ctx: &Ctx, c: &Value, q: &str, page: u32) -> Result<Vec<Choice>> {
    let rt = h.readable_record(c.field("recordType").context("Choose a record type")?)?;
    let shape = h.guards()?.strip(crate::records::Table::shape(&h.reg, &rt)?);
    let key = shape.cols.iter().find(|c| c.key).context("This record type has no primary key")?.name.clone();
    let src = rt.data["titleExpr"].as_str().unwrap_or("");
    // Appian's documentation: the search covers the fields used in the record title
    let shown = title_fields(ctx, &rt);
    let mut search = shown.clone();
    if search.is_empty() {
        let low = src.to_lowercase();
        search.extend(shape.cols.iter().filter(|c| low.contains(&format!("rf!{}", c.name.to_lowercase()))).map(|c| Value::text(&c.name)));
    }
    if search.is_empty() { search.push(Value::text(&key)) }
    let any = map(&[("#t", Value::text("queryLogicalExpression")), ("operator", Value::text("OR")), ("filters", Value::list(search.iter().map(|f|
        map(&[("#t", Value::text("queryFilter")), ("field", f.clone()), ("operator", Value::text("includes")), ("value", Value::text(q))])).collect()))]);
    let mut a = Fields::new();
    a.insert("recordType".into(), Value::obj("recordType", &rt.uuid));
    a.insert("fields".into(), Value::list(shown));
    let mut all = vec![any];
    all.extend(c.field("filters").map(Value::items).unwrap_or_default().into_iter().filter(|x| !x.is_null()));
    a.insert("filters".into(), Value::list(all));
    a.insert("fetchTotalCount".into(), Value::Bool(false));
    a.insert("pagingInfo".into(), map(&[("startIndex", Value::Int(1 + i64::from(page) * LIMIT as i64)), ("batchSize", Value::Int(LIMIT as i64 + 1))]));
    Ok(h.query("queryrecordtype", &a)?.rows.into_iter().map(|r| { let id = r.field(&key).cloned().unwrap_or(Value::Null); let t = title(ctx, &rt, src, &r, &id); (id, t) }).collect())
}

/// Groups inside a group, at any depth, without the group itself.
fn subgroups(h: &PHost, g: &str) -> Result<Vec<String>> {
    Ok(h.c.borrow_mut().query("with recursive s(id) as (select $1::text union select m.member from pp_members m join s on m.grp=s.id where m.is_group) select id from s where id<>$1", &[&g])?.iter().map(|r| r.get(0)).collect())
}
fn parent(h: &PHost, id: &str) -> Result<Option<String>> {
    if let Some(o) = h.reg.get(id) { return Ok(o.parent.clone()) }
    Ok(h.c.borrow_mut().query_opt("select parent from pp_folder where id=$1", &[&id])?.and_then(|r| r.get(0)))
}
fn inside(h: &PHost, folder: Option<String>, root: &str) -> Result<bool> {
    let mut at = folder;
    for _ in 0..50 { match at { None => return Ok(false), Some(f) if f == root => return Ok(true), Some(f) => at = parent(h, &f)? } }
    Ok(false)
}

/// Whether this kind of picker takes this kind of value, and the person may see it.
pub fn offers(h: &PHost, picker: &str, o: &papillon_expr::value::ObjRef) -> bool {
    match o.kind.as_str() {
        "user" => picker.contains("User"), "group" => picker.contains("Group"), "document" => picker.contains("Document"),
        "folder" => picker.contains("Folder") && crate::plugins::visible_folder(h, &o.id).unwrap_or(false),
        _ => false,
    }
}

/// Whether a person, group, document or folder fits the picker's own filter.
pub fn allowed(h: &PHost, c: &Value, x: &Value) -> Result<bool> {
    let Value::Obj(o) = x else { return Ok(false) };
    Ok(match o.kind.as_str() {
        "user" => match filter(c, "groupFilter") { Some(g) => h.members(&g)?.iter().any(|m| m.eq_ignore_ascii_case(&o.id)), None => true },
        "group" => match filter(c, "groupFilter") { Some(g) => subgroups(h, &g)?.contains(&o.id), None => true },
        "document" => match filter(c, "folderFilter") {
            Some(f) => { let at = h.c.borrow_mut().query_opt("select folder from pp_document where id=$1", &[&o.id])?.and_then(|r| r.get(0)); inside(h, at, &f)? }
            None => true,
        },
        _ => match filter(c, "folderFilter") { Some(f) => inside(h, parent(h, &o.id)?, &f)?, None => true },
    })
}

/// The choices a picker offers for what someone typed.
pub fn suggest(h: &PHost, ctx: &Ctx, env: &Env, c: &Value, q: &str, page: &J) -> Result<(Vec<Choice>, bool)> {
    if kind(c) == "pickerFieldRecords" {
        if h.portal_screen.borrow().is_some() { bail!("This picker requires sign-in") }
        let page = if page.is_null() { 0 } else { page.as_u64().and_then(|n| u32::try_from(n).ok()).context("Invalid suggestion page")? };
        let q = q.trim();
        if q.is_empty() || q.len() > 400 { return Ok((vec![], false)) }
        let mut found = records(h, ctx, c, q, page)?;
        let more = found.len() > LIMIT;
        found.truncate(LIMIT);
        return Ok((found, more))
    }
    Ok((other_suggestions(h, ctx, env, c, q)?, false))
}

fn other_suggestions(h: &PHost, ctx: &Ctx, env: &Env, c: &Value, q: &str) -> Result<Vec<Choice>> {
    let q = q.trim();
    let k = kind(c);
    if q.is_empty() || q.len() > 400 { return Ok(vec![]) }
    if k == "pickerFieldCustom" {
        let Some(f) = c.field("suggestFunction").filter(|f| matches!(f, Value::Func(_))) else { bail!("This picker needs a suggestFunction") };
        let r = ctx.apply(f, vec![Value::text(q)], env)?;
        let (data, ids) = (r.field("data").map(Value::items).unwrap_or_default(), r.field("identifiers").map(Value::items).unwrap_or_default());
        if data.len() != ids.len() { bail!("This picker's suggestFunction returned {} labels and {} identifiers", data.len(), ids.len()) }
        return Ok(ids.into_iter().zip(data.iter().map(Value::to_text)).filter(|(i, _)| !i.is_null()).take(100).collect())
    }
    // Everything else lists people, files or records, which portal visitors never see
    if h.portal_screen.borrow().is_some() { bail!("This picker requires sign-in") }
    let like = format!("%{}%", q.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
    let low = q.to_lowercase();
    let mut out = vec![];
    if k.contains("User") {
        let within = filter(c, "groupFilter").map(|g| h.members(&g)).transpose()?.map(|m| m.iter().map(|x| x.to_lowercase()).collect::<Vec<_>>());
        for r in h.c.borrow_mut().query("select username, trim(first_name || ' ' || last_name) from pp_user where active and (username ilike $1 or first_name || ' ' || last_name ilike $1) and ($2::text[] is null or lower(username)=any($2)) order by 1 limit 25", &[&like, &within])? {
            let (u, n): (String, String) = (r.get(0), r.get(1));
            out.push((Value::obj("user", &u), if n.is_empty() { u } else { n }));
        }
    }
    if k.contains("Group") {
        let within = filter(c, "groupFilter").map(|g| subgroups(h, &g)).transpose()?;
        out.extend(h.reg.of("group").iter().filter(|g| g.name.to_lowercase().contains(&low) && within.as_ref().is_none_or(|w| w.contains(&g.uuid))).take(LIMIT).map(|g| (Value::obj("group", &g.uuid), g.name.clone())));
    }
    if k.contains("Document") {
        // The person's own files come first, so other people's can't crowd them out
        let found: Vec<(String, String, bool)> = h.c.borrow_mut().query("select id, name, lower(created_by) is not distinct from lower($2) as own from pp_document where portal_screen is null and name ilike $1 order by own desc, name, id limit 500", &[&like, &h.user.username])?.iter().map(|r| (r.get(0), r.get(1), r.get(2))).collect();
        // Access through processes, tasks and records takes several queries a file, so only so many are looked into
        let mut slow = 0;
        let before = out.len();
        for (id, name, own) in found {
            if out.len() - before == LIMIT { break }
            if !own && !h.user.admin() && h.reg.get(&id).is_none() { slow += 1; if slow > 100 { continue } }
            let v = Value::obj("document", &id);
            if crate::http::can_download(h, &id).unwrap_or(false) && allowed(h, c, &v)? { out.push((v, name)) }
        }
    }
    if k.contains("Folder") {
        let before = out.len();
        for o in h.reg.of("folder") {
            if out.len() - before == LIMIT { break }
            let v = Value::obj("folder", &o.uuid);
            if o.name.to_lowercase().contains(&low) && h.can(&o) >= Level::Viewer && allowed(h, c, &v)? { out.push((v, o.name.clone())) }
        }
    }
    Ok(out)
}

/// What the browser shows for each choice.
pub fn listed(found: &[Choice]) -> J {
    J::Array(found.iter().map(|(v, l)| match v { Value::Obj(o) if o.kind != "recordType" => json!({"$obj": o.kind, "id": o.id, "label": l}), _ => json!({"label": l}) }).collect())
}

/// The new value of a custom or record picker: which current choices stay, and one suggestion to add.
pub fn chosen(h: &PHost, ctx: &Ctx, env: &Env, c: &Value, v: &J) -> Result<Value> {
    let had = c.field("value").map(Value::items).unwrap_or_default();
    let mut l: Vec<Value> = had.iter().enumerate().filter(|(i, _)| v["keep"].as_array().is_some_and(|k| k.iter().any(|x| x.as_u64() == Some(*i as u64)))).map(|(_, x)| x.clone()).collect();
    if let Some(a) = v["add"].as_object() {
        let (q, label) = (a.get("q").and_then(J::as_str).unwrap_or(""), a.get("label").and_then(J::as_str).unwrap_or(""));
        let at = a.get("at").and_then(J::as_u64).unwrap_or(u64::MAX) as usize;
        let (id, _) = suggest(h, ctx, env, c, q, &v["add"]["page"])?.0.into_iter().nth(at).filter(|(_, l)| l == label).context("That isn't one of the choices any more. Search again")?;
        if !l.contains(&id) { l.push(id) }
    }
    let max = c.field("maxSelections").and_then(Value::int).unwrap_or(i64::MAX);
    if l.len() > had.len() && l.len() as i64 > max { bail!("Choose no more than {max}") }
    Ok(match l.len() { 0 => Value::Null, 1 => l.remove(0), _ => Value::list(l) })
}
