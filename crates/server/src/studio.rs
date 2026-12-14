//! Papillon Studio: browsing, editing and testing design objects.
use crate::auth::{Level, User};
use crate::deploy;
use crate::host::PHost;
use crate::http::{deny, tx, Http, Req, Resp};
use crate::store::{self, Obj};
use crate::App;
use anyhow::{anyhow, bail, Context, Result};
use papillon_expr::{eval, functions, refs, Ctx, Env, Value};
use papillon_package::{lists, new, object, Object};
use papillon_process::Model;
use serde_json::{json, Value as J};

/// Keys that hold expressions inside an object's data.
const EXPR: &[&str] = &["definition", "expression", "listExpr", "titleExpr", "filterExpr", "ui", "visible", "context", "header"];
type Conv<'a> = &'a dyn Fn(&str) -> Result<String>;
fn convert(j: &mut J, f: Conv) -> Result<()> {
    match j {
        J::Object(m) => for (k, v) in m.iter_mut() { if let (true, J::String(s)) = (EXPR.contains(&k.as_str()), &*v) { *v = json!(f(s)?) } else { convert(v, f)? } },
        J::Array(a) => for x in a { convert(x, f)? },
        _ => {}
    }
    Ok(())
}
fn convert_model(m: &mut Model, f: &dyn Fn(&str, &str) -> Result<String>) -> Result<()> {
    let mut go = |s: &mut String, w: &str| -> Result<()> { if !s.trim().is_empty() { *s = f(s, w)? } Ok(()) };
    let form = |x: &mut papillon_process::model::Form, w: &str, go: &mut dyn FnMut(&mut String, &str) -> Result<()>| -> Result<()> { go(&mut x.expression, w)?; for i in &mut x.inputs { go(&mut i.1, w)? } Ok(()) };
    if let Some(x) = &mut m.start_form { form(x, "start form", &mut go)? }
    for n in &mut m.nodes {
        let w = n.name.clone();
        for p in &mut n.params { go(&mut p.expr, &w)? }
        for o in &mut n.outputs { go(&mut o.expr, &w)?; go(&mut o.target, &w)? }
        for r in &mut n.rules { go(&mut r.expr, &w)? }
        for a in &mut n.assignees { if a.kind != "user" && a.kind != "group" { go(&mut a.value, &w)? } }
        if let Some(x) = &mut n.form { form(x, &w, &mut go)? }
        if let Some(x) = &mut n.sub { for o in x.inputs.iter_mut().chain(&mut x.outputs) { go(&mut o.expr, &w)? } }
        if let Some(x) = &mut n.multi { go(&mut x.expr, &w)? }
        for c in &mut n.conditions { go(c, &w)? }
    }
    Ok(())
}
/// Every expression an object contains, stored form.
fn exprs(o: &Obj) -> String {
    let mut out = String::new();
    fn walk(j: &J, out: &mut String) { match j { J::Object(m) => for (k, v) in m { if let (true, J::String(s)) = (EXPR.contains(&k.as_str()), v) { out.push_str(s); out.push('\n') } else { walk(v, out) } }, J::Array(a) => a.iter().for_each(|x| walk(x, out)), _ => {} } }
    walk(&o.data, &mut out);
    out
}
fn need(h: &PHost, id: &str, l: Level) -> Result<Obj> {
    let o = h.reg.get(id).ok_or_else(|| anyhow!(Http(404, "This object doesn't exist".into())))?;
    let has = level_of(h, &o);
    if has < Level::Viewer { return deny(404, "This object doesn't exist") }
    if has < l { return deny(403, format!("You don't have permission to change {}", o.name)) }
    Ok(o)
}
/// Data types have no security of their own, so any designer may read them.
fn level_of(h: &PHost, o: &Obj) -> Level { let l = h.can(o); if matches!(o.kind.as_str(), "datatype" | "group") { l.max(Level::Viewer) } else { l } }
fn card(o: &Obj) -> J { json!({ "uuid": o.uuid, "kind": o.kind, "name": o.name, "description": o.description, "parent": o.parent, "version": o.version }) }

