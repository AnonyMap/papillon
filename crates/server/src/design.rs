//! The design workspace around the objects: applications, packages, tags and monitoring.
mod insights;
mod performance;
use crate::auth::{Level, User};
use crate::deploy;
use crate::host::PHost;
use crate::http::{deny, tx, Http, Req, Resp};
use crate::store::{self, Obj};
use crate::studio::{card, choice, create, level_of, need, refs_of, row_secured, unreferenced};
use crate::App;
use anyhow::{anyhow, bail, Result};
use papillon_package::{object, Object};
use serde_json::{json, Map, Value as J};
use std::collections::{BTreeMap, HashMap, HashSet};

type Time = chrono::DateTime<chrono::Utc>;

pub fn route(app: &'static App, r: &Req, u: &User, seg: &[&str]) -> Result<Resp> {
    let js = |j: J| Ok(Resp::json(j));
    match (r.method.as_str(), seg) {
        ("GET", ["starter", "check"]) => {
            if !u.admin() { return deny(403, "Only administrators can check lab progress") }
            js(json!(crate::course::check(&app.cfg, &mut app.pool.get()?)?))
        }
        ("POST", ["apps"]) => { let j = r.json()?; js(tx(app, u, |h| new_app(h, &j))?) }
        ("POST", ["documents"]) => {
            let f = |n: &str| r.parts.iter().find(|p| p.name == n).map(|p| String::from_utf8_lossy(&p.bytes).trim().to_string()).unwrap_or_default();
            let p = r.parts.iter().find(|p| p.name == "file" && !p.bytes.is_empty()).ok_or_else(|| anyhow!(Http(400, "Choose a file".into())))?;
            let full = p.file.clone().unwrap_or_default();
            let (base, ext) = full.rsplit(['/', '\\']).next().and_then(|n| n.rsplit_once('.')).unwrap_or(("file", "txt"));
            if ext.is_empty() || ext.len() > 10 || !ext.chars().all(|c| c.is_ascii_alphanumeric()) { bail!("The file's name needs an ordinary extension, such as .pdf") }
            let name = if f("name").is_empty() { base.to_string() } else { f("name") };
            js(json!({ "uuid": tx(app, u, |h| {
                let a = f("app"); choice(h, &a, Level::Editor, "Choose an application you can edit")?;
                let folder = f("parent"); if folder.is_empty() { bail!("Choose a folder to save it in") } choice(h, &folder, Level::Editor, "In Save In, choose a folder you can edit")?;
                let (id, path, xml) = papillon_package::new::object(&papillon_package::new::Spec { kind: "document", name: &name, description: &f("description"), parent: &folder, expression: "", ty: "", values: &[], params: &[], url: ext, method: "" })?;
                store::save_xml(&mut **h.c.borrow_mut(), &path, &xml, &u.username, None)?;
                let mut c = h.c.borrow_mut();
                crate::documents::insert(&app.cfg, &mut c, &id, &name, ext, Some(&folder), &p.bytes, &u.username)?;
                c.execute("insert into pp_member values ($1,$2)", &[&a, &id])?;
                store::audit(&mut **c, &u.username, "create", &id, "")?; Ok(id)
            })? }))
        }
        // Several objects as one package
        ("GET", ["export"]) => tx(app, u, |h| {
            let ids: Vec<String> = r.q("ids").unwrap_or_default().split(',').filter(|s| !s.is_empty()).map(String::from).collect();
            if ids.is_empty() { bail!("Choose something to export") }
            for i in &ids { need(h, i, Level::Viewer)?; }
            let name = if ids.len() == 1 { h.reg.get(&ids[0]).map_or("objects".into(), |o| o.name.clone()) } else { "objects".to_string() };
            let e = crate::studio::export(h, &ids, &[])?;
            Ok(Resp::bytes("application/zip", e.zip).file(&format!("{name}.zip")))
        }),
        ("GET", ["apps", a, "settings"]) => tx(app, u, |h| { need(h, a, Level::Viewer)?; js(settings(h, a)?) }),
        ("PUT", ["apps", a, "settings"]) => { let j = r.json()?; tx(app, u, |h| {
            need(h, a, Level::Editor)?;
            let mut s = settings(h, a)?;
            for k in ["usersGroup", "adminsGroup"] { if let Some(g) = j[k].as_str() { if !g.is_empty() && need(h, g, Level::Viewer)?.kind != "group" { bail!("Choose a group") } s[k] = json!(g) } }
            if let Some(d) = j["docs"].as_array() {
                if d.len() > 10 { bail!("An application can list up to ten documents and links") }
                for x in d { let l = x["url"].as_str().unwrap_or(""); if !(l.starts_with("https://") || l.starts_with("http://") || l.starts_with("/suite/")) { bail!("Links must start with https://") } }
                s["docs"] = d.iter().map(|x| json!({ "name": x["name"].as_str().unwrap_or(""), "url": x["url"] })).collect();
            }
            h.c.borrow_mut().execute("insert into pp_app_setting values ($1,$2) on conflict (app) do update set data=$2", &[a, &s])?; Ok(())
        })?; js(json!({ "ok": true })) }
        // A pipeline runs these with an API key and fails the build when "ok" is false
        ("POST", ["apps", a, "tests"]) => {
            let h = PHost::new(app, app.pool.get()?, u.clone())?;
            h.begin()?;
            if need(&h, a, Level::Viewer)?.kind != "application" { bail!("Choose an application") }
            let report = crate::ruletests::run(&h, a)?;
            if r.q("format").as_deref() == Some("junit") {
                return Ok(Resp::bytes("application/xml; charset=utf-8", crate::ruletests::junit(a, &report).into_bytes()))
            }
            js(report)
        }
        ("GET", ["apps", a, "explore"]) => tx(app, u, |h| { need(h, a, Level::Viewer)?; js(explore(h, a)?) }),
        ("GET", ["apps", a, "missing"]) => tx(app, u, |h| { need(h, a, Level::Viewer)?; js(missing(h, members(h, a)?)) }),
        ("GET", ["apps", a, "security"]) => tx(app, u, |h| {
            need(h, a, Level::Viewer)?;
            js(members(h, a)?.iter().filter_map(|i| h.reg.get(i)).filter(|o| level_of(h, o) >= Level::Viewer && o.data["roles"].as_object().is_some_and(|r| !r.is_empty())).map(|o| { let mut j = card(&o); j["roles"] = o.data["roles"].clone(); if let Some(r) = j["roles"].as_object_mut() { r.remove("public"); } j }).collect())
        }),
        ("POST", ["insights"]) => insights::route(app, u, r.json()?),
        ("GET", ["monitor", "processes"]) => {
            let a = r.q("app");
            let term = r.q("q").unwrap_or_default();
            let status = r.q("status").unwrap_or_default();
            if term.len() > 400 || !matches!(status.as_str(), "" | "active" | "held" | "paused" | "completed" | "cancelled") {
                return deny(400, "Invalid process filter");
            }
            tx(app, u, |h| {
                if let Some(a) = &a { need(h, a, Level::Viewer)?; }
                let objs = scope(h, a.as_deref())?;
                let models: Vec<_> = objs.iter().filter(|o| o.kind == "processModel").collect();
                let (rows, more) = activity(h, &models, term.trim(), &status, 1000)?;
                js(json!({"processes":rows, "more":more}))
            })
        }
        ("POST", ["monitor", "processes"]) => js(bulk(app, u, r.q("app").as_deref(), r.json()?)?),
        ("GET", ["monitor"]) => {
            let a = r.q("app");
            let Ok(page) = r.q("archivePage").unwrap_or_else(|| "0".into()).parse::<u32>() else { return deny(400, "Invalid archive page") };
            let search = r.q("archiveSearch").unwrap_or_default();
            if search.len() > 400 { return deny(400, "Search text too long") }
            tx(app, u, |h| {
                if let Some(a) = &a { need(h, a, Level::Viewer)?; }
                js(monitor(h, a.as_deref(), page, search.trim(), r.q("archiveOnly").as_deref() == Some("true"))?)
            })
        }
        ("GET", ["health"]) => { let (a, one) = (r.q("app"), r.q("object")); tx(app, u, |h| { for x in [a.as_ref(), one.as_ref()].into_iter().flatten() { need(h, x, Level::Viewer)?; } js(json!(health(h, a.as_deref(), one.as_deref())?)) }) }

        ("GET", ["packages"]) => { let a = r.q("app"); tx(app, u, |h| js(json!(packages(h, a.as_deref())?))) }
        ("POST", ["packages"]) => { let j = r.json()?; tx(app, u, |h| {
            let s = |k: &str| j[k].as_str().unwrap_or("").trim().to_string();
            need(h, &s("app"), Level::Editor)?;
            let id = uuid::Uuid::new_v4().to_string();
            named(h, &s("app"), &s("name"), "")?; ticket(&s("ticket"))?;
            h.c.borrow_mut().execute("insert into pp_package(id,app,name,description,ticket,release,created_by,updated_by) values ($1,$2,$3,$4,$5,$6,$7,$7)", &[&id, &s("app"), &s("name"), &s("description"), &s("ticket"), &s("release"), &u.username])?;
            select_settings(h, &id, &j)?;
            put(h, &id, &j)?;
            js(json!({ "id": id }))
        }) }
        ("PUT", ["packages", id]) => { let j = r.json()?; tx(app, u, |h| {
            let a = package(h, id, Level::Editor)?;
            select_settings(h, id, &j)?;
            let s = |k: &str| j[k].as_str().map(|x| x.trim().to_string());
            if let Some(n) = s("name") { named(h, &a, &n, id)? } if let Some(t) = s("ticket") { ticket(&t)? }
            h.c.borrow_mut().execute("update pp_package set name=coalesce($2,name), description=coalesce($3,description), ticket=coalesce($4,ticket), release=coalesce($5,release), updated_at=now(), updated_by=$6 where id=$1", &[id, &s("name"), &s("description"), &s("ticket"), &s("release"), &u.username])?; Ok(())
        })?; js(json!({ "ok": true })) }
        ("DELETE", ["packages", id]) => { tx(app, u, |h| { package(h, id, Level::Editor)?; h.c.borrow_mut().execute("delete from pp_package where id=$1", &[id])?; Ok(()) })?; js(json!({ "ok": true })) }
        ("POST", ["packages", id, "objects"]) => { let j = r.json()?; tx(app, u, |h| {
            package(h, id, Level::Editor)?; put(h, id, &j)?;
            h.c.borrow_mut().execute("update pp_package set updated_at=now(), updated_by=$2 where id=$1", &[id, &u.username])?; Ok(())
        })?; js(json!({ "ok": true })) }
        ("GET", ["packages", id, "missing"]) => tx(app, u, |h| { package(h, id, Level::Viewer)?; js(missing(h, inside(h, id)?)) }),
        ("GET", ["packages", id, "export"]) => tx(app, u, |h| {
            package(h, id, Level::Viewer)?;
            let row = h.c.borrow_mut().query_one("select name,console from pp_package where id=$1", &[id])?;
            let name: String = row.get(0);
            let selected: Vec<String> = row.get(1);
            if !selected.is_empty() && !u.admin() { return deny(403, "Only administrators can export admin console settings") }
            // Built here from what the person may see, so a package can't be used to read other objects
            let ids: Vec<String> = inside(h, id)?.into_iter().filter(|i| h.reg.get(i).is_some_and(|o| level_of(h, &o) >= Level::Viewer)).collect();
            if ids.is_empty() && selected.is_empty() { bail!("This package has no objects yet") }
            let e = crate::studio::export(h, &ids, &selected)?;
            store::audit(&mut **h.c.borrow_mut(), &u.username, "package-export", id, &name)?;
            Ok(Resp::bytes("application/zip", e.zip).file(&format!("{name}.zip")))
        }),

        ("GET", ["tags"]) => tx(app, u, |h| js(json!(h.c.borrow_mut().query("select t.id,t.name,t.color,t.description,t.system,count(o.uuid) filter (where not o.deleted) from pp_tag t left join pp_object_tag x on x.tag=t.id left join pp_object o on o.uuid=x.uuid group by 1 order by lower(t.name)", &[])?.iter().map(|r| json!({ "id": r.get::<_, String>(0), "name": r.get::<_, String>(1), "color": r.get::<_, String>(2), "description": r.get::<_, String>(3), "system": r.get::<_, bool>(4), "count": r.get::<_, i64>(5) })).collect::<Vec<_>>()))),
        ("POST", ["tags"]) | ("PUT", ["tags", _]) => { let j = r.json()?; let id = seg.get(1).map_or_else(|| uuid::Uuid::new_v4().to_string(), |s| s.to_string()); tx(app, u, |h| {
            let s = |k: &str| j[k].as_str().unwrap_or("").trim().to_string();
            let (n, c) = (s("name"), s("color"));
            if n.is_empty() || n.chars().count() > 40 { bail!("Give it a name of up to 40 characters") }
            if c.len() != 7 || !c.starts_with('#') || !c[1..].chars().all(|x| x.is_ascii_hexdigit()) { bail!("Choose a colour") }
            let mut d = h.c.borrow_mut();
            if d.query_opt("select 1 from pp_tag where lower(name)=lower($1) and id<>$2", &[&n, &id])?.is_some() { bail!("There is already a tag named {n}") }
            if seg.len() == 2 {
                let Some(t) = d.query_opt("select system, created_by from pp_tag where id=$1", &[&id])? else { return deny(404, "There is no such tag") };
                if t.get::<_, bool>(0) { bail!("Built-in tags can't be changed") }
                if !u.admin() && !t.get::<_, Option<String>>(1).is_some_and(|b| b.eq_ignore_ascii_case(&u.username)) { return deny(403, "Only whoever made this tag, or an administrator, can change it") }
                d.execute("update pp_tag set name=$2,color=$3,description=$4 where id=$1", &[&id, &n, &c, &s("description")])?;
            }
            else { d.execute("insert into pp_tag(id,name,color,description,created_by) values ($1,$2,$3,$4,$5)", &[&id, &n, &c, &s("description"), &u.username])?; }
            Ok(())
        })?; js(json!({ "id": id })) }
        ("DELETE", ["tags", id]) => { tx(app, u, |h| {
            // Other people's objects may carry it, so a tag in use is only removed by an administrator
            let used: i64 = h.c.borrow_mut().query_one("select count(*) from pp_object_tag where tag=$1", &[id])?.get(0);
            if used > 0 && !u.admin() { return deny(403, format!("{used} objects have this tag. Remove it from them first, or ask an administrator")) }
            let mine = h.c.borrow_mut().query_opt("select 1 from pp_tag where id=$1 and lower(created_by)=lower($2)", &[id, &u.username])?.is_some();
            if !u.admin() && !mine { return deny(403, "Only whoever made this tag, or an administrator, can delete it") }
            if h.c.borrow_mut().execute("delete from pp_tag where id=$1 and not system", &[id])? == 0 { bail!("Built-in tags can't be deleted") } Ok(())
        })?; js(json!({ "ok": true })) }
        ("POST", ["tags", id, "objects"]) => { let j = r.json()?; tx(app, u, |h| {
            if h.c.borrow_mut().query_opt("select 1 from pp_tag where id=$1", &[id])?.is_none() { return deny(404, "There is no such tag") }
            for o in j["uuids"].as_array().into_iter().flatten().filter_map(|x| x.as_str()) {
                need(h, o, Level::Editor)?;
                if j["remove"] == true { h.c.borrow_mut().execute("delete from pp_object_tag where tag=$1 and uuid=$2", &[id, &o])?; } else { h.c.borrow_mut().execute("insert into pp_object_tag values ($1,$2) on conflict do nothing", &[id, &o])?; }
            }
            Ok(())
        })?; js(json!({ "ok": true })) }
        _ => deny(404, "Not found"),
    }
}