fn detail(h: &PHost, o: &Obj) -> Result<J> {
    let show = |s: &str| Ok(refs::to_display(s, &*h.reg).unwrap_or_else(|_| s.into()));
    let mut j = card(o);
    let mut d = o.data.clone();
    convert(&mut d, &show)?;
    if let Some(r) = d["roles"].as_object_mut() { r.remove("public"); }
    j["data"] = d;
    j["level"] = json!(format!("{:?}", level_of(h, o)).to_lowercase());
    if o.kind == "processModel" { let mut m = (*o.model()?).clone(); convert_model(&mut m, &|s, _| show(s))?; j["model"] = serde_json::to_value(&m)?; }
    Ok(j)
}

pub fn route(app: &'static App, r: &Req, u: &User, seg: &[&str]) -> Result<Resp> {
    let js = |j: J| Ok(Resp::json(j));
    match (r.method.as_str(), seg) {
        ("GET", ["catalog"]) => js(json!({
            "functions": functions::names(), "components": eval::COMPONENTS, "builders": eval::BUILDERS.iter().map(|b| json!({ "name": b.0, "params": b.1 })).collect::<Vec<_>>(),
            "steps": (["core.0", "core.1", "core.4", "core.2", "core.3", "core.7", "internal.17", "internal.16", "internal.38", "internal3.write_records_to_source_23r3", "internal3.delete_records_from_source_23r4", "internal3.integration", "internal3.sendemail3"].map(|k| json!({ "kind": k, "label": papillon_process::model::kind_label(k) }))),
            "types": ["Text", "Integer", "Decimal", "Boolean", "Date", "DateTime", "Time", "User", "Group", "Document", "Any Type"],
        })),
        ("GET", ["objects"]) => tx(app, u, |h| {
            let app_id = r.q("app");
            let in_app: Option<std::collections::HashSet<String>> = match &app_id { Some(a) => Some(h.c.borrow_mut().query("select uuid from pp_member where app=$1", &[a])?.iter().map(|r| r.get(0)).collect()), None => None };
            let when: std::collections::HashMap<String, (chrono::DateTime<chrono::Utc>, String)> = h.c.borrow_mut().query("select uuid,updated_at,updated_by from pp_object where not deleted", &[])?.iter().map(|r| (r.get(0), (r.get(1), r.get(2)))).collect();
            let mut v: Vec<(String, J)> = h.reg.all().filter(|o| in_app.as_ref().is_none_or(|s| s.contains(&o.uuid)) && level_of(h, o) >= Level::Viewer).map(|o| { let mut j = card(o); if let Some((a, b)) = when.get(&o.uuid) { j["updatedAt"] = json!(a); j["updatedBy"] = json!(b) } (o.name.to_lowercase(), j) }).collect();
            v.sort_by(|a, b| a.0.cmp(&b.0));
            js(json!(v.into_iter().map(|x| x.1).collect::<Vec<_>>()))
        }),
        ("POST", ["objects"]) => { let j = r.json()?; let v = tx(app, u, |h| { let o = create(h, &j)?; store::audit(&mut **h.c.borrow_mut(), &u.username, "create", &o, "")?; Ok(o) })?; js(json!({ "uuid": v })) }
        ("GET", ["objects", id]) => tx(app, u, |h| { let o = need(h, id, Level::Viewer)?; js(detail(h, &o)?) }),
        ("PUT", ["objects", id]) => { let j = r.json()?; let v = tx(app, u, |h| save(h, id, &j))?; js(json!({ "version": v })) }
        ("DELETE", ["objects", id]) => { tx(app, u, |h| {
            let o = need(h, id, Level::Admin)?;
            if o.data["system"] == true { bail!("Built-in groups can't be deleted") }
            let used = dependents(h, &o);
            if !used.is_empty() && r.q("force").is_none() { return deny(409, format!("{} is used by {}. Delete it anyway?", o.name, used.iter().take(5).map(|x| x.name.clone()).collect::<Vec<_>>().join(", "))) }
            let mut c = h.c.borrow_mut();
            c.execute("select pg_advisory_xact_lock(7271002)", &[])?;
            c.execute("insert into pp_object_version(uuid,version,name,xml,by) select uuid,version,name,xml,updated_by from pp_object where uuid=$1 on conflict do nothing", &[id])?;
            c.execute("update pp_object set deleted=true, rev=nextval('pp_rev'), version=version+1 where uuid=$1", &[id])?;
            c.execute("delete from pp_member where uuid=$1 or app=$1", &[id])?;
            store::audit(&mut **c, &u.username, "delete", id, &o.name)
        })?; js(json!({ "ok": true })) }
        ("GET", ["objects", id, "xml"]) => tx(app, u, |h| { let o = need(h, id, Level::Viewer)?; Ok(Resp::text(o.xml.clone())) }),
        ("GET", ["objects", id, "versions"]) => tx(app, u, |h| { need(h, id, Level::Viewer)?; js(json!(h.c.borrow_mut().query("select version,at,by from pp_object_version where uuid=$1 order by version desc limit 100", &[id])?.iter().map(|r| json!({ "version": r.get::<_, i32>(0), "at": r.get::<_, chrono::DateTime<chrono::Utc>>(1), "by": r.get::<_, String>(2) })).collect::<Vec<_>>())) }),
        ("POST", ["objects", id, "restore"]) => { let v = r.json()?["version"].as_i64().unwrap_or(0) as i32; let n = tx(app, u, |h| { let o = need(h, id, Level::Editor)?; let x: String = h.c.borrow_mut().query_opt("select xml from pp_object_version where uuid=$1 and version=$2", &[id, &v])?.context("That version isn't kept")?.get(0); Ok(store::save_xml(&mut **h.c.borrow_mut(), &o.path, &x, &u.username, None)?.1) })?; js(json!({ "version": n })) }
        ("GET", ["objects", id, "uses"]) => tx(app, u, |h| {
            let o = need(h, id, Level::Viewer)?;
            let mut to: Vec<J> = refs_of(&o).iter().filter_map(|r| h.reg.get(r)).filter(|x| level_of(h, x) >= Level::Viewer).map(|x| card(&x)).collect();
            to.dedup();
            js(json!({ "usedBy": dependents(h, &o).iter().filter(|x| level_of(h, x) >= Level::Viewer).map(card).collect::<Vec<_>>(), "uses": to }))
        }),
        ("POST", ["test"]) => {
            // Runs an expression without keeping any change
            let j = r.json()?;
            let h = PHost::new(app, app.pool.get()?, u.clone())?;
            h.begin()?;
            let src = refs::to_stored(j["expression"].as_str().unwrap_or(""), "", &*h.reg)?;
            let env = Env::root();
            let ctx = Ctx::new(&h);
            for (k, v) in j["inputs"].as_object().into_iter().flatten() { let x = v["expr"].as_str().unwrap_or(""); let x = if x.trim().is_empty() { Value::Null } else { ctx.run(&refs::to_stored(x, "", &*h.reg)?, &Env::root()).map_err(|e| anyhow!("Input {k}: {e}"))? }; env.set("ri", k, x.cast(crate::records::short(v["type"].as_str().unwrap_or("Any Type"))).unwrap_or(x.clone())) }
            let t = std::time::Instant::now();
            let v = ctx.run(&src, &env)?;
            js(json!({ "value": v.to_plain_json(), "text": v.to_text(), "type": v.type_name(), "ms": t.elapsed().as_secs_f64() * 1000.0 }))
        }
        ("POST", ["stored"]) => { let j = r.json()?; tx(app, u, |h| js(json!({ "expression": refs::to_stored(j["expression"].as_str().unwrap_or(""), "", &*h.reg)? }))) }
        ("POST", ["import"]) => {
            if !u.admin() { return deny(403, "Only administrators can import packages") }
            let f = |n: &str| r.parts.iter().find(|p| p.name == n && !p.bytes.is_empty());
            let p = f("package").context("Choose a package file")?;
            let custom = f("customization").map(|c| String::from_utf8_lossy(&c.bytes).into_owned());
            let go = r.q("go").is_some();
            let id = deploy::begin(app, if go { "import" } else { "inspection" }, p.file.as_deref().unwrap_or("Package"), &u.username, p.bytes.to_vec(), custom)?;
            js(json!({ "id": id }))
        }
        ("GET", ["deployment", id]) => { if !u.admin() { return deny(403, "Only administrators can see deployments") } let d = app.pool.get()?.query_opt("select status,summary,log from pp_deployment where id=$1", &[id])?.context("No such deployment")?; js(json!({ "status": d.get::<_, String>(0), "summary": d.get::<_, J>(1), "log": d.get::<_, String>(2) })) }
        ("GET", ["export", id]) => tx(app, u, |h| { let o = need(h, id, Level::Viewer)?; let e = deploy::export(&mut h.c.borrow_mut(), &h.reg, &[o.uuid.clone()])?; Ok(Resp::bytes("application/zip", e.zip).file(&format!("{}.zip", o.name))) }),
        ("POST", ["apps", a, "members"]) => { let j = r.json()?; tx(app, u, |h| { need(h, a, Level::Editor)?; let m = j["uuid"].as_str().unwrap_or(""); need(h, m, Level::Viewer)?; if j["remove"] == true { h.c.borrow_mut().execute("delete from pp_member where app=$1 and uuid=$2", &[a, &m])?; } else { h.c.borrow_mut().execute("insert into pp_member values ($1,$2) on conflict do nothing", &[a, &m])?; } Ok(()) })?; js(json!({ "ok": true })) }
        _ => deny(404, "Not found"),
    }
}