pub fn members(h: &PHost, app: &str) -> Result<Vec<String>> { Ok(h.c.borrow_mut().query("select uuid from pp_member where app=$1 and uuid<>$1", &[&app])?.iter().map(|r| r.get(0)).collect()) }
pub(crate) fn settings(h: &PHost, app: &str) -> Result<J> { Ok(h.c.borrow_mut().query_opt("select data from pp_app_setting where app=$1", &[&app])?.map_or(json!({}), |r| r.get(0))) }

// ---- Applications ----

/// Keep valid configured prefixes verbatim. Imported applications may have no
/// usable prefix. Match the initials suggested in Designer in that case.
pub(crate) fn object_prefix(name: &str, prefix: &str) -> String {
    let configured: String = prefix.chars().filter(char::is_ascii_alphanumeric)
        .skip_while(char::is_ascii_digit).take(10).collect();
    if !configured.is_empty() { return configured }
    let mut initials = String::new();
    for word in name.split_whitespace() {
        if let Some(c) = word.chars().find(|c| c.is_ascii_alphabetic() || (!initials.is_empty() && c.is_ascii_digit())) {
            initials.push(c.to_ascii_uppercase());
            if initials.len() == 3 { break }
        }
    }
    if initials.is_empty() { "APP".into() } else { initials }
}

#[test]
fn usable_object_prefix() {
    for (name, prefix, expected) in [
        ("Parts & Tools", "", "PT"), ("3D Parts", "", "DP"), ("Studio 2 East", "", "S2E"),
        ("123 ✨", "", "APP"), ("Tools", "aB2", "aB2"), ("Tools", "8&Z-4", "Z4"),
    ] {
        assert_eq!(object_prefix(name, prefix), expected);
    }
}

/// Creates an application, and with `generate` the groups and folders that organise and secure it.
pub(crate) fn new_app(h: &PHost, j: &J) -> Result<J> {
    let s = |k: &str| j[k].as_str().unwrap_or("").trim();
    let (name, prefix) = (s("name"), s("prefix"));
    if prefix.chars().count() > 10 || !prefix.chars().all(|c| c.is_alphanumeric()) { bail!("A prefix has up to ten letters and numbers") }
    let id = create(h, &json!({ "kind": "application", "name": name, "description": s("description"), "url": prefix }))?;
    let mut made = vec![];
    if j["generate"] == true {
        let p = object_prefix(name, prefix);
        // Two applications can share a prefix, but two groups can't share a name
        let taken = |kind: &str, n: &str| h.reg.named(kind, n).is_some();
        let one = |kind: &str, what: &str, about: &str, parent: &str| -> Result<String> { create_in(h, &id, kind, &format!("{p} {what}"), about, parent) };
        if h.user.admin() {
            for w in ["Users", "Administrators"] { if taken("group", &format!("{p} {w}")) { bail!("There is already a group named {p} {w}. Choose another prefix, or don't generate groups") } }
            let us = one("group", "Users", &format!("People who use {name}"), "")?;
            let ad = one("group", "Administrators", &format!("People who build and look after {name}"), "")?;
            h.c.borrow_mut().execute("insert into pp_app_setting values ($1,$2) on conflict (app) do update set data=$2", &[&id, &json!({ "usersGroup": us, "adminsGroup": ad })])?;
            let x = h.c.borrow_mut().query_one("select path,xml from pp_object where uuid=$1", &[&id])?;
            let (path, xml): (String, String) = (x.get(0), x.get(1));
            let new = app_roles(h, &id, &path, &xml)?;
            h.c.borrow_mut().execute("delete from pp_object_version where uuid=$1", &[&id])?;
            store::save_xml(&mut **h.c.borrow_mut(), &path, &new, &h.user.username, None)?;
            made.extend([("group", "Users", us), ("group", "Administrators", ad)]);
        }
        for (k, w, d) in [("processModelFolder", "Process Models", "Holds process models"), ("rulesFolder", "Rules & Constants", "Holds rules, interfaces, constants, integrations and decisions"), ("communityKnowledgeCenter", "Knowledge Center", "Holds documents and their folders")] { made.push((k, w, one(k, w, d, match k { "rulesFolder" => "SYSTEM_RULES_ROOT", "communityKnowledgeCenter" => "SYSTEM_COMMUNITY_ROOT", _ => "" })?)) }
        let kc = made.last().map(|m| m.2.clone()).unwrap_or_default();
        for (w, d) in [("Artifacts", "Holds pictures and icons the application shows"), ("Application Documentation", "Holds documents about the application")] { made.push(("folder", w, one("folder", w, d, &kc)?)) }
    }
    store::audit(&mut **h.c.borrow_mut(), &h.user.username, "create", &id, "")?;
    Ok(json!({ "uuid": id, "made": made.iter().map(|(k, n, u)| json!({ "kind": k, "name": n, "uuid": u })).collect::<Vec<_>>() }))
}
/// An object of an application made in the same step, which the registry can't know yet.
fn create_in(h: &PHost, app: &str, kind: &str, name: &str, desc: &str, parent: &str) -> Result<String> {
    let (u, path, mut xml) = papillon_package::new::object(&papillon_package::new::Spec { kind, name, description: desc, parent, expression: "", ty: "", values: &[], params: &[], url: "", method: "" })?;
    if !h.user.admin() { xml = crate::studio::own(h, &papillon_package::parse_object(&path, &xml)?, &xml)? }
    if !matches!(kind, "group" | "groupType") && (parent.is_empty() || parent.starts_with("SYSTEM_")) { xml = app_roles(h, app, &path, &xml)? }
    store::save_xml(&mut **h.c.borrow_mut(), &path, &xml, &h.user.username, None)?;
    h.c.borrow_mut().execute("insert into pp_member values ($1,$2) on conflict do nothing", &[&app, &u])?;
    Ok(u)
}
/// Gives an object without a folder the application's own groups: administrators manage it, users see it.
pub fn app_roles(h: &PHost, app: &str, path: &str, xml: &str) -> Result<String> {
    let s = settings(h, app)?;
    let o = papillon_package::parse_object(path, xml)?;
    let Some(roles) = o.data["roles"].as_object() else { return Ok(xml.into()) };
    let mut out = Map::new();
    for (r, v) in roles {
        let n = r.to_lowercase();
        if n.starts_with("deny") || n == "explicit_nonmember" || n == "public" { continue }
        let g = if n.contains("admin") { &s["adminsGroup"] } else if n.contains("viewer") || n.contains("reader") || n == "initiator" { &s["usersGroup"] } else { continue };
        let Some(g) = g.as_str().filter(|g| !g.is_empty()) else { continue };
        let mut l: Vec<J> = v["groups"].as_array().cloned().unwrap_or_default();
        if !l.contains(&json!(g)) { l.push(json!(g)) }
        out.insert(r.clone(), json!({ "users": v["users"], "groups": l }));
    }
    if out.is_empty() { return Ok(xml.into()) }
    object::set_roles(xml, &J::Object(out))
}