fn refs_of(o: &Obj) -> Vec<String> {
    let mut v = refs::references(&exprs(o));
    // The raw XML also names process targets, pages and other links
    let x = &o.xml;
    for (i, _) in x.match_indices('-') { if i >= 8 && x.is_char_boundary(i - 8) && x.get(i - 8..i + 28).is_some_and(|s| uuid::Uuid::parse_str(s).is_ok()) { v.push(x[i - 8..i + 28].into()) } }
    for r in &mut v { if let Some(p) = r.strip_prefix("urn:appian:record-") { *r = p.split(':').nth(2).unwrap_or("").split('/').next().unwrap_or("").into() } }
    v.retain(|r| *r != o.uuid);
    v.sort(); v.dedup(); v
}
fn dependents(h: &PHost, o: &Obj) -> Vec<Obj> {
    // Built-in UUIDs can be longer than plain ones, so look for the whole text
    let mut v: Vec<Obj> = h.reg.all().filter(|x| x.uuid != o.uuid && x.kind != "application" && x.xml.contains(&o.uuid)).cloned().collect();
    v.sort_by_key(|x| x.name.to_lowercase()); v
}
fn check_name(h: &PHost, kind: &str, name: &str, uuid: &str) -> Result<()> {
    if name.trim().is_empty() { bail!("Give it a name") }
    let code = matches!(kind, "rule" | "interface" | "constant" | "integration" | "decision");
    if code && !name.chars().all(|c| c.is_alphanumeric() || c == '_') { bail!("Names of {kind}s can only have letters, numbers and _") }
    if h.reg.named(kind, name).is_some_and(|o| o.uuid != uuid) && (code || matches!(kind, "recordType" | "group" | "site" | "application" | "webApi")) { bail!("The name {name} is already used") }
    Ok(())
}