/// The cards an application opens with, and what each one is connected to.
fn explore(h: &PHost, app: &str) -> Result<J> {
    let ids: HashSet<String> = members(h, app)?.into_iter().collect();
    let mut objs: Vec<Obj> = ids.iter().filter_map(|i| h.reg.get(i)).filter(|o| level_of(h, o) >= Level::Viewer).collect();
    objs.sort_by_key(|o| o.name.to_lowercase());
    let refs: HashMap<&str, Vec<String>> = objs.iter().map(|o| (o.uuid.as_str(), refs_of(o))).collect();
    let mut by: HashMap<&str, HashSet<&str>> = HashMap::new();
    for (o, l) in &refs { for r in l { if let Some((k, _)) = refs.get_key_value(r.as_str()) { by.entry(k).or_default().insert(o); } } }
    let runs = metrics(h, &objs)?;
    let tables = |o: &Obj| crate::records::Table::record(&h.reg, o).ok().map(|t| t.name);
    let mut cards = vec![];
    for o in &objs {
        let d = &o.data;
        let n = |k: &str| d[k].as_array().map_or(0, |a| a.len());
        let facts = match o.kind.as_str() {
            "site" => json!({ "url": d["urlStub"], "pages": n("pages") }),
            "recordType" => json!({ "fields": n("fields"), "relationships": n("relationships"), "views": n("views"), "actions": n("actions"), "table": tables(o) }),
            "processModel" => runs.get(o.uuid.as_str()).cloned().unwrap_or(json!({ "active": 0, "paused": 0, "completed": 0 })),
            "connectedSystem" => json!({ "baseUrl": h.secret(&o.uuid, "baseUrl").map_or(d["shared"]["baseUrl"].clone(), |v| json!(v)), "type": d["type"] }),
            "webApi" => json!({ "method": d["method"], "path": d["path"] }),
            _ => continue,
        };
        let mut near: Vec<&str> = refs[o.uuid.as_str()].iter().map(|s| s.as_str()).filter(|r| ids.contains(*r)).chain(by.get(o.uuid.as_str()).into_iter().flatten().copied()).collect();
        near.sort(); near.dedup();
        let mut j = card(o);
        j["facts"] = facts; j["related"] = json!(near.len());
        cards.push(j);
    }
    let groups: Vec<J> = objs.iter().filter(|o| o.kind == "group").map(card).collect();
    let course = h.user.admin() && h.reg.get(app).is_some_and(|o| o.name.eq_ignore_ascii_case("Wheel Desk")
        || o.name == "Kestrel Cycleworks" || o.data["prefix"].as_str().is_some_and(|p| p.eq_ignore_ascii_case("WD")));
    Ok(json!({ "course": course, "cards": cards, "groups": groups, "total": objs.len(), "settings": settings(h, app)?, "packages": packages(h, Some(app))? }))
}

/// Objects that `ids` need but don't include, with what needs each.
fn missing(h: &PHost, ids: Vec<String>) -> J {
    let have: HashSet<&str> = ids.iter().map(|s| s.as_str()).collect();
    let mut out: BTreeMap<String, (Option<Obj>, Vec<String>)> = BTreeMap::new();
    for o in ids.iter().filter_map(|i| h.reg.get(i)).filter(|o| o.kind != "application" && level_of(h, o) >= Level::Viewer) {
        let mut refs = refs_of(&o);
        refs.extend(o.parent.clone());
        for r in refs {
            if have.contains(r.as_str()) { continue }
            if let Some(x) = h.reg.get(&r) { if !x.xml.is_empty() && x.kind != "application" { out.entry(x.uuid.clone()).or_insert((Some(x.clone()), vec![])).1.push(o.name.clone()) } }
        }
        for r in deploy::missing(&o.object(), &|r| h.reg.get(r).is_some()) { out.entry(r).or_insert((None, vec![])).1.push(o.name.clone()) }
    }
    out.into_iter().map(|(u, (o, mut by))| { by.sort(); by.dedup(); let mut j = match &o { Some(o) if level_of(h, o) >= Level::Viewer => card(o), Some(_) => json!({ "uuid": u, "kind": "", "name": "An object you can't see", "hidden": true }), None => json!({ "uuid": u, "kind": "", "name": "Not in this environment", "absent": true }) }; j["neededBy"] = json!(by); j }).collect()
}

// ---- Packages ----

fn package(h: &PHost, id: &str, l: Level) -> Result<String> {
    let a: String = h.c.borrow_mut().query_opt("select app from pp_package where id=$1", &[&id])?.ok_or_else(|| anyhow!(Http(404, "This package doesn't exist".into())))?.get(0);
    need(h, &a, l)?; Ok(a)
}
fn select_settings(h: &PHost, id: &str, j: &J) -> Result<()> {
    let Some(list) = j.get("adminConsoleSettings") else { return Ok(()) };
    if !h.user.admin() { return deny(403, "Only administrators can select admin console settings") }
    let selected = deploy::settings::selection(list)?;
    h.c.borrow_mut().execute("update pp_package set console=$2 where id=$1", &[&id, &selected])?;
    Ok(())
}
fn inside(h: &PHost, id: &str) -> Result<Vec<String>> { Ok(h.c.borrow_mut().query("select uuid from pp_package_object where package=$1", &[&id])?.iter().map(|r| r.get(0)).collect()) }
fn named(h: &PHost, app: &str, name: &str, id: &str) -> Result<()> {
    if name.is_empty() || name.chars().count() > 120 { bail!("Give the package a name of up to 120 characters") }
    if h.c.borrow_mut().query_opt("select 1 from pp_package where app=$1 and lower(name)=lower($2) and id<>$3", &[&app, &name, &id])?.is_some() { bail!("This application already has a package named {name}") } Ok(())
}
fn ticket(t: &str) -> Result<()> { if !t.is_empty() && !t.starts_with("https://") && !t.starts_with("http://") { bail!("The ticket link must start with https://") } Ok(()) }
fn put(h: &PHost, id: &str, j: &J) -> Result<()> {
    for o in j["uuids"].as_array().into_iter().flatten().filter_map(|x| x.as_str()) {
        if j["remove"] == true { h.c.borrow_mut().execute("delete from pp_package_object where package=$1 and uuid=$2", &[&id, &o])?; continue }
        need(h, o, Level::Viewer)?;
        h.c.borrow_mut().execute("insert into pp_package_object(package,uuid,by) values ($1,$2,$3) on conflict do nothing", &[&id, &o, &h.user.username])?;
    }
    Ok(())
}
fn packages(h: &PHost, app: Option<&str>) -> Result<Vec<J>> {
    let rows = h.c.borrow_mut().query("select p.*, coalesce((select array_agg(o.uuid) from pp_package_object o join pp_object x on x.uuid=o.uuid and not x.deleted where o.package=p.id), '{}') as objs from pp_package p where $1::text is null or p.app=$1 order by p.updated_at desc", &[&app])?;
    Ok(rows.iter().filter_map(|r| {
        let a = h.reg.get(r.get("app")).filter(|a| level_of(h, a) >= Level::Viewer)?;
        let s = |k: &str| r.get::<_, String>(k);
        let mut row = json!({ "id": s("id"), "app": a.uuid, "appName": a.name, "name": s("name"), "description": s("description"), "ticket": s("ticket"), "release": s("release"), "createdAt": r.get::<_, Time>("created_at"), "createdBy": s("created_by"), "updatedAt": r.get::<_, Time>("updated_at"), "updatedBy": s("updated_by"), "objects": r.get::<_, Vec<String>>("objs") });
        let selected: Vec<String> = r.get("console");
        if !selected.is_empty() { row["adminConsoleSettings"] = json!(selected); }
        Some(row)
    }).collect())
}

// ---- Monitoring ----

fn scope(h: &PHost, app: Option<&str>) -> Result<Vec<Obj>> {
    let mut v: Vec<Obj> = match app { Some(a) => members(h, a)?.iter().filter_map(|i| h.reg.get(i)).collect(), None => h.reg.all().filter(|o| o.kind != "application").cloned().collect() };
    v.retain(|o| level_of(h, o) >= Level::Viewer); v.sort_by_key(|o| o.name.to_lowercase()); Ok(v)
}
/// How often each process model ran, and how it went.
fn metrics(h: &PHost, objs: &[Obj]) -> Result<HashMap<String, J>> {
    let ids: Vec<&str> = objs.iter().filter(|o| o.kind == "processModel").map(|o| o.uuid.as_str()).collect();
    Ok(h.c.borrow_mut().query("select model, count(*) filter (where status='active' and held_by='{}'), count(*) filter (where status='paused'), count(*) filter (where status='completed'), count(*) filter (where status='cancelled'), max(started_at), avg(extract(epoch from ended_at-started_at)) filter (where status='completed')::float8, count(*) filter (where held_by<>'{}') from pp_process where model=any($1) group by 1", &[&ids])?.iter()
        .map(|r| (r.get(0), json!({ "active": r.get::<_, i64>(1), "paused": r.get::<_, i64>(2), "completed": r.get::<_, i64>(3), "cancelled": r.get::<_, i64>(4), "last": r.get::<_, Time>(5), "seconds": r.get::<_, Option<f64>>(6), "held": r.get::<_,i64>(7) }))).collect())
}
fn activity(h: &PHost, pms: &[&Obj], term: &str, status: &str, limit: i64) -> Result<(Vec<J>, bool)> {
    let ids: Vec<&str> = pms.iter().map(|o| o.uuid.as_str()).collect();
    let name: HashMap<&str, &str> = pms.iter().map(|o| (o.uuid.as_str(), o.name.as_str())).collect();
    let managed: Vec<_> = ids.iter().copied().filter(|id| crate::proc::can_repair(h,id)).collect();
    let lower = term.to_lowercase();
    let matching: Vec<_> = pms.iter().filter(|o| !term.is_empty() && o.name.to_lowercase().contains(&lower)).map(|o| o.uuid.as_str()).collect();
    let mut rows = crate::proc::list_rows(&mut **h.c.borrow_mut(), "select id,model,name,status,initiator,started_at,ended_at,
        (select count(*) from pp_task t where t.process=p.id and t.status in ('assigned','accepted')),model_version,
        case when status='active' and state->'arrived' <> '{}'::jsonb then
            jsonb_build_array(state->'arrived',jsonb_path_query_array(state,'$.tokens[*].node')) end,held_by<>'{}',held_by<>array[id] and held_by<>'{}'
        from pp_process p where model=any($1)
        and ($2='' or $2='held' and held_by<>'{}' or status=$2 and ($2<>'active' or held_by='{}'))
        and ($3='' or id::text=$3 or model=any($4) or strpos(lower(initiator),lower($3))>0
            or (model=any($5) or lower(initiator)=lower($6)) and strpos(lower(name),lower($3))>0)
        order by (status='paused') desc, started_at desc,id desc limit $7",
        &[&ids,&status,&term,&matching,&managed,&h.user.username,&(limit+1)])?;
    let more = rows.len() > limit as usize;
    rows.truncate(limit as usize);
    let mut versions = HashMap::new();
    let runs: Vec<J> = rows.iter().map(|r| {
        let by: String = r.get(4);
        // Names can hold process data, so they follow the same rule as the process itself
        let model: String = r.get(1);
        let repair = crate::proc::can_repair(h,&model);
        let mine = repair || by.eq_ignore_ascii_case(&h.user.username);
        let stuck = if mine { r.get::<_,Option<J>>(9).and_then(|state| {
            let (arrived,live): (BTreeMap<i64,Vec<i64>>,Vec<i64>) = serde_json::from_value(state).ok()?;
            let version = r.get::<_,i32>(8);
            let graph = versions.entry((model.clone(),version)).or_insert_with(|| crate::proc::model(h,&model,version).ok());
            graph.as_ref()?.stuck_join(&arrived,&live)
        }) } else { None };
        json!({ "held":r.get::<_,bool>(10), "parentPaused":r.get::<_,bool>(11), "stuck":stuck, "id": r.get::<_, i64>(0), "model": model, "modelName": name.get(model.as_str()), "name": if mine { json!(r.get::<_, String>(2)) } else { J::Null }, "status": r.get::<_, String>(3), "by": by, "startedAt": r.get::<_, Time>(5), "endedAt": r.get::<_, Option<Time>>(6), "tasks": r.get::<_, i64>(7), "open": mine, "repair": repair, "version": r.get::<_, i32>(8), "latest": h.reg.get(&model).map(|o| o.version) })
    }).collect();
    Ok((runs, more))
}