fn create(h: &PHost, j: &J) -> Result<String> {
    let s = |k: &str| j[k].as_str().unwrap_or("").trim();
    let (kind, name, desc) = (s("kind"), s("name"), s("description"));
    check_name(h, kind, name, "")?;
    if matches!(kind, "group") && !h.user.admin() { return deny(403, "Only administrators can create groups") }
    let app_id = s("app");
    if !app_id.is_empty() { need(h, app_id, Level::Editor)?; }
    if !s("parent").is_empty() { need(h, s("parent"), Level::Editor)?; }
    let expr = refs::to_stored(s("expression"), "", &*h.reg)?;
    let params: Vec<object::Param> = serde_json::from_value(j["params"].clone()).unwrap_or_default();
    let values: Vec<String> = match &j["value"] { J::Array(a) => a.iter().filter_map(|x| x.as_str().map(Into::into)).collect(), J::String(x) => vec![x.clone()], _ => vec![] };
    if matches!(kind, "site" | "webApi") && (s("url").is_empty() || !s("url").chars().all(|c| c.is_ascii_alphanumeric() || "-_/".contains(c))) { bail!("Give it a web address using letters, numbers and -") }
    if kind == "site" && h.reg.named_site(s("url")).is_some() { bail!("Another site already uses this address") }
    let (u, path, mut xml) = match kind {
        "processModel" => { let (u, x) = papillon_process::blank(name, desc, s("parent")); let p = format!("processModel/{u}.xml"); (u, p, x) }
        "recordType" => {
            let table: String = s("table").chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' }).collect();
            if table.is_empty() { bail!("Name the database table") }
            let (u, p, x) = lists::record_type(name, s("plural"), desc, &table);
            let mut f = j["fields"].clone();
            if f.as_array().is_none_or(|a| a.is_empty()) { f = json!([{ "name": "id", "label": "ID", "type": "Integer", "key": true }, { "name": "title", "label": "Title", "type": "Text" }]) }
            ids(&mut f);
            let first = f.as_array().and_then(|a| a.iter().find(|x| x["key"] != true)).map(|x| x["uuid"].as_str().unwrap_or("").to_string());
            let x = lists::update("recordType", &x, &json!({ "fields": f, "views": [{ "name": "\"Summary\"", "url": "summary", "ui": "" }] }))?;
            let x = match first { Some(t) => object::apply(&papillon_package::parse_object(&p, &x)?, &object::Change { fields: [("titleExpr".to_string(), format!("rv!record[#\"{}{u}/{t}\"]", store::FIELD))].into(), ..Default::default() })?, None => x };
            (u, p, x)
        }
        _ => new::object(&new::Spec { kind, name, description: desc, parent: s("parent"), expression: &expr, ty: s("type"), values: &values, params: &params, url: s("url"), method: if s("method").is_empty() { "GET" } else { s("method") } })?,
    };
    // Whoever creates something can manage it
    let o = papillon_package::parse_object(&path, &xml)?;
    if !h.user.admin() { if let Some(role) = o.data["roles"].as_object().and_then(|m| m.keys().find(|k| { let k = k.to_lowercase(); k.contains("admin") && !k.starts_with("deny") })) { xml = object::set_roles(&xml, &json!({ role: { "users": [h.user.username] } }))? } }
    let (o, _) = store::save_xml(&mut **h.c.borrow_mut(), &path, &xml, &h.user.username, None)?;
    if !app_id.is_empty() { h.c.borrow_mut().execute("insert into pp_member values ($1,$2) on conflict do nothing", &[&app_id, &u])?; }
    after(h, &o)?;
    Ok(u)
}
/// Gives new list items a UUID.
fn ids(l: &mut J) { for x in l.as_array_mut().into_iter().flatten() { if x["uuid"].as_str().is_none_or(|s| s.is_empty()) { x["uuid"] = json!(new::id()) } } }
/// Keeps tables in step with record types.
fn after(h: &PHost, o: &Object) -> Result<()> {
    if o.kind != "recordType" { return Ok(()) }
    let mut c = h.c.borrow_mut();
    let reg = store::Store::default().fresh(&mut c)?;
    if let Some(t) = reg.get(&o.uuid).and_then(|o| crate::records::Table::record(&reg, &o).ok()) { t.ensure(&mut **c)?; }
    Ok(())
}

fn save(h: &PHost, id: &str, j: &J) -> Result<i32> {
    let o = need(h, id, Level::Editor)?;
    if o.xml.is_empty() { bail!("Built-in groups are managed in the admin console") }
    let expect = j["version"].as_i64().context("Send the version you edited")? as i32;
    if !["change", "lists", "model", "roles"].iter().any(|k| j[*k].is_object()) { bail!("Nothing to save: send a change, lists, model or roles object") }
    let old = exprs(&o);
    let conv = |s: &str| -> Result<String> {
        let t = refs::to_stored(s, &old, &*h.reg)?;
        // Text the server can't read stays as it was rather than being saved broken
        if !t.trim().is_empty() { papillon_expr::parse(&t)?; }
        Ok(t)
    };
    let mut obj = o.object();
    let reparse = |x: String, obj: &mut Object| -> Result<()> { *obj = papillon_package::parse_object(&obj.path, &x)?; Ok(()) };
    if j["change"].is_object() {
        let mut c: object::Change = serde_json::from_value(j["change"].clone()).context("Couldn't read the changes")?;
        if let Some(n) = &c.name { check_name(h, &o.kind, n, &o.uuid)? }
        if let Some(e) = &mut c.expression { *e = conv(e)? }
        for (k, v) in c.fields.iter_mut() { if k.ends_with("Expr") { *v = conv(v)? } }
        let x = object::apply(&obj, &c)?;
        reparse(x, &mut obj)?;
        if o.kind == "processModel" && (c.name.is_some() || c.description.is_some()) && !j["model"].is_object() { let mut m = papillon_process::parse(&obj.xml)?; if let Some(n) = c.name { m.name = n } if let Some(d) = c.description { m.description = d } let x = papillon_process::write(&obj.xml, &m)?; reparse(x, &mut obj)? }
    }
    if j["lists"].is_object() {
        let mut l = j["lists"].clone();
        for k in ["fields", "relationships", "actions"] { ids(&mut l[k]); }
        l.as_object_mut().unwrap().retain(|_, v| !v.is_null());
        convert(&mut l, &conv)?;
        let x = lists::update(&o.kind, &obj.xml, &l)?;
        reparse(x, &mut obj)?;
    }
    if j["model"].is_object() {
        if o.kind != "processModel" { bail!("This isn't a process model") }
        let mut m: Model = serde_json::from_value(j["model"].clone()).context("Couldn't read the process")?;
        let before = { let mut s = String::new(); let mut x = (*o.model()?).clone(); let s2 = std::cell::RefCell::new(&mut s); convert_model(&mut x, &|e, _| { s2.borrow_mut().push_str(e); s2.borrow_mut().push('\n'); Ok(e.into()) })?; s };
        let had: std::collections::HashSet<&str> = before.lines().collect();
        convert_model(&mut m, &|s, w| {
            let t = refs::to_stored(s, &before, &*h.reg).map_err(|e| anyhow!("{w}: {e}"))?;
            // Mistakes that were already there don't block saving other changes
            if let Err(e) = papillon_expr::parse(&t) { if !had.contains(t.as_str()) && !before.contains(&t) { bail!("{w}: {e}") } }
            Ok(t)
        })?;
        if m.name.trim().is_empty() { bail!("Give it a name") }
        let x = papillon_process::write(&obj.xml, &m)?;
        reparse(x, &mut obj)?;
    }
    if let Some(mut r) = j["roles"].as_object().cloned() {
        if level_of(h, &o) < Level::Admin { return deny(403, "Only people with administrator rights on this object can change its security") }
        r.remove("public");
        let x = object::set_roles(&obj.xml, &J::Object(r))?;
        reparse(x, &mut obj)?;
    }
    if obj.uuid != o.uuid { bail!("The object's identity changed unexpectedly, so it wasn't saved") }
    let v = store::save(&mut **h.c.borrow_mut(), &obj, &h.user.username, Some(expect))?;
    after(h, &obj)?;
    Ok(v)
}