// The selection is a snapshot. Never include a new match after confirmation.
// Each operation rereads permissions and state in its own transaction.
fn bulk(app: &App, u: &User, application: Option<&str>, body: J) -> Result<J> {
    let action = body["action"].as_str().unwrap_or("");
    if !matches!(action, "pause" | "resume" | "retry" | "cancel") {
        return deny(400, "Choose a process action");
    }
    let ids: Vec<i64> = serde_json::from_value(body["ids"].clone()).map_err(|_| anyhow!(Http(400,"Choose processes by ID".into())))?;
    let mut seen = HashSet::new();
    if ids.is_empty() || ids.len() > 1000 || ids.iter().any(|&id| id <= 0 || !seen.insert(id)) {
        return deny(400, "Choose 1 to 1,000 different processes");
    }
    // Claim the exact selection before the first commit. Each item then
    // locks its own answer, including when two nodes receive the same key.
    let mut results = vec![J::Null; ids.len()];
    let batch = if let Some(value) = body.get("key") {
        let Some(key) = value.as_str().filter(|k| !k.is_empty() && k.len() <= 64) else {
            return deny(400, "Invalid key");
        };
        let request = json!([application, action, ids]);
        Some(tx(app, u, |h| {
            let mut c = h.c.borrow_mut();
            if let Some(row) = c.query_opt("insert into pp_bulk(username,key,request) values ($1,$2,$3)
                on conflict do nothing returning id", &[&u.username,&key,&request])? {
                let batch: i64 = row.get(0);
                c.execute("insert into pp_bulk_item(batch,process) select $1,unnest($2::bigint[])", &[&batch,&ids])?;
                return Ok(batch)
            }
            let row = c.query_one("select id, request=$3 from pp_bulk where username=$1 and key=$2", &[&u.username,&key,&request])?;
            if !row.get::<_,bool>(1) { return deny(409, "This key was used for a different process action or selection") }
            let batch: i64 = row.get(0);
            let saved = c.query("select answer from unnest($2::bigint[]) with ordinality i(id,n)
                join pp_bulk_item on batch=$1 and process=i.id order by n", &[&batch,&ids])?;
            for (result, r) in results.iter_mut().zip(saved) { *result = r.get::<_,Option<J>>(0).unwrap_or_default(); }
            Ok(batch)
        })?)
    } else { None };
    // A process gets its ID before it starts its children. Resume or cancel
    // parents first, even when the newest child was selected first.
    let mut order: Vec<_> = ids.iter().copied().enumerate().collect();
    if matches!(action, "resume" | "cancel") { order.sort_by_key(|&(_, id)| id); }

    let replayed = results.iter().all(|r| !r.is_null());
    let end = std::time::Instant::now() + std::time::Duration::from_secs(30);
    for (index, id) in order {
        if !results[index].is_null() { continue }
        let apply = |h: &PHost| -> Result<&'static str> {
            // A step that is running holds its process. Skip it instead of waiting for it
            h.c.borrow_mut().batch_execute("set local lock_timeout='2s'")?;
            // A retry can itself change group membership before the next item.
            let Some(user) = crate::auth::load(&mut h.c.borrow_mut(), &u.username)?.filter(User::designer) else {
                return deny(403, "This account no longer has access to Monitor");
            };
            let current = h.scoped(h.reg.clone(), user);
            let h = &current;
            if let Some(a) = application {
                need(h, a, Level::Viewer)?;
                if !h.c.borrow_mut().query_opt("select p.model from pp_process p join pp_member m on m.uuid=p.model
                    where p.id=$1 and m.app=$2", &[&id,&a])?.is_some_and(|r| crate::proc::can_repair(h,r.get(0))) {
                    return deny(403, "Process unavailable in this application");
                }
            }
            crate::proc::control(h, id, action)?;
            if action == "retry" && h.c.borrow_mut().query_one("select status='paused' from pp_process where id=$1", &[&id])?.get::<_,bool>(0) {
                return Ok("Retried, still stopped on an error")
            }
            Ok(match action { "pause" => "Paused", "resume" => "Resumed", "cancel" => "Cancelled", _ => "Retried" })
        };
        let answer = |result: Result<&str>| match result {
            Ok(message) => json!({"id":id,"ok":true,"message":message}),
            Err(e) => {
                store::note_failure(&e);
                let message = if let Some(Http(_,reason)) = e.downcast_ref::<Http>() { reason.as_str() }
                    else if e.chain().any(|x| x.downcast_ref::<postgres::Error>().is_some_and(crate::db::locked)) { "Busy with a step. Try again in a moment" }
                    else { app.log.error(&format!("Process {id} {action}: {e:#}")); "Operation failed. Check the server log" };
                json!({"id":id,"ok":false,"message":message})
            }
        };
        let skipped = || json!({"id":id,"ok":false,"message":"Not tried, because this took too long. Apply it again to the rest"});
        results[index] = if let Some(batch) = batch {
            tx(app, u, |h| {
                let row = h.c.borrow_mut().query_one("select answer from pp_bulk_item where batch=$1 and process=$2 for update", &[&batch,&id])?;
                if let Some(saved) = row.get::<_,Option<J>>(0) { return Ok(saved) }
                // Even a SQL error must leave a durable refusal. Never commit
                // the step without its answer or the answer without the step.
                let item = if std::time::Instant::now() > end { skipped() } else {
                    h.c.borrow_mut().batch_execute("savepoint bulk_item")?;
                    let result = apply(h);
                    if result.is_err() { h.c.borrow_mut().batch_execute("rollback to savepoint bulk_item")?; }
                    answer(result)
                };
                h.c.borrow_mut().execute("update pp_bulk_item set answer=$3 where batch=$1 and process=$2", &[&batch,&id,&item])?;
                Ok(item)
            })?
        } else if std::time::Instant::now() > end { skipped() } else { answer(tx(app, u, apply)) };
    }
    let done = results.iter().filter(|r| r["ok"] == true).count();
    Ok(json!({"done":done,"refused":results.len()-done,"replayed":replayed,"results":results}))
}

fn monitor(h: &PHost, app: Option<&str>, page: u32, search: &str, archive_only: bool) -> Result<J> {
    let objs = scope(h, app)?;
    let pms: Vec<&Obj> = objs.iter().filter(|o| o.kind == "processModel").collect();
    let ids: Vec<&str> = pms.iter().map(|o| o.uuid.as_str()).collect();
    let name: HashMap<&str, &str> = pms.iter().map(|o| (o.uuid.as_str(), o.name.as_str())).collect();
    let managed: Vec<_> = ids.iter().copied().filter(|id| crate::proc::can_repair(h,id)).collect();
    let term = search.to_lowercase();
    let matching: Vec<_> = pms.iter().filter(|o| !term.is_empty() && o.name.to_lowercase().contains(&term)).map(|o| o.uuid.as_str()).collect();
    let mut archives: Vec<J> = h.c.borrow_mut().query("select id,model,coalesce(summary->>'name','Process '||id),ended_at,model_version
        from pp_process_archive where model=any($1) and (model=any($2) or lower(initiator)=lower($3))
          and ($4::text='' or model=any($5) or strpos(lower(coalesce(summary->>'name','Process '||id)),lower($4))>0 or id::text=$4)
        order by ended_at desc,id desc limit 301 offset $6", &[&ids,&managed,&h.user.username,&search,&matching,&(i64::from(page)*300)])?.iter().map(|r| {
        let model: &str = r.get(1);
        json!({"id":r.get::<_,i64>(0),"modelName":name.get(model),"name":r.get::<_,String>(2),
            "endedAt":r.get::<_,Time>(3),"version":r.get::<_,i32>(4)})
    }).collect();
    let more = archives.len() > 300;
    archives.truncate(300);
    if archive_only { return Ok(json!({"archives": archives, "archiveMore": more})) }
    let m = metrics(h, &objs)?;
    let (runs, process_more) = activity(h, &pms, "", "", 300)?;
    let models: Vec<J> = pms.iter().map(|o| { let mut j = card(o); j["runs"] = m.get(&o.uuid).cloned().unwrap_or(json!({ "active": 0, "paused": 0, "completed": 0, "cancelled": 0 })); j }).collect();
    let mut recs = vec![];
    for o in objs.iter().filter(|o| o.kind == "recordType") {
        let t = crate::records::Table::record(&h.reg, o).ok().map(|t| t.name);
        // Planner figures: exact counts of big tables would be slow
        let (n, size) = match &t { Some(t) => h.c.borrow_mut().query_opt("select coalesce(s.n_live_tup,0), pg_total_relation_size(c.oid) from pg_class c join pg_namespace n on n.oid=c.relnamespace and n.nspname='appdata' left join pg_stat_all_tables s on s.relid=c.oid where c.relname=$1", &[t])?.map_or((None, None), |r| (Some(r.get::<_, i64>(0)), Some(r.get::<_, i64>(1)))), None => (None, None) };
        let mut j = card(o); j["table"] = json!(t); j["rows"] = json!(n); j["bytes"] = json!(size); recs.push(j);
    }
    Ok(json!({ "archives": archives, "archiveMore": more, "processes": runs, "processMore":process_more, "models": models, "records": recs, "timings": crate::timings::report(&objs) }))
}
/// Design guidance: what would break, what is risky, and what is untidy.
pub(crate) fn health(h: &PHost, app: Option<&str>, one: Option<&str>) -> Result<J> {
    let objs = match one { Some(u) => h.reg.get(u).into_iter().collect(), None => scope(h, app)? };
    let tested: HashMap<String, i32> = h.c.borrow_mut().query("select uuid, case when jsonb_typeof(data->'cases')='array' then jsonb_array_length(data->'cases') else 0 end from pp_test", &[])?.iter().map(|r| (r.get(0), r.get(1))).collect();
    let unused: HashSet<String> = unreferenced(h).into_iter().collect();
    let mut out: Vec<J> = vec![];
    let mut add = |o: &Obj, level: &str, group: &str, text: String| { let mut j = card(o); j["level"] = json!(level); j["group"] = json!(group); j["text"] = json!(text); out.push(j) };
    // Check saved mappings again when either editor opens or saves, and in Monitor.
    let scope_ids: HashSet<_> = objs.iter().map(|o| o.uuid.as_str()).collect();
    for portal in h.reg.of("portal") {
        if level_of(h, &portal) < Level::Viewer { continue }
        for pg in portal.data["pages"].as_array().into_iter().flatten() {
            let Some(names) = pg["parameters"].as_array().filter(|a| !a.is_empty()) else { continue };
            let id = pg["target"].as_str().unwrap_or("");
            let face = h.reg.get(id).filter(|o| o.kind == "interface");
            let owner = if scope_ids.contains(portal.uuid.as_str()) { &portal }
                else if let Some(i) = face.as_ref().filter(|i| scope_ids.contains(id) && level_of(h, i) >= Level::Viewer) { i }
                else { continue };
            let reason = match face.as_ref() {
                Some(i) if level_of(h, i) < Level::Viewer => continue,
                Some(i) => match crate::portal::parameters(pg, i, &J::Null) { Ok(_) => continue, Err(e) => e.to_string() },
                None => "The page interface is missing".into(),
            };
            let params = names.iter().filter_map(J::as_str).collect::<Vec<_>>().join(", ");
            add(owner, "warning", "Portal URL parameters", format!("{} / {} ({params}). {reason}. Review the page settings", portal.name, pg["url"].as_str().unwrap_or("")));
        }
    }
    let (mut rules, mut cases) = (0, 0);
    // Each object's application prefixes, for the naming convention: PREFIX_Name for code, "PREFIX Name" for the rest
    let mut prefixes: HashMap<String, Vec<String>> = HashMap::new();
    for r in h.c.borrow_mut().query("select m.uuid, o.data->>'prefix' from pp_member m join pp_object o on o.uuid=m.app where m.uuid<>m.app and coalesce(o.data->>'prefix','')<>''", &[])?.iter() { prefixes.entry(r.get(0)).or_default().push(r.get(1)) }
    let covered = deploy::standins(&mut h.c.borrow_mut())?;
    let slow = performance::slow_rules(&h.reg);
    let guarded: Vec<Obj> = h.reg.of("recordType").into_iter().filter(|r| row_secured(&r.data) && level_of(h, r) >= Level::Viewer).collect();
    for o in &objs {
        if o.xml.is_empty() { continue }
        for m in deploy::gaps_with(std::slice::from_ref(&plain(o)), &covered) { add(o, "warning", "Not supported", format!("It {}", m.1)) }
        let lost = deploy::missing(&o.object(), &|r| h.reg.get(r).is_some());
        if !lost.is_empty() { add(o, "warning", "Missing objects", format!("It refers to {} object{} that {} in this environment", lost.len(), if lost.len() == 1 { "" } else { "s" }, if lost.len() == 1 { "isn't" } else { "aren't" })) }
        if let Some(r) = o.data["roles"].as_object().filter(|r| !r.is_empty()) {
            let admin = r.iter().filter(|(k, _)| { let k = k.to_lowercase(); k.contains("admin") && !k.starts_with("deny") });
            if !admin.clone().any(|(_, v)| v["inherit"] == true || ["users", "groups"].iter().any(|k| v[*k].as_array().is_some_and(|a| !a.is_empty()))) { add(o, "warning", "Security", "No group administers it, so only system administrators can change its security".into()) }
            if r.values().any(|v| v["users"].as_array().is_some_and(|a| !a.is_empty())) { add(o, "recommendation", "Security", "Its security names individual people. Groups are easier to look after".into()) }
        }
        if o.kind == "rule" { rules += 1; if tested.get(&o.uuid).copied().unwrap_or(0) > 0 { cases += 1 } else { add(o, "recommendation", "Tests", "It has no test cases".into()) } }
        if unused.contains(&o.uuid) && matches!(o.kind.as_str(), "rule" | "interface" | "constant" | "decision" | "integration" | "connectedSystem") { add(o, "recommendation", "Unreferenced", "Nothing uses it".into()) }
        for t in expression_findings(o, &h.reg, &slow) { add(o, t.0, t.1, t.2) }
        if !guarded.is_empty() && writes_records(o) {
            let refs = refs_of(o);
            let names: Vec<&str> = guarded.iter().filter(|r| refs.contains(&r.uuid)).map(|r| r.name.as_str()).collect();
            if !names.is_empty() {
                add(o, "warning", "Security", format!("It writes or deletes records and uses {}, whose row rules limit what people see, not what they change. Check here who may change a record, or people can change ones they can't see", names.join(", ")))
            }
        }
        if o.kind == "recordType" {
            if let Some(field) = crate::records::Table::record(&h.reg, o).ok().and_then(|t| t.moving_rule()) {
                add(o, "warning", "Security", format!("A row rule uses {field}, which is worked out while reading. That works for up to 100,000 records after filtering on stored fields. Larger lists are refused. Use a stored field and a date filter for a table that grows"))
            }
        }
        if o.description.trim().is_empty() && !matches!(o.kind.as_str(), "datatype" | "document") { add(o, "recommendation", "Descriptions", "It has no description".into()) }
        if let Some(t) = naming(o, prefixes.get(&o.uuid).map_or(&[][..], |v| &v[..])) { add(o, "recommendation", "Naming", t) }
    }
    Ok(json!({ "findings": out, "objects": objs.len(), "rules": rules, "rulesWithTests": cases, "unreferenced": objs.iter().filter(|o| unused.contains(&o.uuid)).map(|o| &o.uuid).collect::<Vec<_>>() }))
}
fn plain(o: &Obj) -> Object { o.object() }

/// The naming conventions most Appian teams follow: names start with the application's prefix, and constants are in capitals.
fn naming(o: &Obj, prefixes: &[String]) -> Option<String> {
    if matches!(o.kind.as_str(), "application" | "document" | "datatype") || prefixes.is_empty() { return None }
    let starts = |p: &str| o.name.len() > p.len() && o.name[..p.len()].eq_ignore_ascii_case(p) && matches!(o.name.as_bytes()[p.len()], b'_' | b' ' | b'-');
    if !prefixes.iter().any(|p| o.name.is_char_boundary(p.len()) && starts(p)) {
        let p = &prefixes[0];
        let example = if matches!(o.kind.as_str(), "rule" | "interface" | "constant" | "decision" | "integration" | "aiSkill") { format!("{p}_{}", o.name.replace(' ', "")) } else { format!("{p} {}", o.name) };
        return Some(format!("Its name doesn't start with the application prefix {p}, such as {example}"))
    }
    if o.kind == "constant" && o.name.chars().any(|c| c.is_lowercase()) {
        return Some(format!("Constants are usually named in capitals, such as {}", o.name.to_uppercase().replace(' ', "_")))
    }
    None
}

/// Whether an object writes or deletes records itself.
fn writes_records(o: &Obj) -> bool {
    match o.kind.as_str() {
        "rule" | "interface" => performance::writes(o.data["definition"].as_str().unwrap_or("")),
        "webApi" => performance::writes(o.data["expression"].as_str().unwrap_or("")),
        "processModel" => papillon_process::model::parse(&o.xml).is_ok_and(|m| m.nodes.iter().any(|n| {
            n.kind.starts_with("internal3.write_records_to_source") || n.kind.starts_with("internal3.delete_records_from_source")
                || n.params.iter().any(|p| performance::writes(&p.expr)) || n.outputs.iter().any(|x| performance::writes(&x.expr))
        })),
        _ => false,
    }
}

fn expression_findings(o: &Obj, reg: &store::Registry, slow: &HashSet<String>) -> Vec<(&'static str, &'static str, String)> {
    let mut out = vec![];
    let mut exprs: Vec<String> = vec![];
    match o.kind.as_str() {
        "rule" | "interface" => {
            let def = o.data["definition"].as_str().unwrap_or("");
            exprs.push(def.to_string());
            if let Ok(e) = papillon_expr::parse(def) {
                let mut used = HashSet::new();
                papillon_expr::lint::names(&e, "ri", &mut used);
                for p in o.data["params"].as_array().into_iter().flatten() {
                    let n = p["name"].as_str().unwrap_or("");
                    if !n.is_empty() && !used.contains(&n.to_lowercase()) { out.push(("recommendation", "Unused variables", format!("Its rule input {n} is never used"))) }
                }
            }
        }
        "recordType" => exprs.push(o.data["listExpr"].as_str().unwrap_or("").to_owned()),
        "report" => exprs.push(o.data["definition"].as_str().unwrap_or("").to_owned()),
        "processModel" => {
            if let Ok(m) = papillon_process::model::parse(&o.xml) {
                let xml = o.xml.to_lowercase();
                let read = |n: &str| { let k = format!("pv!{}", n.to_lowercase()); xml.match_indices(&k).any(|(i, _)| !xml[i + k.len()..].starts_with(|c: char| c.is_alphanumeric() || c == '_')) };
                for v in m.pvs.iter().filter(|v| !v.parameter && !read(&v.name)) { out.push(("recommendation", "Unused variables", format!("Its process variable {} is never used", v.name))) }
                for n in &m.nodes {
                    exprs.extend(n.params.iter().map(|p| p.expr.clone()).chain(n.outputs.iter().map(|x| x.expr.clone())));
                }
            }
        }
        _ => {}
    }
    for e in exprs.iter().filter(|e| !e.trim().is_empty()) {
        for f in performance::findings(e, reg, slow) {
            let (level, group) = if f.text.contains("never used") { ("recommendation", "Unused variables") } else { ("warning", "Performance") };
            if !out.iter().any(|x: &(&str, &str, String)| x.2 == f.text) { out.push((level, group, f.text)) }
        }
    }
    out
}
