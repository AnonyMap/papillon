//! Papillon Designer: browsing, editing and testing design objects.
mod plan;
mod generate;
mod preview;
use crate::auth::{Level, User};
use crate::deploy;
use crate::host::PHost;
use crate::http::{deny, tx, Http, Req, Resp};
use crate::store::{self, Obj};
use crate::App;
use anyhow::{anyhow, bail, Context, Result};
use papillon_expr::{eval, functions, refs, Ctx, Env, Value};
use papillon_package::{edit, lists, new, object, Object};
use papillon_process::Model;
use serde_json::{json, Value as J};

/// Keys that hold expressions inside an object's data.
const EXPR: &[&str] = &["definition", "expression", "expr", "listExpr", "titleExpr", "filterExpr", "ui", "visible", "context", "header", "$expr"];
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
    for a in &mut m.alerts { if a.kind == "expression" { go(&mut a.value, "process alerts")? } }
    for n in &mut m.nodes {
        let w = n.name.clone();
        for p in &mut n.params { go(&mut p.expr, &w)? }
        for o in &mut n.outputs { go(&mut o.expr, &w)?; go(&mut o.target, &w)? }
        for r in &mut n.rules { go(&mut r.expr, &w)? }
        for a in &mut n.assignees { if a.kind != "user" && a.kind != "group" { go(&mut a.value, &w)? } }
        if let Some(x) = &mut n.form { form(x, &w, &mut go)? }
        if let Some(x) = &mut n.sub { for o in x.inputs.iter_mut().chain(&mut x.outputs) { go(&mut o.expr, &w)? } }
        if let Some(x) = &mut n.multi { go(&mut x.expr, &w)?; go(&mut x.count, &w)? }
        go(&mut n.message_filter, &w)?;
        for timer in n.timers.iter_mut().chain(&mut n.exceptions) {
            go(&mut timer.absolute, &w)?;
            for (_, amount) in &mut timer.amounts { go(amount, &w)? }
        }
        if let Some(r) = &mut n.repeat {
            go(&mut r.value, &w)?;
            for (_, amount) in &mut r.amounts { go(amount, &w)? }
        }
        for escalation in &mut n.escalations {
            if let Some(m) = &mut escalation.send {
                go(&mut m.process_model, &w)?;
                go(&mut m.correlation, &w)?;
                go(&mut m.body, &w)?;
            }
            for (_, amount) in &mut escalation.amounts { go(amount, &w)? }
            for a in escalation.reassign.iter_mut().chain(&mut escalation.email) {
                if a.kind == "expression" { go(&mut a.value, &w)? }
            }
        }
        for c in &mut n.conditions { go(c, &w)? }
    }
    Ok(())
}
/// Every expression an object contains, stored form.
fn exprs(o: &Obj) -> String {
    let mut out = String::new();
    fn walk(j: &J, out: &mut String) { match j { J::Object(m) => for (k, v) in m { if let (true, J::String(s)) = (EXPR.contains(&k.as_str()), v) { out.push_str(s); out.push('\n') } else { walk(v, out) } }, J::Array(a) => a.iter().for_each(|x| walk(x, out)), _ => {} } }
    walk(&o.data, &mut out);
    if o.kind == "site" {
        for (k, v) in o.data["settings"].as_object().into_iter().flatten() {
            if k.ends_with("ColorExpr") || (k == "displayName" && o.data["settings"]["isStaticDisplayName"] == "false") {
                out.push_str(v.as_str().unwrap_or(""));
                out.push('\n');
            }
        }
    }
    out
}
pub fn need(h: &PHost, id: &str, l: Level) -> Result<Obj> {
    let o = h.reg.get(id).ok_or_else(|| anyhow!(Http(404, "This object doesn't exist".into())))?;
    let has = level_of(h, &o);
    if has < Level::Viewer { return deny(404, "This object doesn't exist") }
    if has < l { return deny(403, format!("You don't have permission to change {}", o.name)) }
    Ok(o)
}
/// Give the picker a useful error without distinguishing hidden objects from missing ones.
pub(crate) fn choice(h: &PHost, id: &str, level: Level, message: &str) -> Result<Obj> {
    match need(h, id, level) {
        Err(e) if matches!(e.downcast_ref::<Http>(), Some(Http(404, _))) => deny(404, message),
        result => result,
    }
}
/// Data types have no security of their own, so any designer may read them.
pub fn level_of(h: &PHost, o: &Obj) -> Level {
    let l = h.can(o);
    // Data types have no security of their own: designers who can edit an application can edit its data types
    if o.kind == "datatype" && l < Level::Editor && h.user.designer() {
        let apps: Vec<String> = h.c.borrow_mut().query("select app from pp_member where uuid=$1", &[&o.uuid]).map(|r| r.iter().map(|r| r.get(0)).collect()).unwrap_or_default();
        if apps.iter().any(|a| h.reg.get(a).is_some_and(|a| h.can(&a) >= Level::Editor)) { return Level::Editor }
    }
    if matches!(o.kind.as_str(), "datatype" | "group" | "groupType") { l.max(Level::Viewer) } else { l }
}
pub fn export(h: &PHost, ids: &[String], selected: &[String]) -> Result<deploy::Export> {
    // Data types always have Viewer. Don't borrow the connection again to check edit rights.
    deploy::export(&h.app.cfg, &mut h.c.borrow_mut(), &h.reg, ids, selected, |o| o.kind == "datatype" || level_of(h, o) >= Level::Viewer)
}
pub fn card(o: &Obj) -> J { json!({ "uuid": o.uuid, "kind": o.kind, "name": o.name, "description": o.description, "parent": o.parent, "version": o.version }) }

// Version access follows the current object, even if the old XML granted more rights.
fn version_security(detail: &mut J, current: &J, level: Level) {
    detail["level"] = json!(format!("{level:?}").to_lowercase());
    let Some(data) = detail["data"].as_object_mut() else { return };
    // The read-only Security dialog lists the current object's non-public roles.
    if !current["roles"].as_object().is_some_and(|m| m.keys().any(|k| k != "public")) {
        data.remove("roles");
    }
    if level < Level::Admin {
        data.remove("adminUsers");
        data.remove("adminGroups");
    }
}

#[test]
fn historical_security_uses_current_access() {
    let old = json!({"data":{"definition":"1","roles":{"viewer":{"users":["lee"]}},"adminUsers":["lee"]}});
    let mut hidden = old.clone();
    version_security(&mut hidden, &json!({}), Level::Viewer);
    assert_eq!(hidden["data"], json!({"definition":"1"}));
    let mut visible = old.clone();
    version_security(&mut visible, &json!({"roles":{"viewer":{}}}), Level::Viewer);
    assert_eq!(visible["data"]["roles"], old["data"]["roles"]);
    assert!(visible["data"]["adminUsers"].is_null());
}

fn detail(h: &PHost, o: &Obj) -> Result<J> {
    let show = |s: &str| Ok(refs::to_display(s, &*h.reg).unwrap_or_else(|_| s.into()));
    let mut j = card(o);
    let mut d = o.data.clone();
    convert(&mut d, &show)?;
    if o.kind == "site" {
        j["brandingErrors"] = json!(crate::ui::site_errors(h, o));
        let dynamic = d["settings"]["isStaticDisplayName"] == "false";
        for (k, v) in d["settings"].as_object_mut().into_iter().flatten() {
            if k.ends_with("ColorExpr") || (k == "displayName" && dynamic) { *v = json!(show(v.as_str().unwrap_or(""))?) }
        }
        if dynamic { d["displayName"] = d["settings"]["displayName"].clone(); }
    }
    if let Some(r) = d["roles"].as_object_mut() { r.remove("public"); }
    j["data"] = d;
    j["level"] = json!(format!("{:?}", level_of(h, o)).to_lowercase());
    if o.kind == "decision" { if let Some(mut t) = o.data["definition"].as_str().and_then(edit::decision) { convert(&mut t, &show)?; j["table"] = t } }
    if matches!(o.kind.as_str(), "connectedSystem" | "portal") {
        // Which environment values are set, never what a secret is
        for r in h.c.borrow_mut().query("select key, value from pp_override where uuid=$1", &[&o.uuid])? { j["environment"][r.get::<_, String>(0)] = r.get::<_, Option<String>>(1).map_or(json!({ "set": true }), |v| json!(v)) }
    }
    if o.kind == "processModel" {
        for job in h.c.borrow_mut().query("select payload->>'node',payload->>'runAs' from pp_job where kind='start' and payload->>'model'=$1", &[&o.uuid])? {
            j["scheduleUsers"][job.get::<_,String>(0)] = json!(job.get::<_,Option<String>>(1));
        }
        let mut m = (*o.model()?).clone(); convert_model(&mut m, &|s, _| show(s))?; j["model"] = serde_json::to_value(&m)?;
        if let Some(r) = h.c.borrow_mut().query_opt("select by_user, at, base from pp_draft where uuid=$1", &[&o.uuid])? { j["draft"] = json!({ "by": r.get::<_, String>(0), "at": r.get::<_, chrono::DateTime<chrono::Utc>>(1), "base": r.get::<_, i32>(2) }) }
    }
    Ok(j)
}

pub fn route(app: &'static App, r: &Req, u: &User, seg: &[&str]) -> Result<Resp> {
    let js = |j: J| Ok(Resp::json(j));
    match (r.method.as_str(), seg) {
        ("GET", ["plugins"]) => js(crate::components::list(&mut app.pool.get()?)?),
        ("GET", ["css-profiles"]) => js(crate::admin::profiles(&mut app.pool.get()?)?),
        ("GET", ["catalog"]) => js(json!({
            "functions": functions::names(), "components": eval::COMPONENTS, "builders": eval::BUILDERS.iter().map(|b| json!({ "name": b.0, "params": b.1 })).collect::<Vec<_>>(),
            "steps": (["core.0", "core.1", "core.4", "core.2", "core.3", "core.7", "internal.17", "internal.16", "internal.38", "internal3.write_records_to_source_23r3", "internal3.delete_records_from_source_23r4", "internal3.integration", "internal3.sendemail3", "appian.system.smart-services.start-process-2", "appian.system.smart-services.write-to-data-store", "internal.9", "internal.19", "papillon.receive-message", "papillon.send-message", "papillon.remove-group-members", "papillon.update-user-profile", "papillon.change-user-groups", "internal2.lockdocument", "internal2.unlockdocument", "internal2.setgroupattributes", "papillon.edit-document-properties", "papillon.create-knowledge-center", "papillon.generate-pdf", "papillon.generate-docx", "papillon.generate-text", "appian.system.smart-services.post-custom-event-to-feed-5", "appian.system.smart-services.post-comment-to-feed-2"].map(|k| json!({ "kind": k, "label": papillon_process::model::kind_label(k) }))),
            "types": ["Text", "EncryptedText", "Integer", "Decimal", "Boolean", "Date", "DateTime", "Time", "User", "Group", "Document", "Any Type"],
        })),
        ("GET", ["tables"]) => tx(app, u, |h| {
            if !can_map_tables(h)? {
                if r.q("optional").as_deref() == Some("true") { return js(J::Null) }
                return deny(403, "Only administrators can browse database tables")
            }
            let rows = h.c.borrow_mut().query("select table_name::text from information_schema.tables
                where table_schema='appdata' and table_type in ('BASE TABLE','VIEW') order by table_name", &[])?;
            js(json!(rows.iter().map(|r| r.get::<_, String>(0)).filter(|name| table_name(name)).collect::<Vec<_>>()))
        }),
        ("GET", ["tables", name]) => tx(app, u, |h| js(table_fields(h, name, false)?)),
        ("GET", ["objects"]) => tx(app, u, |h| {
            let app_id = r.q("app");
            let in_app: Option<std::collections::HashSet<String>> = match &app_id { Some(a) => Some(h.c.borrow_mut().query("select uuid from pp_member where app=$1", &[a])?.iter().map(|r| r.get(0)).collect()), None => None };
            let when: std::collections::HashMap<String, (chrono::DateTime<chrono::Utc>, String)> = h.c.borrow_mut().query("select uuid,updated_at,updated_by from pp_object where not deleted", &[])?.iter().map(|r| (r.get(0), (r.get(1), r.get(2)))).collect();
            let mut tags: std::collections::HashMap<String, Vec<String>> = Default::default();
            for r in h.c.borrow_mut().query("select uuid,tag from pp_object_tag", &[])? { tags.entry(r.get(0)).or_default().push(r.get(1)) }
            let mut v: Vec<(String, J)> = h.reg.all().filter(|o| in_app.as_ref().is_none_or(|s| s.contains(&o.uuid)) && level_of(h, o) >= Level::Viewer).map(|o| { let mut j = card(o); if let Some((a, b)) = when.get(&o.uuid) { j["updatedAt"] = json!(a); j["updatedBy"] = json!(b) } if let Some(t) = tags.get(&o.uuid) { j["tags"] = json!(t) } (o.name.to_lowercase(), j) }).collect();
            v.sort_by(|a, b| a.0.cmp(&b.0));
            js(json!(v.into_iter().map(|x| x.1).collect::<Vec<_>>()))
        }),
        ("POST", ["objects"]) => { let j = r.json()?; let v = tx(app, u, |h| { let o = create(h, &j)?; store::audit(&mut **h.c.borrow_mut(), &u.username, "create", &o, "")?; Ok(o) })?; js(json!({ "uuid": v })) }
        ("GET", ["objects", id]) => tx(app, u, |h| { let o = need(h, id, Level::Viewer)?; js(detail(h, &o)?) }),
        // Who else has this open, and the version saved now
        ("POST", ["objects", id, "presence"]) => { let j = r.json()?; tx(app, u, |h| {
            need(h, id, Level::Viewer)?;
            let mut c = h.c.borrow_mut();
            c.execute("delete from pp_presence where seen < now() - interval '2 minutes'", &[])?;
            if j["leaving"] == true { c.execute("delete from pp_presence where uuid=$1 and username=$2", &[id, &u.username])?; return js(json!({})) }
            c.execute("insert into pp_presence(uuid,username,editing) values ($1,$2,$3) on conflict (uuid,username) do update set editing=$3, seen=now()", &[id, &u.username, &(j["editing"] == true)])?;
            let others: Vec<J> = c.query("select p.username, coalesce(nullif(trim(u.first_name || ' ' || u.last_name),''), p.username), p.editing from pp_presence p left join pp_user u on lower(u.username)=lower(p.username) where p.uuid=$1 and p.username<>$2 and p.seen > now() - interval '60 seconds' order by 2", &[id, &u.username])?
                .iter().map(|r| json!({ "username": r.get::<_, String>(0), "name": r.get::<_, String>(1), "editing": r.get::<_, bool>(2) })).collect();
            let v = c.query_opt("select version, updated_by from pp_object where uuid=$1", &[id])?;
            js(json!({ "others": others, "version": v.as_ref().map(|r| r.get::<_, i32>(0)), "savedBy": v.as_ref().map(|r| r.get::<_, String>(1)) }))
        }) }
        ("PUT", ["objects", id]) => { let j = r.json()?; let v = tx(app, u, |h| {
            // Refresh after waiting for another node. Check permissions again
            // under the same writer lock as store::save.
            h.c.borrow_mut().execute("select pg_advisory_xact_lock(7271002)", &[])?;
            let reg = app.store.fresh(&mut h.c.borrow_mut())?;
            save(&h.scoped(reg, u.clone()), id, &j)
        })?;
        js(json!({ "version": v, "merged": j["version"].as_i64() != Some(i64::from(v)-1) })) }
        ("DELETE", ["objects", id]) => { tx(app, u, |h| {
            let o = need(h, id, Level::Admin)?;
            if o.data["system"] == true { bail!("Built-in groups can't be deleted") }
            let used = dependents(h, &o);
            if !used.is_empty() && r.q("force").is_none() { return deny(409, format!("{} is used by {}. Delete it anyway?", o.name, used.iter().take(5).map(|x| x.name.clone()).collect::<Vec<_>>().join(", "))) }
            // The deleted version lists its members as they were, so restoring it brings them all back
            let listed = if o.kind == "application" { list_members(h, &o, None)? } else { None };
            let mut c = h.c.borrow_mut();
            c.execute("select pg_advisory_xact_lock(7271002)", &[])?;
            if let Some(x) = listed { store::save(&mut **c, &x, &u.username, Some(o.version))?; }
            if o.kind == "document" && c.query_opt("select locked_by is not null from pp_document where id=$1 for update", &[id])?.is_some_and(|r| r.get::<_,bool>(0)) {
                return deny(409, "Unlock this document before deleting it")
            }
            c.execute("insert into pp_object_version(uuid,version,name,xml,by) select uuid,version,name,xml,updated_by from pp_object where uuid=$1 on conflict do nothing", &[id])?;
            c.execute("update pp_object set deleted=true, rev=nextval('pp_rev'), version=version+1 where uuid=$1", &[id])?;
            c.execute("delete from pp_job where kind='start' and payload->>'model'=$1", &[id])?;
            c.execute("delete from pp_member where uuid=$1 or app=$1", &[id])?;
            c.execute("delete from pp_draft where uuid=$1", &[id])?;
            store::audit(&mut **c, &u.username, "delete", id, &o.name)?;
            drop(c);
            // Without this record type, an entity can fall back to following another one
            if o.kind == "recordType" { check_stores(h)? }
            Ok(())
        })?; js(json!({ "ok": true })) }
        // Which AI service AI skills use. Never the key
        #[cfg(not(target_arch = "wasm32"))]
        ("GET", ["ai"]) => js(crate::ai::status(&app.cfg)),
        #[cfg(target_arch = "wasm32")]
        ("GET", ["ai"]) => js(json!({ "enabled": false, "sample": true })),
        ("POST", ["objects", id, "preview"]) => {
            if !u.designer() { return deny(403, "Only designers can add preview data") }
            let j = r.json()?;
            tx(app, u, |h| js(preview::apply(h, id, &j)?))
        }
        ("POST", ["objects", id, "generate"]) => {
            if !u.designer() { return deny(403, "Only designers can generate objects") }
            let j = r.json()?;
            tx(app, u, |h| js(generate::build(h, id, &j)?))
        }
        ("GET", ["plans", id]) => {
            if !u.designer() { return deny(403, "Only designers can plan additions") }
            tx(app, u, |h| js(plan::existing(h, id)?))
        }
        ("POST", ["plans", "build"] | ["plans", _, "build"]) => {
            if !u.designer() { return deny(403, "Only designers can build applications") }
            let target = if seg.len() == 3 { Some(seg[1]) } else { None };
            let p = r.json()?;
            tx(app, u, |h| js(plan::build(h, &p, target)?))
        }
        // Drafts an expression from a description, for the designer to read and keep or not. Never saved here
        #[cfg(not(target_arch = "wasm32"))]
        ("POST", ["ai", "draft"]) => {
            let j = r.json()?;
            if !u.designer() { return deny(403, "Only designers can draft expressions") }
            if !crate::ai::enabled(&app.cfg) { return deny(409, "AI is turned off. An administrator can set it up with the ai.* settings") }
            let planning = j["mode"] == "plan";
            let explain = j["mode"] == "explain";
            let want = if explain { "Explain it.".to_string() } else { j["prompt"].as_str().unwrap_or("").trim().to_string() };
            if want.is_empty() || want.chars().count() > 4000 { return deny(400, "Describe what you want in up to 4,000 characters") }
            let mut context = J::Null;
            if planning && j.get("app").is_some() {
                let Some(id) = j["app"].as_str() else { return deny(400, "Choose an application") };
                context = tx(app, u, |h| plan::existing(h, id))?;
            }
            let current = j["current"].as_str().unwrap_or("");
            if planning && current.len() > 100_000 { return deny(400, "Plan exceeds 100 KB") }
            if !planning && current.len() > 20000 { return deny(400, "The current expression is too long to send") }
            if explain && current.trim().is_empty() { return deny(400, "There is nothing to explain yet") }
            let (system, prompt) = if planning {
                let prompt = if current.is_empty() { want } else { format!("Current plan:\n{current}\nRevision request: {want}") };
                (plan::system(u.admin(), &context), prompt)
            } else {
                let kind = if j["kind"] == "interface" { "an interface (a!... components, laid out with a!localVariables where state is needed)" } else { "an expression" };
                // Names the designer can see, so the draft can use the application's own rules and records
                let names: Vec<String> = tx(app, u, |h| Ok(h.reg.all().filter(|o| matches!(o.kind.as_str(), "rule" | "interface" | "constant" | "recordType" | "integration") && level_of(h, o) >= Level::Viewer).take(300).map(|o| {
                    let p = match o.kind.as_str() { "recordType" => "recordType!", "constant" => "cons!", _ => "rule!" };
                    let extra = if o.kind == "recordType" { o.data["fields"].as_array().into_iter().flatten().filter_map(|f| f["name"].as_str()).take(40).collect::<Vec<_>>().join(", ") }
                        else { o.data["params"].as_array().into_iter().flatten().filter_map(|f| f["name"].as_str()).collect::<Vec<_>>().join(", ") };
                    format!("{p}{} ({extra})", o.name) }).collect()))?;
                let system = format!("You write expressions for Papillon, which runs Appian SAIL expressions: a! functions and components, rule!, cons!, recordType! references, local!, ri! and fv! variables. Write {kind}. Answer with the expression only: no explanation, no Markdown fences. Use only functions that exist in Appian. Never invent rules, constants or record types: use only these, if any fit:\n{}", names.join("\n"));
                let system = if explain { format!("You explain Papillon expressions, which are Appian SAIL expressions, to the designer who is working on one. In plain words and a few short paragraphs or a list: what it does, what each part is for, and anything that looks wrong or fragile (null handling, paging, performance, a save that can't work). Don't rewrite it. These are the objects the designer can see:\n{}", names.join("\n")) } else { system };
                let prompt = if explain { format!("The expression:\n{current}") } else if current.trim().is_empty() { want.clone() } else { format!("The current expression:\n{current}\n\nChange it: {want}") };
                (system, prompt)
            };
            // A picture or PDF of a paper form to build from
            let mut docs = vec![];
            let mut metadata = String::new();
            if let Some(id) = j["app"].as_str().filter(|_| planning) {
                metadata.push_str(&format!(", app {id}"));
            }
            if let (false, Some(name), Some(data)) = (explain, j["document"]["name"].as_str(), j["document"]["data"].as_str()) {
                use base64::Engine;
                let bytes = base64::engine::general_purpose::STANDARD.decode(data).map_err(|_| anyhow::anyhow!(crate::http::Http(400, "The file didn't arrive whole. Try again".into())))?;
                if bytes.len() > 8 << 20 { return deny(413, "Choose a file up to 8 MiB") }
                let ext = name.rsplit_once('.').map(|x| x.1.to_ascii_lowercase()).unwrap_or_default();
                let picture = matches!(ext.as_str(), "gif" | "webp" | "jpg" | "jpeg" | "png");
                if picture {
                    if let Some(reason) = crate::ai::oversized_picture(&app.cfg, bytes.len()) { return deny(413, reason) }
                }
                if planning && picture {
                    if !matches!(ext.as_str(),"png" | "jpg" | "jpeg") { return deny(400, "Choose a PNG or JPEG picture") }
                    if (ext == "png" && !bytes.starts_with(b"\x89PNG\r\n\x1a\n")) || (ext != "png" && !bytes.starts_with(&[0xff,0xd8,0xff])) {
                        return deny(400, "The picture does not match its PNG or JPEG extension")
                    }
                }
                // Only recognized extensions reach metering. Count original bytes before extracting text.
                if planning { metadata.push_str(&format!(", attachment {ext} {} bytes", bytes.len())); }
                match crate::ai::Doc::new(name, &ext, bytes) { Ok(d) => docs.push(d), Err(e) => return deny(400, e.to_string()) }
            }
            let prompt = if docs.is_empty() || planning { prompt } else { format!("{prompt}\n\nThe attached file shows a form or screen to build from: keep its fields, their order, labels and groupings, and use the right component for each.") };
            let mut ask = crate::ai::Ask { system, prompt, fields: vec![], max_tokens: if planning { 16384 } else { 4096 }, docs };
            let mut trimmed = false;
            if !context.is_null() {
                let header = "Existing application (read only): ";
                let footer = "\nAdditions request: ";
                let used = ask.prompt_chars() + header.len() + footer.len();
                let budget = app.cfg.int("ai.max-prompt-chars").saturating_sub(used as u64);
                let (summary, cut) = plan::prompt_summary(&context, budget as usize);
                trimmed = cut;
                if !summary.is_empty() { ask.prompt = format!("{header}{summary}{footer}{}", ask.prompt); }
            }
            // A file this service can't read is the person's to change, not the service's failure
            if planning || !ask.docs.is_empty() { if let Err(e) = crate::ai::check(&app.cfg, &ask) { return deny(400, e.to_string()) } }
            match crate::ai::metered_with_detail(app, &u.username, if planning { "Application plan" } else if explain { "Designer explanation" } else { "Designer draft" }, &ask, &metadata) {
                Err((title, m)) => deny(if title == "Too many AI requests" || title == "The AI service is busy" { 429 } else { 503 }, format!("{title}. {m}")),
                Ok(Err(e)) => deny(502, format!("The AI service couldn't answer: {e}")),
                Ok(Ok(a)) => {
                    if explain { return js(json!({ "explanation": a.text.trim(), "model": a.model, "inputTokens": a.input_tokens, "outputTokens": a.output_tokens })) }
                    let mut x = a.text.trim();
                    if let Some(rest) = x.strip_prefix("```") { x = rest.split_once('\n').map_or(rest, |(_, b)| b); x = x.trim_end().trim_end_matches("```").trim() }
                    if planning {
                        if a.truncated { return deny(502, "The provider stopped at the output token limit before completing the plan. Request a smaller plan or ask an administrator to check ai.max-tokens.") }
                        return match plan::draft(x, &j, current, &context) {
                            Ok((p, problems)) => js(json!({"plan":p,"problems":problems,"summaryTrimmed":trimmed,"model":a.model,"inputTokens":a.input_tokens,"outputTokens":a.output_tokens})),
                            Err(e) => deny(502, format!("Invalid application plan: {e}. Try a more specific description.")),
                        }
                    }
                    let error = papillon_expr::parse(x).err().map(|e| json!({ "message": e.message, "at": e.span }));
                    js(json!({ "expression": x, "error": error, "model": a.model, "inputTokens": a.input_tokens, "outputTokens": a.output_tokens }))
                }
            }
        }
        // Names, inputs and fields, for suggestions while typing
        ("GET", ["names"]) => tx(app, u, |h| js(json!(h.reg.all().filter(|o| matches!(o.kind.as_str(), "rule" | "interface" | "constant" | "decision" | "integration" | "recordType") && level_of(h, o) >= Level::Viewer).map(|o| { let mut j = json!({ "uuid": o.uuid, "kind": o.kind, "name": o.name, "description": o.description });
            if o.kind == "recordType" { j["fields"] = o.data["fields"].as_array().into_iter().flatten().map(|f| json!({ "name": f["name"], "type": records_short(&f["type"]) })).collect(); j["relationships"] = o.data["relationships"].as_array().into_iter().flatten().map(|r| json!({ "name": r["name"], "target": r["target"] })).collect(); j["filters"] = o.data["filters"].as_array().into_iter().flatten().map(|f| json!({ "name": f["name"], "label": f["label"] })).collect(); }
            else if o.kind == "constant" {
                j["type"] = o.data["type"].clone();
                if let Value::Obj(entity) = Value::from_json(&o.data["value"]) {
                    if entity.kind == "entity" && entity.id.split_once('@').and_then(|(_, ds)| h.reg.get(ds)).is_some_and(|ds| ds.kind == "dataStore" && h.can(&ds) >= Level::Viewer) {
                        if let Ok(t) = crate::records::Table::entity(&h.reg, &entity.id) {
                            j["entityFields"] = t.cols.iter().map(|f| json!({"name":f.name, "type":records_short(&json!(f.ty))})).collect();
                        }
                    }
                }
            }
            else { j["params"] = o.data["params"].as_array().into_iter().flatten().map(|p| json!({ "name": p["name"], "type": records_short(&p["type"]) })).collect() }
            j }).collect::<Vec<_>>()))),
        // Reads expressions without running them
        ("POST", ["parse"]) => { let j = r.json()?; tx(app, u, |h| js(j["expressions"].as_array().into_iter().flatten().take(2000).map(|x| { let x = x.as_str().unwrap_or(""); if x.trim().is_empty() { return J::Null }
            match papillon_expr::parse(x) { Err(e) => json!({ "message": e.message, "at": e.span }), Ok(_) => match refs::to_stored(x, "", &*h.reg) { Err(e) => json!({ "message": e.to_string() }), Ok(_) => J::Null } } }).collect())) }
        ("GET", ["unreferenced"]) => tx(app, u, |h| js(json!(unreferenced(h)))),
        ("GET", ["deleted"]) => tx(app, u, |h| {
            let rows = h.c.borrow_mut().query("select * from pp_object where deleted order by updated_at desc limit 500", &[])?;
            js(rows.iter().map(|r| (store::ObjInner::from_row(r), r)).filter(|(o, _)| h.can(o) >= Level::Admin).map(|(o, r)| { let mut j = card(&o); j["at"] = json!(r.get::<_, chrono::DateTime<chrono::Utc>>("updated_at")); j }).collect())
        }),
        ("POST", ["deleted", id]) => { let j = r.json()?; tx(app, u, |h| {
            let row = h.c.borrow_mut().query_opt("select * from pp_object where uuid=$1 and deleted", &[id])?;
            let Some(o) = row.map(|r| store::ObjInner::from_row(&r)).filter(|o| h.can(o) >= Level::Admin) else { return deny(404, "This object isn't among the deleted ones") };
            check_name(h, &o.kind, &o.name, &o.uuid)?;
            if o.kind == "site" && h.reg.named_site(o.data["urlStub"].as_str().unwrap_or("")).is_some() { bail!("Another site now uses this site's address") }
            let a = j["app"].as_str().unwrap_or("");
            if !a.is_empty() { need(h, a, Level::Editor)?; }
            // A portal that was online comes back online, which is for administrators to decide
            if o.kind == "portal" { portal_rules(h, None, &o.uuid, &o.data)? }
            store::save_as(&mut **h.c.borrow_mut(), &o.object(), &u.username, None, store::Publication::Restore)?;
            // Its tables are checked and made as on a save: what the store or type refers to may have changed since
            if MOVES_STORES.contains(&o.kind.as_str()) { check_stores(h)? }
            if o.kind == "dataStore" { publish(h, &o.object())? }
            keep_tables(h, None, &o.object())?;
            after(h, &o.object())?;
            let mut c = h.c.borrow_mut();
            if !a.is_empty() { c.execute("insert into pp_member values ($1,$2) on conflict do nothing", &[&a, &id])?; }
            store::audit(&mut **c, &u.username, "undelete", id, &o.name)
        })?; js(json!({ "ok": true })) }
        ("POST", ["objects", id, "duplicate"]) => { let j = r.json()?; let v = tx(app, u, |h| duplicate(h, id, &j))?; js(json!({ "uuid": v })) }
        ("GET", ["objects", id, "versions", v]) => tx(app, u, |h| {
            let (o, v) = (need(h, id, Level::Viewer)?, v.parse::<i32>().unwrap_or(0));
            let version = if v == o.version { o.clone() } else {
                let x: String = h.c.borrow_mut().query_opt("select xml from pp_object_version where uuid=$1 and version=$2", &[id, &v])?.context("That version isn't kept")?.get(0);
                store::ObjInner::of(papillon_package::parse_object(&o.path, &x)?, v)
            };
            let mut result = detail(h, &version)?;
            version_security(&mut result, &o.data, level_of(h, &o));
            js(result)
        }),
        ("GET", ["objects", id, "tests"]) => tx(app, u, |h| { need(h, id, Level::Viewer)?; js(h.c.borrow_mut().query_opt("select data from pp_test where uuid=$1", &[id])?.map_or(json!({ "cases": [] }), |r| r.get(0))) }),
        ("PUT", ["objects", id, "tests"]) => { let j = r.json()?; if !j["cases"].is_array() || r.body.len() > 2 << 20 { return deny(400, "Send the test cases as a list") } tx(app, u, |h| { need(h, id, Level::Editor)?; h.c.borrow_mut().execute("insert into pp_test(uuid,data) values ($1,$2) on conflict (uuid) do update set data=$2, imported=false", &[id, &j])?; Ok(()) })?; js(json!({ "ok": true })) }
        ("POST", ["objects", id, "run"]) => {
            // Runs the object as it is being edited. Database changes are undone; requests to other systems are not
            let j = r.json()?;
            let h = PHost::new(app, app.pool.get()?, u.clone())?;
            h.begin()?;
            let o = need(&h, id, Level::Viewer)?;
            if o.kind == "integration" && level_of(&h, &o) < Level::Editor { return deny(403, "Only people who can edit this integration can send test requests") }
            let o = if ["change", "lists", "table", "config"].iter().any(|k| j[*k].is_object()) { store::ObjInner::of(edited(&h, &o, &j)?, o.version) } else { o };
            let args = given(&h, &j["inputs"])?;
            let t = std::time::Instant::now();
            let v = if o.kind == "integration" { h.integration(&o, &args)? } else {
                let env = Env::root();
                for (k, v) in &args { env.set("ri", k, v.clone()) }
                Ctx::new(&h).run(o.data["definition"].as_str().or(o.data["expression"].as_str()).context("This object can't be run")?, &env)?
            };
            js(json!({ "value": v.to_plain_json(), "text": v.to_text(), "type": v.type_name(), "ms": t.elapsed().as_secs_f64() * 1000.0 }))
        }
        ("POST", ["objects", id, "start"]) => { let j = r.json()?; let n = tx(app, u, |h| {
            let o = need(h, id, Level::Editor)?;
            if o.kind != "processModel" { bail!("Only process models can be started") }
            let s = crate::proc::start(h, &o, &given(h, &j["inputs"])?, None)?;
            store::audit(&mut **h.c.borrow_mut(), &u.username, "debug-start", id, &format!("process {}", s.id))?;
            Ok(s.id)
        })?; js(json!({ "id": n })) }
        ("DELETE", ["archive", id]) => tx(app, u, |h| {
            if !u.admin() { return deny(403, "Only administrators can delete archived processes") }
            let id = id.parse::<i64>()?;
            let mut c = h.c.borrow_mut();
            if c.execute("delete from pp_process_archive where id=$1", &[&id])? == 0 {
                return deny(404, "No such archived process")
            }
            store::audit(&mut **c, &u.username, "archive-delete", &id.to_string(), "Deleted in Monitor")?;
            js(json!({}))
        }),
        ("GET", ["archive", id]) => tx(app, u, |h| {
            let row = h.c.borrow_mut().query_opt("select model,initiator,summary from pp_process_archive where id=$1", &[&id.parse::<i64>()?])?;
            let Some(r) = row.filter(|r| crate::proc::can_repair(h,r.get(0)) || r.get::<_,&str>(1).eq_ignore_ascii_case(&u.username))
                else { return deny(404, "No such archived process") };
            js(papillon_expr::encrypted::masked(r.get(2)))
        }),
        ("GET", ["process", id]) => tx(app, u, |h| js(crate::proc::details(h, id.parse().unwrap_or(0))?)),
        // A process model's draft: saved, checked, but not what processes start from until it's published
        ("GET", ["objects", id, "draft"]) => tx(app, u, |h| {
            let o = need(h, id, Level::Viewer)?;
            let r = h.c.borrow_mut().query_opt("select model, by_user, at, base from pp_draft where uuid=$1", &[&o.uuid])?;
            match r { Some(r) => js(json!({ "model": r.get::<_, J>(0), "by": r.get::<_, String>(1), "at": r.get::<_, chrono::DateTime<chrono::Utc>>(2), "base": r.get::<_, i32>(3) })), None => deny(404, "There is no draft") }
        }),
        ("PUT", ["objects", id, "draft"]) => { let j = r.json()?; tx(app, u, |h| {
            let o = need(h, id, Level::Editor)?;
            if o.kind != "processModel" { bail!("Only process models have drafts") }
            if !j["model"].is_object() { bail!("Send the model") }
            // The same checks as publishing, so a draft can always be published later
            edited(h, &o, &json!({ "model": j["model"] }))?;
            let mut c = h.c.borrow_mut();
            c.execute("select pg_advisory_xact_lock(7271002)", &[])?;
            // `draft` is when the draft being edited was saved, or null when the editing began from the published model
            if j.get("draft").is_some() {
                if let Some(r) = c.query_opt("select by_user, at from pp_draft where uuid=$1", &[&o.uuid])? {
                    if !same_draft(&j["draft"], r.get(1)) { return deny(409, format!("{} saved another draft of this model meanwhile. Copy your edits, then reload to see it", r.get::<_, String>(0))) }
                }
            }
            // The version these edits began from, so a newer one published meanwhile is pointed out before this replaces it
            let base = j["base"].as_i64().and_then(|v| i32::try_from(v).ok()).filter(|v| (1..=o.version).contains(v)).unwrap_or(o.version);
            let r = c.query_one("insert into pp_draft (uuid, model, base, by_user) values ($1, $2, $3, $4) on conflict (uuid) do update set model=$2, base=$3, by_user=$4, at=clock_timestamp() returning at", &[&o.uuid, &j["model"], &base, &h.user.username])?;
            js(json!({ "saved": true, "at": r.get::<_, chrono::DateTime<chrono::Utc>>(0), "base": base }))
        }) }
        ("DELETE", ["objects", id, "draft"]) => tx(app, u, |h| { 
            let o = need(h, id, Level::Editor)?;
            let mut c = h.c.borrow_mut();
            c.execute("select pg_advisory_xact_lock(7271002)", &[])?;
            // The draft on the screen, not one that someone else saved since
            if let (Some(seen), Some(r)) = (r.q("draft"), c.query_opt("select by_user, at from pp_draft where uuid=$1", &[&o.uuid])?) {
                if !same_draft(&json!(seen), r.get(1)) { return deny(409, format!("{} saved another draft of this model meanwhile. Reload to see it", r.get::<_, String>(0))) }
            }
            c.execute("delete from pp_draft where uuid=$1", &[&o.uuid])?;
            js(json!({ "deleted": true }))
        }),
        ("GET", ["objects", id, "xml"]) => tx(app, u, |h| { let o = need(h, id, Level::Viewer)?; Ok(Resp::text(o.xml.clone())) }),
        ("GET", ["objects", id, "versions"]) => tx(app, u, |h| { need(h, id, Level::Viewer)?; js(json!(h.c.borrow_mut().query("select version,at,by from pp_object_version where uuid=$1 order by version desc limit 100", &[id])?.iter().map(|r| json!({ "version": r.get::<_, i32>(0), "at": r.get::<_, chrono::DateTime<chrono::Utc>>(1), "by": r.get::<_, String>(2) })).collect::<Vec<_>>())) }),
        ("POST", ["objects", id, "restore"]) => { let v = r.json()?["version"].as_i64().unwrap_or(0) as i32; let n = tx(app, u, |h| {
            let o = need(h, id, Level::Editor)?;
            let x: String = h.c.borrow_mut().query_opt("select xml from pp_object_version where uuid=$1 and version=$2", &[id, &v])?.context("That version isn't kept")?.get(0);
            let old = papillon_package::parse_object(&o.path, &x)?;
            // Restoring is saving: an old version can't bring back security or a folder the person couldn't set now
            if o.kind == "portal" { portal_rules(h, Some(&o), id, &old.data)? }
            if o.kind == "portal" && !h.user.admin() && (old.data["captchaSite"] != o.data["captchaSite"] || old.data["uploads"] != o.data["uploads"]) {
                return deny(403, "That version has different visitor uploads or hCaptcha settings. Only administrators can restore it")
            }
            let secured = o.kind == "recordType" && (old.data["rowSecurity"] != o.data["rowSecurity"] || old.data["recordSecurity"] != o.data["recordSecurity"] || old.data["fieldSecurity"] != o.data["fieldSecurity"]
                || (o.data["fieldSecurity"].as_object().is_some_and(|m| !m.is_empty()) && (old.data["fields"] != o.data["fields"] || old.data["relationships"] != o.data["relationships"] || old.data["source"] != o.data["source"] || old.data["entity"] != o.data["entity"])));
            if secured && level_of(h, &o) < Level::Admin { return deny(403, "That version has different record or field security, or changes fields of a record type with field security. Only people with administrator rights on it can restore it") }
            if o.kind == "processModel" && old.data["cleanup"] != o.data["cleanup"] && level_of(h, &o) < Level::Admin {
                return deny(403, "Only model administrators can restore a different retention setting")
            }
            if level_of(h, &o) < Level::Admin && (old.data["roles"] != o.data["roles"] || old.parent != o.parent) { return deny(403, "That version has different security or folder. Only people with administrator rights on this object can restore it") }
            if o.kind == "document" && (old.name != o.name || old.parent != o.parent)
                && h.c.borrow_mut().query_opt("select 1 from pp_document where id=$1 and locked_by is not null for update", &[id])?.is_some() {
                return deny(409, "Unlock this document before renaming or moving it")
            }
            // Record the change against the same version whose permissions we checked.
            let made = papillon_package::parse_object(&o.path, &x).context("The result wouldn't be a valid object")?;
            let n = store::save_as(&mut **h.c.borrow_mut(), &made, &u.username, Some(o.version), store::Publication::Restore)?;
            if MOVES_STORES.contains(&made.kind.as_str()) { check_stores(h)? }
            if made.kind == "dataStore" { publish(h, &made)? }
            if made.kind == "document" { sync_document(h, &made.uuid, &made.name, made.parent.as_deref())? }
            keep_tables(h, Some(&o.data), &made)?;
            after(h, &made)?;
            audit_security(h, &o, &made, n)?;
            if o.kind == "connectedSystem" {
                // A stored password must not follow the address to another server
                let host = |u: &J| u["shared"]["baseUrl"].as_str().unwrap_or("").split('/').take(3).collect::<Vec<_>>().join("/").to_lowercase();
                if host(&o.data) != host(&made.data) { let key = h.app.cfg.get("secret.key"); for k in ["password", "apiKeyValue", "clientSecret"] { store::set_override(&mut **h.c.borrow_mut(), key, id, k, None)? } }
            }
            Ok(n)
        })?; js(json!({ "version": n })) }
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
            for (k, v) in given(&h, &j["inputs"])? { env.set("ri", &k, v) }
            let t = std::time::Instant::now();
            let v = ctx.run(&src, &env)?;
            js(json!({ "value": v.to_plain_json(), "text": v.to_text(), "type": v.type_name(), "ms": t.elapsed().as_secs_f64() * 1000.0 }))
        }
        ("POST", ["stored"]) => { let j = r.json()?; tx(app, u, |h| js(json!({ "expression": refs::to_stored(j["expression"].as_str().unwrap_or(""), "", &*h.reg)? }))) }
        ("POST", ["import"]) => {
            if !u.admin() { return deny(403, "Only administrators can import packages") }
            let f = |n: &str| r.parts.iter().find(|p| p.name == n && !p.bytes.is_empty());
            let p = f("package").context("Choose a package file")?;
            let custom = f("customization").map(|c| String::from_utf8(c.bytes.to_vec())).transpose().ok().context("The customization file isn't UTF-8 text. Save it as UTF-8 and try again")?;
            let go = r.q("go").is_some();
            let id = deploy::begin(app, if go { "import" } else { "inspection" }, p.file.as_deref().unwrap_or("Package"), &u.username, p.bytes.to_vec(), custom, vec![])?;
            js(json!({ "id": id }))
        }
        ("GET", ["deployment", id]) => {
            if !u.admin() { return deny(403, "Only administrators can see deployments") }
            let d = app.pool.get()?.query_opt("select status,summary,log,case when status='PENDING_REVIEW' then artifact end from pp_deployment where id=$1", &[id])?.context("No such deployment")?;
            let status: String = d.get(0);
            let mut summary: J = d.get(1);
            if status == "PENDING_REVIEW" { if let Some(bytes) = d.get::<_, Option<&[u8]>>(3) { deploy::pending_settings(app, bytes, &mut summary) } }
            js(json!({ "status": status, "summary": summary, "log": d.get::<_, String>(2) }))
        }
        ("GET", ["export", id]) => tx(app, u, |h| { let o = need(h, id, Level::Viewer)?; let e = export(h, std::slice::from_ref(&o.uuid), &[])?; Ok(Resp::bytes("application/zip", e.zip).file(&format!("{}.zip", o.name))) }),
        ("POST", ["apps", a, "members"]) => { let j = r.json()?; tx(app, u, |h| { need(h, a, Level::Editor)?; let m = j["uuid"].as_str().unwrap_or(""); let mo = need(h, m, Level::Viewer)?;
            // Rights on a data type come from the applications it's in, so adding one to yours needs them already
            if mo.kind == "datatype" && j["remove"] != true && level_of(h, &mo) < Level::Editor { return deny(403, "You need editor rights on a data type to add it to an application") } if j["remove"] == true {
                // Its definition may list the object too, and would add it back on the next save
                let ao = need(h, a, Level::Editor)?;
                if ao.data["objects"].as_array().is_some_and(|l| l.iter().any(|x| x["uuid"] == m)) { if let Some(x) = list_members(h, &ao, Some(m))? { store::save(&mut **h.c.borrow_mut(), &x, &u.username, Some(ao.version))?; } }
                h.c.borrow_mut().execute("delete from pp_member where app=$1 and uuid=$2", &[a, &m])?; } else { h.c.borrow_mut().execute("insert into pp_member values ($1,$2) on conflict do nothing", &[a, &m])?; } Ok(()) })?; js(json!({ "ok": true })) }
        _ => crate::design::route(app, r, u, seg),
    }
}

fn records_short(t: &J) -> String { let t = t.as_str().unwrap_or(""); let list = t.ends_with("?list"); let n = crate::records::short(t); let n = match n { "string" => "Text", "int" => "Integer", "double" => "Decimal", "boolean" => "Boolean", "date" => "Date", "dateTime" | "Datetime" => "DateTime", "time" => "Time", "Variant" | "" => "Any Type", n => n }; if list { format!("{n} list") } else { n.into() } }
/// Test inputs: each value is an expression, cast to the input's type.
pub(crate) fn given(h: &PHost, j: &J) -> Result<papillon_expr::value::Fields> {
    let ctx = Ctx::new(h);
    j.as_object().into_iter().flatten().map(|(k, v)| {
        let x = v["expr"].as_str().unwrap_or("");
        let x = if x.trim().is_empty() { Value::Null } else { ctx.run(&refs::to_stored(x, "", &*h.reg)?, &Env::root()).map_err(|e| anyhow!("Input {k}: {e}"))? };
        let ty = v["type"].as_str().unwrap_or("Any Type");
        Ok((k.clone(), x.coerce(if Value::encrypted_type(ty) { ty } else { crate::records::short(ty) })?))
    }).collect()
}

/// Copies the last saved version under a new name, with new UUIDs for it and everything it defines.
fn duplicate(h: &PHost, id: &str, j: &J) -> Result<String> {
    let o = need(h, id, Level::Viewer)?;
    let s = |k: &str| j[k].as_str().unwrap_or("").trim();
    let (name, app) = (s("name"), s("app"));
    if !matches!(o.kind.as_str(), "rule" | "interface" | "constant" | "decision" | "integration" | "connectedSystem" | "recordType" | "processModel" | "site" | "webApi" | "report") { bail!("This type of object can't be duplicated yet") }
    // The copy belongs to whoever makes it, who could then take its row security off
    if o.kind == "recordType" && row_secured(&o.data) && level_of(h, &o) < Level::Admin { return deny(403, "This record type limits who sees which rows, so only its administrators can duplicate it") }
    check_name(h, &o.kind, name, "")?;
    if !app.is_empty() { need(h, app, Level::Editor)?; }
    if let Some(p) = &o.parent { if h.reg.get(p).is_some() { need(h, p, Level::Editor)?; } }
    let mut old = vec![o.uuid.clone()];
    if !o.pkg_version.is_empty() { old.push(o.pkg_version.clone()) }
    for k in ["fields", "relationships", "actions", "pages"] { old.extend(o.data[k].as_array().into_iter().flatten().filter_map(|x| x["uuid"].as_str()).filter(|u| !u.is_empty()).map(String::from)) }
    if o.kind == "processModel" { old.extend(o.model()?.nodes.iter().map(|n| n.uuid.clone()).filter(|u| !u.is_empty())) }
    old.sort(); old.dedup();
    // Longest first, so one id that starts with another isn't cut in half
    old.sort_by_key(|u| std::cmp::Reverse(u.len()));
    let mut x = o.xml.clone();
    let mut uuid = String::new();
    for u in old { let n = new::id(); x = x.replace(&u, &n); if u == o.uuid { uuid = n } }
    let path = o.path.replace(&o.uuid, &uuid);
    let path = if path == o.path { format!("{}/{uuid}.xml", o.path.split('/').next().unwrap_or("content")) } else { path };
    let copy = papillon_package::parse_object(&path, &x)?;
    let mut c = object::Change { name: Some(name.into()), ..Default::default() };
    if j["description"].is_string() { c.description = Some(s("description").into()) }
    if matches!(o.kind.as_str(), "site" | "webApi") {
        let u = s("url");
        if u.is_empty() || !u.chars().all(|c| c.is_ascii_alphanumeric() || "-_/".contains(c)) { bail!("Give the copy its own web address, using letters, numbers and -") }
        if o.kind == "site" && h.reg.named_site(u).is_some() { bail!("Another site already uses this address. Choose another web address") }
        c.fields.insert(if o.kind == "site" { "urlStub" } else { "urlAlias" }.into(), u.into());
    }
    // Reports open by their address, so a copy needs its own
    if o.kind == "report" && o.data["urlStub"].as_str().is_some_and(|u| !u.is_empty()) { c.fields.insert("urlStub".into(), new::id().replace('-', "")[..8].into()); }
    if o.kind == "processModel" { let mut m = papillon_process::parse(&x)?; m.name = name.into(); if let Some(d) = &c.description { m.description = d.clone() } x = papillon_process::write(&x, &m)? } else { x = object::apply(&copy, &c)? }
    let mut copy = papillon_package::parse_object(&path, &x)?;
    if copy.uuid != uuid { bail!("This object couldn't be copied safely") }
    if !h.user.admin() { x = own(h, &copy, &x)?; copy = papillon_package::parse_object(&path, &x)?; }
    store::save(&mut **h.c.borrow_mut(), &copy, &h.user.username, None)?;
    if !app.is_empty() { h.c.borrow_mut().execute("insert into pp_member values ($1,$2) on conflict do nothing", &[&app, &uuid])?; }
    store::audit(&mut **h.c.borrow_mut(), &h.user.username, "duplicate", &uuid, &format!("from {}", o.name))?;
    Ok(uuid)
}
/// Adds this person to the object's administrators, keeping everyone already there.
pub fn own(h: &PHost, o: &Object, xml: &str) -> Result<String> {
    let Some((role, v)) = o.data["roles"].as_object().and_then(|m| m.iter().find(|(k, _)| { let k = k.to_lowercase(); k.contains("admin") && !k.starts_with("deny") })) else { return Ok(xml.into()) };
    let mut users: Vec<String> = serde_json::from_value(v["users"].clone()).unwrap_or_default();
    if !users.iter().any(|u| u.eq_ignore_ascii_case(&h.user.username)) { users.push(h.user.username.clone()) }
    object::set_roles(xml, &json!({ role: { "users": users, "groups": v["groups"] } }))
}

/// Objects nothing else names. One pass over every object's XML, noting each id it names.
pub fn unreferenced(h: &PHost) -> Vec<String> {
    let mut named = std::collections::HashSet::new();
    for o in h.reg.all().filter(|o| o.kind != "application") { named.extend(o.xml.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_')).filter(|w| w.len() >= 16 && *w != o.uuid)) }
    h.reg.all().filter(|o| !matches!(o.kind.as_str(), "application" | "datatype") && !named.contains(o.uuid.as_str()) && level_of(h, o) >= Level::Viewer).map(|o| o.uuid.clone()).collect()
}
pub fn refs_of(o: &Obj) -> Vec<String> {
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
    if h.reg.named(kind, name).is_some_and(|o| o.uuid != uuid) && (code || matches!(kind, "recordType" | "group" | "groupType" | "site" | "application" | "webApi" | "translationSet" | "dataStore" | "tempoFeed" | "portal")) { bail!("The name {name} is already used. Choose another one") }
    Ok(())
}

fn can_map_tables(h: &PHost) -> Result<bool> {
    Ok(h.user.admin() || (h.user.designer() &&
        h.app.cfg.effective(&mut h.c.borrow_mut(), "records.designers-use-existing-tables")? == "true"))
}

const TAKEN: &str = "A table of that name already exists. Choose another name, or ask an administrator to import it";

/// Whether this designer already works with a table, through a record type or a data store they can edit.
/// A data type alone proves nothing: anyone can make one named after someone else's table.
/// Row security needs its administrator, or a second mapping would be a way around it.
/// Data stores count as they were before this change, so two stores moved together can't vouch for each other.
/// Nor can a record type that only follows the entity being moved.
fn uses_table(h: &PHost, reg: &store::Registry, table: &str) -> bool {
    reg.of("recordType").into_iter().any(|o| level_of(h, &o) >= if row_secured(&o.data) { Level::Admin } else { Level::Editor }
            && over(reg, &o, table) && (!o.data["source"].as_str().unwrap_or("").is_empty() || h.reg.get(&o.uuid).is_some_and(|old| over(&h.reg, &old, table))))
        || h.reg.of("dataStore").into_iter().any(|o| level_of(h, &o) >= Level::Editor && store_tables(&h.reg, &o.data, &o.uuid).iter().any(|t| t == table))
}
fn over(reg: &store::Registry, o: &Obj, table: &str) -> bool { crate::records::Table::record(reg, o).is_ok_and(|t| t.name == table) }
/// Whether a record type limits the table's rows, and this person can't change that.
fn limited(h: &PHost, reg: &store::Registry, table: &str) -> bool {
    reg.of("recordType").into_iter().any(|o| row_secured(&o.data) && level_of(h, &o) < Level::Admin && over(reg, &o, table))
}
pub fn row_secured(o: &J) -> bool { o["recordSecurity"] == true || o["rowSecurity"].as_array().is_some_and(|a| !a.is_empty()) }
/// The tables a data store's entities use.
fn store_tables(reg: &store::Registry, ds: &J, uuid: &str) -> Vec<String> {
    ds["entities"].as_array().into_iter().flatten()
        .filter_map(|e| crate::records::Table::entity(reg, &format!("{}@{uuid}", e["uuid"].as_str().unwrap_or(""))).ok()).map(|t| t.name).collect()
}
/// Saved changes that can move a data store onto another table: the store itself, a data type (its name and fields
/// pick the table) and a record type (an entity without its own table follows a matching one).
const MOVES_STORES: [&str; 3] = ["dataStore", "datatype", "recordType"];
/// A data store reaches its tables' rows without row security. So after a change no store may use a table that is
/// new to it and already there, unless this person works with that table or may map existing ones.
/// Call it after saving in the same transaction, before making tables. `h.reg` is how things were.
fn check_stores(h: &PHost) -> Result<()> {
    if h.user.admin() { return Ok(()) }
    let reg = store::Store::default().fresh(&mut h.c.borrow_mut())?;
    for ds in reg.of("dataStore") {
        let had = h.reg.get(&ds.uuid).map(|o| store_tables(&h.reg, &o.data, &o.uuid)).unwrap_or_default();
        for (table, t) in ds.data["entities"].as_array().into_iter().flatten()
            .filter_map(|e| crate::records::Table::entity(&reg, &format!("{}@{}", e["uuid"].as_str().unwrap_or(""), ds.uuid)).ok()).map(|t| (t.name.clone(), t)) {
            if had.contains(&table) { continue }
            let taken: bool = h.c.borrow_mut().query_one("select to_regclass('appdata.' || quote_ident($1)) is not null", &[&table])?.get(0);
            if taken && (limited(h, &reg, &table) || !uses_table(h, &reg, &table) && !made_table(h, &table)?) && !can_map_tables(h)? { return deny(403, format!("The table {table} already exists, and you don't have a record type or data store that uses it. Ask an administrator to give you one, or use a data type with another name")) }
            // Made now, so nobody can point a store at a name and wait for someone else's table to appear there
            if !taken { make_table(h, &t)? }
        }
    }
    Ok(())
}
/// Whether this person's own data store made the table.
/// The table's own number is compared too, so a table dropped and made again by someone else doesn't count.
fn made_table(h: &PHost, table: &str) -> Result<bool> {
    Ok(h.c.borrow_mut().query_opt("select from pp_table_maker where name=$1 and lower(username)=lower($2) and id=to_regclass('appdata.' || quote_ident($1))::oid", &[&table, &h.user.username])?.is_some())
}

fn table_name(name: &str) -> bool { !name.starts_with("pp_") && column_name(name) }
fn column_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 63 &&
        name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

// Discover the structure again at creation. Never accept a submitted column mapping
// as the database definition, or run the usual add-missing-columns path on import.
pub(crate) fn table_fields(h: &PHost, name: &str, lock: bool) -> Result<J> {
    if !can_map_tables(h)? { return deny(403, "Only administrators can browse database tables") }
    if !table_name(name) { bail!("Choose a lowercase appdata name without the reserved pp_ prefix") }
    let mut c = h.c.borrow_mut();
    if lock { c.batch_execute(&format!("lock table appdata.{} in access share mode", crate::db::ident(name)))
        .map_err(|_| anyhow!(Http(400, "The table is unavailable. Choose an existing table in appdata".into())))?; }
    // A view has no primary key: its column named id identifies the record
    let rows = c.query("select a.attname::text, t.typname::text, exists (
            select 1 from pg_constraint k where k.conrelid=r.oid and k.contype='p' and a.attnum=any(k.conkey)) or (r.relkind in ('v','m') and a.attname='id'),
            a.attgenerated <> ''
        from pg_class r join pg_namespace n on n.oid=r.relnamespace
        join pg_attribute a on a.attrelid=r.oid join pg_type t on a.atttypid=t.oid
        where n.nspname='appdata' and r.relname=$1 and r.relkind in ('r','p','v','m')
          and a.attnum>0 and not a.attisdropped order by a.attnum", &[&name])?;
    if rows.is_empty() { bail!("Choose an existing table in appdata") }
    if rows.iter().filter(|r| r.get::<_, bool>(2)).count() != 1 { bail!("Choose a table with a single-column primary key, or a view with a column named id") }
    let mut fields = vec![];
    for r in rows {
        let col: String = r.get(0);
        if !column_name(&col) { bail!("Column {col} needs a lowercase name containing letters, digits and underscores") }
        if r.get::<_,bool>(3) { bail!("Generated column {col} cannot be written by a record type") }
        let ty = match r.get::<_,String>(1).as_str() {
            "int2" | "int4" | "int8" => "Integer",
            "numeric" | "float4" | "float8" => "Decimal",
            "text" | "varchar" | "bpchar" => "Text", "uuid" => "UUID",
            "bool" => "Boolean", "date" => "Date", "time" => "Time", "timestamp" => "DateTime",
            t => bail!("Column {col} has unsupported database type {t}"),
        };
        fields.push(json!({"name":col,"column":col,"type":ty,"key":r.get::<_,bool>(2)}));
    }
    Ok(J::Array(fields))
}

pub fn create(h: &PHost, j: &J) -> Result<String> {
    create_object(h, j, false)
}

fn create_object(h: &PHost, j: &J, generated: bool) -> Result<String> {
    let s = |k: &str| j[k].as_str().unwrap_or("").trim();
    let (kind, name, desc) = (s("kind"), s("name"), s("description"));
    check_name(h, kind, name, "")?;
    if matches!(kind, "group" | "groupType") && !h.user.admin() { return deny(403, if kind == "group" { "Only administrators can create groups" } else { "Only administrators can create group types" }) }
    if kind == "group" && !s("groupType").is_empty() && h.reg.get(s("groupType")).is_none_or(|o| o.kind != "groupType") { bail!("Choose a group type") }
    let app_id = s("app");
    if !app_id.is_empty() { choice(h, app_id, Level::Editor, "Choose an application you can edit")?; }
    if !s("parent").is_empty() { choice(h, s("parent"), Level::Editor, if kind == "group" { "Choose a parent group you can edit" } else { "In Save In, choose a folder you can edit" })?; }
    // Top folders hang under Appian's own roots
    let parent = match (kind, s("parent")) { ("rulesFolder", "") => "SYSTEM_RULES_ROOT", ("communityKnowledgeCenter", "") => "SYSTEM_COMMUNITY_ROOT", (_, p) => p };
    if kind == "group" && !parent.is_empty() && h.reg.get(parent).is_none_or(|o| o.kind != "group") { bail!("Choose an existing group as the parent group") }
    let expr = refs::to_stored(s("expression"), "", &*h.reg)?;
    let params: Vec<object::Param> = serde_json::from_value(j["params"].clone()).unwrap_or_default();
    let values: Vec<String> = match &j["value"] { J::Array(a) => a.iter().filter_map(|x| x.as_str().map(Into::into)).collect(), J::String(x) => vec![x.clone()], _ => vec![] };
    if matches!(kind, "site" | "webApi") && (s("url").is_empty() || !s("url").chars().all(|c| c.is_ascii_alphanumeric() || "-_/".contains(c))) { bail!("Use letters, numbers, hyphens, underscores or slashes in the web address") }
    if kind == "site" && h.reg.named_site(s("url")).is_some() { bail!("Another site already uses this address. Choose another web address") }
    let (u, path, mut xml) = match kind {
        "processModel" => { let (u, x) = papillon_process::blank(name, desc, s("parent")); let p = format!("processModel/{u}.xml"); (u, p, x) }
        "recordType" => {
            let table: String = s("table").chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' }).collect();
            let rule = s("sourceRule");
            let (u, p, x) = if !rule.is_empty() {
                let r = choice(h, rule, Level::Viewer, "Choose an available expression rule for Data source")?;
                if r.kind != "rule" || j["importTable"] == true { bail!("Choose an expression rule as the only source") }
                lists::expression_record(name, s("plural"), desc, &r.uuid, &r.name)
            } else {
                if table.is_empty() { bail!("Name the database table") }
                if table.starts_with("pp_") { bail!("Choose a database table name without the reserved pp_ prefix") }
                lists::record_type(name, s("plural"), desc, &table)
            };
            let mut f = if !rule.is_empty() { j["fields"].clone() } else if j["importTable"] == true {
                if table != s("table") { bail!("Choose an existing table by its exact name") }
                let fields = table_fields(h, &table, true)?;
                if !j["fields"].is_null() && fields != j["fields"] { bail!("The table changed. Choose it again to review its fields") }
                fields
            } else {
                // The setting only grants access through the checked import path above.
                let taken: bool = h.c.borrow_mut().query_one("select to_regclass('appdata.' || quote_ident($1)) is not null", &[&table])?.get(0);
                if taken && !h.user.admin() && !uses_table(h, &h.reg, &table) { return deny(403, TAKEN) }
                j["fields"].clone()
            };
            if f.as_array().is_none_or(|a| a.is_empty()) { f = json!([{ "name": "id", "label": "ID", "type": "Integer", "key": true }, { "name": "title", "label": "Title", "type": "Text" }]) }
            ids(&mut f);
            let first = f.as_array().and_then(|a| a.iter().find(|x| x["key"] != true)).map(|x| x["uuid"].as_str().unwrap_or("").to_string());
            let x = lists::update("recordType", &x, &json!({ "fields": f, "views": [{ "name": "\"Summary\"", "url": "summary", "ui": "" }] }))?;
            let x = match first { Some(t) => object::apply(&papillon_package::parse_object(&p, &x)?, &object::Change { fields: [("titleExpr".to_string(), format!("rv!record[#\"{}{u}/{t}\"]", store::FIELD))].into(), ..Default::default() })?, None => x };
            (u, p, x)
        }
        "connectedSystem" => new::object(&new::Spec { kind, name, description: desc, parent: "", expression: "", ty: "", values: &[], params: &[], url: s("baseUrl"), method: "" })?,
        "tempoFeed" => new::feed(name, desc, j["showInCatalog"] != false),
        "portal" => { let u = new::id(); let url = s("url"); portal_rules(h, None, &u, &json!({ "urlStub": url }))?; let x = new::portal(&u, name, desc, &json!({ "urlStub": url, "published": false, "pages": [] }))?; (u.clone(), format!("portal/{u}.xml"), x) }
        "dataStore" => { let u = new::id(); let x = new::data_store(&u, name, desc, &j["entities"])?; (u.clone(), new::data_store_path(&u), x) }
        "datatype" => {
            // Appian puts an application's data types in a namespace named after its prefix
            let prefix: String = h.reg.get(app_id).map(|a| a.data["prefix"].as_str().filter(|p| !p.is_empty()).unwrap_or(&a.name).chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').collect()).unwrap_or_default();
            let ns = if prefix.is_empty() { "urn:com:appian:types".to_string() } else { format!("urn:com:appian:types:{prefix}") };
            let u = format!("{{{ns}}}{name}");
            if h.reg.get(&u).is_some() { bail!("The name {name} is already used by another data type. Choose another one") }
            let mut f = j["fields"].clone();
            if f.as_array().is_none_or(|a| a.is_empty()) { f = json!([{ "name": "id", "type": "Integer", "key": true }]) }
            let x = new::datatype(&ns, name, desc, &f, None)?;
            (u, new::datatype_path(&ns, name), x)
        }
        "integration" => { let (u, p, x) = new::object(&new::Spec { kind, name, description: desc, parent: s("parent"), expression: "", ty: "", values: &[], params: &params, url: "", method: "" })?; let cs = s("connectedSystem"); if !cs.is_empty() { choice(h, cs, Level::Viewer, "Choose an available connected system or enter an address")?; } let x = edit::integration(&x, &json!({ "connectedSystem": cs }))?;
            // An AI skill is an integration that asks the AI service. It always waits for a save or submit
            let x = if s("type") == "ai" { edit::ai_skill(&x)? } else { x };
            (u, p, x) }
        _ => new::object(&new::Spec { kind, name, description: desc, parent, expression: &expr, ty: if kind == "group" { s("groupType") } else { s("type") }, values: &values, params: &params, url: s("url"), method: if s("method").is_empty() { "GET" } else { s("method") } })?,
    };
    // Whoever creates something can manage it
    let o = papillon_package::parse_object(&path, &xml)?;
    if !h.user.admin() { xml = own(h, &o, &xml)? }
    // A process model takes nothing from its folder, so the application's groups go on it directly
    if !app_id.is_empty() && (generated || s("parent").is_empty() || kind == "processModel") && kind != "datatype" { xml = crate::design::app_roles(h, app_id, &path, &xml)? }
    let (o, _) = store::save_xml(&mut **h.c.borrow_mut(), &path, &xml, &h.user.username, None)?;
    if MOVES_STORES.contains(&o.kind.as_str()) { check_stores(h)? }
    if o.kind == "dataStore" { publish(h, &o)? }
    if !app_id.is_empty() { h.c.borrow_mut().execute("insert into pp_member values ($1,$2) on conflict do nothing", &[&app_id, &u])?; }
    // Keep direct membership local, like Admin console changes. The object, parent
    // link and roster share the create transaction, even if the last member fails.
    if kind == "group" && j.get("members").is_some() {
        let mut c = h.c.borrow_mut();
        store::lock_groups(&mut **c)?;
        for m in j["members"].as_array().context("Choose a list of members")? {
            let id = m["id"].as_str().context("Choose a person or group")?;
            let group = m["group"].as_bool().context("Choose a person or a group for each member")?;
            if group {
                if h.reg.get(id).is_none_or(|o| o.kind != "group") { bail!("Choose an existing group as the member") }
                if !parent.is_empty() && c.query_opt("with recursive ancestors(id) as (
                    select $1::text union select m.grp from pp_group_member m join ancestors a on a.id=m.member where m.is_group
                ) select 1 from ancestors where id=$2", &[&parent, &id])?.is_some() { bail!("A parent group cannot also be a member. Choose another member") }
            } else if c.query_opt("select 1 from pp_user where username=$1 and active", &[&id])?.is_none() {
                bail!("There is no active user named {id}. Choose another member")
            }
            if c.execute("insert into pp_group_member values ($1,$2,$3) on conflict do nothing", &[&u, &id, &group])? > 0 {
                store::audit(&mut **c, &h.user.username, "group-change", &u, &m.to_string())?;
            }
        }
    }
    if kind == "recordType" && j["importTable"] == true {
        store::audit(&mut **h.c.borrow_mut(), &h.user.username, "record.import-table", &u, &format!("appdata.{}", s("table")))?;
    } else { after(h, &o)?; }
    Ok(u)
}
/// Gives new list items a UUID.
fn ids(l: &mut J) { for x in l.as_array_mut().into_iter().flatten() { if x["uuid"].as_str().is_none_or(|s| s.is_empty()) { x["uuid"] = json!(new::id()) } } }
/// Entity queries immediately see the new fields of a data type. Adds their columns in the same transaction, using the
/// same table resolution as the query.
fn keep_tables(h: &PHost, old: Option<&J>, o: &Object) -> Result<()> {
    if o.kind != "datatype" || old.is_some_and(|old| old["fields"] == o.data["fields"]) { return Ok(()) }
    let mut c = h.c.borrow_mut();
    let reg = store::Store::default().fresh(&mut c)?;
    for ds in reg.of("dataStore") {
        for ent in ds.data["entities"].as_array().into_iter().flatten().filter(|e| e["type"] == o.uuid) {
            let id = ent["uuid"].as_str().context("Missing entity ID")?;
            let table = crate::records::Table::entity(&reg, &format!("{id}@{}", ds.uuid))?;
            table.ensure(&mut **c).context("Couldn't update the entity table")?;
        }
    }
    Ok(())
}
/// Keeps tables in step with record types.
fn after(h: &PHost, o: &Object) -> Result<()> {
    if o.kind != "recordType" { return Ok(()) }
    let mut c = h.c.borrow_mut();
    let reg = store::Store::default().fresh(&mut c)?;
    if let Some(t) = reg.get(&o.uuid).and_then(|o| crate::records::Table::record(&reg, &o).ok()) {
        if let Err(e) = t.ensure(&mut **c) {
            // The suggested table name can be too long even when the record type name is fine.
            #[cfg(not(target_arch = "wasm32"))]
            let too_long = e.code() == Some(&postgres::error::SqlState::NAME_TOO_LONG);
            #[cfg(target_arch = "wasm32")]
            let too_long = e.as_db_error().is_some_and(|d| d.code() == "42622");
            if too_long { bail!("Use up to 63 characters for the database table name") }
            return Err(e.into())
        }
        t.ensure_events(&mut **c)?;
        t.constrain(&mut **c, &reg)?;
        // Custom fields are worked out for existing records once this save is committed
        if t.cols.iter().any(|c| c.calc.is_some()) { c.execute("insert into pp_job(kind,payload,run_at) values ('recalc',$1,now())", &[&json!({ "recordType": o.uuid, "by": h.user.username })])?; }
    }
    Ok(())
}

/// Which kinds of access settings differ between two versions of an object.
pub(crate) fn security_areas(kind: &str, before: &J, after: &J) -> Vec<&'static str> {
    let changed = |key: &str| before[key] != after[key];
    let mut areas = Vec::new();
    if changed("roles") { areas.push("roles") }
    if kind == "recordType" {
        if changed("rowSecurity") || changed("recordSecurity") { areas.push("rows") }
        if changed("fieldSecurity") { areas.push("fields") }
    }
    areas
}
// Only the categories and version belong in Design changes. Keep principals and
// filter expressions in the versioned object. Compare the parsed result on save and restore.
fn audit_security(h: &PHost, before: &Obj, after: &Object, version: i32) -> Result<()> {
    let areas = security_areas(&before.kind, &before.data, &after.data);
    if !areas.is_empty() {
        let detail = format!("Version {version} ({})", areas.join(", "));
        store::audit(&mut **h.c.borrow_mut(), &h.user.username, "security-change", &before.uuid, &detail)?;
    }
    Ok(())
}

/// Downloads use the stored file's name, so a Workbench rename or move reaches it too, as an import does.
fn sync_document(h: &PHost, id: &str, name: &str, folder: Option<&str>) -> Result<()> {
    h.c.borrow_mut().execute("update pp_document set name=$2, folder=$3 where id=$1 and portal_screen is null and (name<>$2 or folder is distinct from $3)", &[&id, &name, &folder])?;
    Ok(())
}
fn same_draft(sent: &J, at: chrono::DateTime<chrono::Utc>) -> bool { sent.as_str().and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok()).is_some_and(|t| t == at) }
/// An application whose definition lists its members as they are now, without `leaving`. None when it already does or lists none.
fn list_members(h: &PHost, app: &Obj, leaving: Option<&str>) -> Result<Option<papillon_package::Object>> {
    let m: Vec<(String, String)> = h.c.borrow_mut().query("select uuid from pp_member where app=$1 order by uuid", &[&app.uuid])?.iter()
        .filter(|r| leaving != Some(r.get(0))).filter_map(|r| h.reg.get(r.get(0))).map(deploy::member).collect();
    let had: std::collections::HashSet<&str> = app.data["objects"].as_array().into_iter().flatten().filter_map(|v| v["uuid"].as_str()).collect();
    if m.len() == had.len() && m.iter().all(|(_, u)| had.contains(u.as_str())) { return Ok(None) }
    let xml = papillon_package::new::set_members(&app.object(), &m)?;
    Ok(Some(papillon_package::parse_object(&app.path, &xml)?))
}
fn save(h: &PHost, id: &str, j: &J) -> Result<i32> {
    let o = choice(h, id, Level::Editor, "This object is unavailable. Copy your changes and reopen the object list")?;
    if o.xml.is_empty() { bail!("Built-in groups are managed in the admin console") }
    let expect = j["version"].as_i64().and_then(|v| i32::try_from(v).ok()).context("Send the version you edited")?;
    if !["change", "lists", "model", "roles", "table", "config", "secrets", "translations", "portal", "report"].iter().any(|k| j[*k].is_object()) { bail!("Nothing to save: send a change, lists, model, table, config, translations or roles object") }
    let rebased;
    let j = if expect == o.version { j } else {
        if expect < 1 || expect >= o.version { return crate::merge::conflict() }
        let Some(row) = h.c.borrow_mut().query_opt("select xml from pp_object_version where uuid=$1 and version=$2", &[&id, &expect])? else { return crate::merge::conflict() };
        let base = papillon_package::parse_object(&o.path, row.get(0))?;
        if base.kind != o.kind || base.uuid != o.uuid { return crate::merge::conflict() }
        let base = store::ObjInner::of(base, expect);
        rebased = crate::merge::rebase(&detail(h, &base)?, &detail(h, &o)?, j)?;
        &rebased
    };
    let mut obj = edited(h, &o, j)?;
    if o.kind == "document" && (obj.name != o.name || obj.parent != o.parent)
        && h.c.borrow_mut().query_opt("select 1 from pp_document where id=$1 and locked_by is not null for update", &[&id])?.is_some() {
        return deny(409, "Unlock this document before renaming or moving it")
    }
    if o.kind == "recordType" && (obj.data["rowSecurity"] != o.data["rowSecurity"] || obj.data["recordSecurity"] != o.data["recordSecurity"]) && level_of(h, &o) < Level::Admin { return deny(403, "Only people with administrator rights on this record type can change who sees which records") }
    if let Some(mut r) = j["roles"].as_object().cloned() {
        if level_of(h, &o) < Level::Admin { return deny(403, "Only people with administrator rights on this object can change its security") }
        r.remove("public");
        let x = object::set_roles(&obj.xml, &J::Object(r))?;
        obj = papillon_package::parse_object(&obj.path, &x)?;
    }
    if obj.uuid != o.uuid { bail!("The object's identity changed unexpectedly, so it wasn't saved") }
    if o.kind == "processModel" && o.data["cleanup"] != obj.data["cleanup"] && level_of(h, &o) < Level::Admin {
        return deny(403, "Only model administrators can change process retention")
    }
    let publication = if j["model"].is_object() { store::Publication::Publish } else { store::Publication::Metadata };
    let v = store::save_as(&mut **h.c.borrow_mut(), &obj, &h.user.username, Some(o.version), publication)?;
    if obj.kind == "document" { sync_document(h, &obj.uuid, &obj.name, obj.parent.as_deref())? }
    if o.kind == "portal" {
        let secret = j["captchaSecret"].as_str().map(str::trim).filter(|v| !v.is_empty());
        // Older saved portal data lacks both settings. Opening and saving it keeps them off.
        let site = obj.data["captchaSite"].as_str().unwrap_or("");
        let old_site = o.data["captchaSite"].as_str().unwrap_or("");
        let enabled = !site.is_empty();
        let uploads_changed = (obj.data["uploads"] == true) != (o.data["uploads"] == true);
        if !h.user.admin() && (secret.is_some() || site != old_site || uploads_changed) {
            return deny(403, "Only administrators can change visitor uploads and hCaptcha")
        }
        if enabled && secret.is_none() && h.secret(id, "captchaSecret").is_none() { bail!("Enter the hCaptcha secret for this environment") }
        if secret.is_some() || !enabled && !old_site.is_empty() {
            store::set_override(&mut **h.c.borrow_mut(), h.app.cfg.get("secret.key"), id, "captchaSecret", if enabled { secret } else { None })?;
        }
    }
    // Publishing a process model replaces the draft it was made from. One somebody else saved meanwhile stays
    if obj.kind == "processModel" && j["model"].is_object() {
        let mut c = h.c.borrow_mut();
        let at = c.query_opt("select at from pp_draft where uuid=$1", &[&obj.uuid])?.map(|r| r.get(0));
        if at.is_some_and(|at| j.get("draft").is_none() || same_draft(&j["draft"], at)) { c.execute("delete from pp_draft where uuid=$1", &[&obj.uuid])?; }
    }
    if o.kind == "connectedSystem" {
        let key = h.app.cfg.get("secret.key");
        let mut c = h.c.borrow_mut();
        // A stored password must not follow the address to another server
        let host = |u: &J| u["shared"]["baseUrl"].as_str().unwrap_or("").split('/').take(3).collect::<Vec<_>>().join("/").to_lowercase();
        if host(&o.data) != host(&obj.data) { for k in ["password", "apiKeyValue", "clientSecret"] { store::set_override(&mut **c, key, id, k, None)? } }
        if ["clientId", "tokenUrl", "authorizationUrl"].iter().any(|k| j["secrets"].get(*k).is_some()) {
            store::set_override(&mut **c, key, id, "clientSecret", None)?;
        }
        if j["secrets"].is_object() || o.data["shared"] != obj.data["shared"] {
            c.execute("delete from pp_oauth where system_id=$1", &[&id])?;
            c.execute("delete from pp_oauth_state where system_id=$1", &[&id])?;
        }
        for (k, v) in j["secrets"].as_object().into_iter().flatten() {
            if !matches!(k.as_str(), "username" | "password" | "apiKeyName" | "apiKeyValue" | "clientId" | "clientSecret" | "tokenUrl" | "authorizationUrl" | "scope" | "clientAuth") { bail!("{k} isn't a connected system setting") }
            store::set_override(&mut **c, key, id, k, v.as_str())?;
            store::audit(&mut **c, &h.user.username, "connected-system-secret", id, k)?;
        }
    }
    // Saving a data store publishes it, as in Appian: each entity's table is made, or given the columns it lacks
    if MOVES_STORES.contains(&obj.kind.as_str()) { check_stores(h)? }
    if obj.kind == "dataStore" { publish(h, &obj)?; }
    keep_tables(h, Some(&o.data), &obj)?;
    if obj.kind == "group" && obj.data["groups"] != o.data["groups"] {
        let mut c = h.c.borrow_mut();
        if let Some(member) = j["config"]["removeSubgroup"].as_str() {
            // A separate parentUuid still grants membership, as on import.
            c.execute("delete from pp_group_member where grp=$1 and member=$2 and is_group
                and not exists (select from pp_object where uuid=$2 and kind='group' and parent=$1 and not deleted)", &[&id, &member])?;
            store::audit(&mut **c, &h.user.username, "group-change", id, &format!("remove group {member}"))?;
        }
        if let Some(member) = j["config"].get("addSubgroup") {
            store::audit(&mut **c, &h.user.username, "group-change", id, &member.to_string())?;
        }
    }
    after(h, &obj)?;
    audit_security(h, &o, &obj, v)?;
    Ok(v)
}
/// A portal is open to anyone on the internet, running as its service account. So only an administrator
/// publishes one or chooses its account, and the account must be an active basic user: never a designer or admin.
fn portal_rules(h: &PHost, old: Option<&Obj>, uuid: &str, p: &J) -> Result<()> {
    let url = p["urlStub"].as_str().unwrap_or("");
    if h.reg.of("portal").iter().any(|x| x.uuid != uuid && x.data["urlStub"].as_str() == Some(url)) { bail!("Another portal has the address {url}. Choose another web address") }
    for pg in p["pages"].as_array().into_iter().flatten() {
        let t = pg["target"].as_str().unwrap_or("");
        let Some(i) = h.reg.get(t).filter(|i| i.kind == "interface") else {
            bail!("Choose an interface for {}", pg["name"].as_str().filter(|n| !n.is_empty()).unwrap_or("each page"))
        };
        if level_of(h, &i) < Level::Viewer { return deny(403, format!("You can't see {}, so you can't put it on a portal", i.name)) }
        crate::portal::parameters(pg, &i, &J::Null)?;
    }
    let was = |k: &str| old.map_or(J::Null, |o| o.data[k].clone());
    let account = p["serviceAccount"].as_str().unwrap_or("").trim();
    if !h.user.admin() && (p["published"] != was("published") && p["published"] == true || (account != was("serviceAccount").as_str().unwrap_or("") && !account.is_empty())) {
        return deny(403, "Only an administrator can publish a portal or choose its service account, because visitors act as that account")
    }
    if p["published"] == true {
        if account.is_empty() { bail!("Choose a service account before publishing: the portal's pages run as that person") }
        let r = h.c.borrow_mut().query_opt("select role, active from pp_user where lower(username)=lower($1)", &[&account])?;
        match r { Some(r) if r.get::<_, bool>(1) && r.get::<_, String>(0) == "user" => {}, Some(_) => bail!("{account} can't be a service account: it must be an active user, not a designer or administrator"), None => bail!("There is no user named {account}") }
    }
    Ok(())
}
fn publish(h: &PHost, ds: &Object) -> Result<()> {
    // The same table its queries use, which can follow a matching record type
    let reg = store::Store::default().fresh(&mut h.c.borrow_mut())?;
    for e in ds.data["entities"].as_array().into_iter().flatten() {
        let (n, ty) = (e["name"].as_str().unwrap_or(""), e["type"].as_str().unwrap_or(""));
        let t = h.reg.get(ty).filter(|t| t.kind == "datatype").with_context(|| format!("The data type of {n} isn't here"))?;
        let table = crate::records::Table::entity(&reg, &format!("{}@{}", e["uuid"].as_str().unwrap_or(""), ds.uuid)).map_err(|e| anyhow::anyhow!("{n}: {e}"))?;
        if !table.cols.iter().any(|c| c.key) { bail!("{} has no primary key, so {n} can't store it. Mark one field as the key", t.name) }
        make_table(h, &table).with_context(|| format!("Couldn't make the table for {n}"))?;
    }
    Ok(())
}
/// Makes or extends a data store's table, and notes who made it.
fn make_table(h: &PHost, table: &crate::records::Table) -> Result<()> {
    if !table.cols.iter().any(|c| c.key) { bail!("The table {} needs a primary key. Mark one field of its data type as the key", table.name) }
    let did = table.ensure(&mut **h.c.borrow_mut())?;
    if did.iter().any(|d| d.starts_with("created table")) {
        h.c.borrow_mut().execute("insert into pp_table_maker(name,id,username) values ($1, to_regclass('appdata.' || quote_ident($1))::oid, $2)
            on conflict (name) do update set id=excluded.id, username=excluded.username", &[&table.name, &h.user.username])?;
    }
    Ok(())
}
/// Change and Model both default omitted fields. Only after a failed read, try
/// each field on its own so the message can name it without echoing its value.
fn read_edit<T: serde::de::DeserializeOwned>(j: &J) -> Result<T> {
    if let Ok(edit) = serde_json::from_value(j.clone()) { return Ok(edit) }
    for (key, value) in j.as_object().into_iter().flatten() {
        if serde_json::from_value::<T>(json!({ (key): value })).is_ok() { continue }
        match key.as_str() {
            "name" | "description" | "expression" => bail!("Enter the {key} as text"),
            "value" => bail!("Send the value as a list of text entries"),
            "params" => bail!("Give each input a name and a type. Enter its description as text"),
            "fields" => {
                if let Some((field, _)) = value.as_object().and_then(|m| m.iter().find(|(_, v)| !v.is_string())) {
                    let label = match field.as_str() { "urlStub" => "web address", "parentUuid" => "folder ID", _ => field };
                    bail!("Enter the {label} as text")
                }
                bail!("Send the fields as names with text values")
            }
            "pvs" => bail!("Check the names and types in the list of process variables"),
            "nodes" => bail!("Check the list of process nodes and their settings"),
            "priority" => bail!("Enter a whole number for the process priority"),
            _ => bail!("Check the {key} setting in the process model and try again"),
        }
    }
    bail!("Check the changed fields and try again")
}

/// Applies an edit without saving it.
fn edited(h: &PHost, o: &Obj, j: &J) -> Result<Object> {
    // An empty patch must not rebuild schemas or stores from partial editor data.
    if matches!(o.kind.as_str(), "datatype" | "dataStore") &&
        j["change"].as_object().is_none_or(|m| m.is_empty()) && !j["lists"].is_object() {
        return Ok(o.object())
    }
    let old = exprs(o);
    let conv = |s: &str| -> Result<String> {
        let t = refs::to_stored(s, &old, &*h.reg)?;
        // Text the server can't read stays as it was rather than being saved broken
        if !t.trim().is_empty() { papillon_expr::parse(&t)?; }
        Ok(t)
    };
    let mut obj = o.object();
    let mut c: object::Change = if j["change"].is_object() { read_edit(&j["change"])? } else { Default::default() };
    if o.kind == "processReport" && j["report"].is_object() {
        let cols = if j["report"]["columns"].is_array() { j["report"]["columns"].clone() } else { o.data["columns"].clone() };
        let open = j["report"]["openOnly"].as_bool().unwrap_or(o.data["openOnly"] != false);
        let mut cols = cols;
        convert(&mut cols, &conv)?;
        let processes = j["report"]["processes"].as_bool().unwrap_or(o.data["processes"] == true);
        let filters = j["report"].get("filters").unwrap_or(&o.data["filters"]);
        let dates = j["report"].get("dates").unwrap_or(&o.data["dates"]);
        let data = new::report_settings(&cols, open, processes, filters, dates)?;
        let x = object::apply(&obj, &c)?;
        let (a, b) = (x.find("<reportData>"), x.find("</reportData>"));
        let x = match (a, b) { (Some(a), Some(b)) => format!("{}{data}{}", &x[..a], &x[b + "</reportData>".len()..]), _ => bail!("This report has no report data to change") };
        return papillon_package::parse_object(&obj.path, &x);
    }
    if o.kind == "portal" && j["portal"].is_object() {
        let mut p = o.data.clone();
        for k in ["urlStub", "serviceAccount", "published", "uploads", "captchaSite", "pages", "accentColor", "headerBackgroundColor", "backgroundColor", "logoUrl", "cssProfile"] { if !j["portal"][k].is_null() { p[k] = j["portal"][k].clone() } }
        if p == o.data && c.name.as_ref().is_none_or(|n| n == &o.name) && c.description.as_ref().is_none_or(|d| d == &o.description) { return Ok(obj) }
        portal_rules(h, Some(o), &o.uuid, &p)?;
        let x = edit::portal(&obj, c.name.as_deref().unwrap_or(&o.name), c.description.as_deref().unwrap_or(&o.description), &p)?;
        return papillon_package::parse_object(&obj.path, &x);
    }
    if o.kind == "dataStore" {
        let ents = if j["lists"]["entities"].is_array() { &j["lists"]["entities"] } else { &o.data["entities"] };
        // Rebuilding an unchanged import discards vendor-specific mappings.
        if ents == &o.data["entities"] && c.name.as_ref().is_none_or(|n| n == &o.name) && c.description.as_ref().is_none_or(|d| d == &o.description) { return Ok(obj) }
        let x = edit::data_store(&obj, c.name.as_deref().unwrap_or(&o.name), c.description.as_deref().unwrap_or(&o.description), ents)?;
        return papillon_package::parse_object(&obj.path, &x);
    }
    if o.kind == "datatype" {
        // Its name is its identity, so it stays
        if c.name.as_ref().is_some_and(|n| *n != o.name) { bail!("A data type's name can't change. Duplicate it under the new name instead") }
        let fields = if j["lists"]["fields"].is_array() { &j["lists"]["fields"] } else { &o.data["fields"] };
        if fields == &o.data["fields"] && c.description.as_ref().is_none_or(|d| d == &o.description) { return Ok(obj) }
        let x = edit::datatype(&obj, c.description.as_deref().unwrap_or(&o.description), fields)?;
        return papillon_package::parse_object(&obj.path, &x);
    }
    let reparse = |x: String, obj: &mut Object| -> Result<()> { *obj = papillon_package::parse_object(&obj.path, &x)?; Ok(()) };
    if j["change"].is_object() {
        if let Some(n) = &c.name { check_name(h, &o.kind, n, &o.uuid)? }
        if o.kind == "site" { if let Some(u) = c.fields.get("urlStub") { if u.is_empty() || !u.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') { bail!("Use letters, numbers and - in the web address") } if h.reg.named_site(u).is_some_and(|x| x.uuid != o.uuid) { bail!("Another site already uses this address. Choose another web address") } } }
        // Moving into a folder can pass its security on, so it needs rights on that folder too
        if let Some(p) = c.fields.get("parentUuid").filter(|p| o.parent.as_deref() != Some(p.as_str())) {
            let f = choice(h, p, Level::Editor, "In Save In, choose a folder you can edit")?;
            if f.kind != "rulesFolder" { bail!("Choose a rule folder") } if *p == o.uuid { bail!("A folder can't be inside itself") }
            // Roles inherited from a folder you have more rights on would raise yours
            let inherits = o.data["roles"].as_object().is_some_and(|m| m.values().any(|r| r["inherit"] == true));
            let now = level_of(h, &o);
            if inherits && now < Level::Admin && level_of(h, &f) > now { return deny(403, "Moving it there would give you more rights on it. Ask someone with administrator rights on it to move it") }
        }
        if let Some(e) = &mut c.expression { *e = conv(e)? }
        let dynamic = o.kind == "site" && c.fields.get("isStaticDisplayName").map(String::as_str)
            .or(o.data["settings"]["isStaticDisplayName"].as_str()) == Some("false");
        for (k, v) in c.fields.iter_mut() { if k.ends_with("Expr") || (dynamic && k == "displayName") { *v = conv(v)? } }
        let x = object::apply(&obj, &c)?;
        reparse(x, &mut obj)?;
        if o.kind == "processModel" && (c.name.is_some() || c.description.is_some()) && !j["model"].is_object() { let mut m = papillon_process::parse(&obj.xml)?; if let Some(n) = c.name { m.name = n } if let Some(d) = c.description { m.description = d } let x = papillon_process::write(&obj.xml, &m)?; reparse(x, &mut obj)? }
    }
    if o.kind == "translationSet" && j["translations"].is_object() {
        let mut data = j["translations"].clone();
        ids(&mut data["strings"]);
        reparse(papillon_package::translations::edit(&obj.xml, &data)?, &mut obj)?;
    }
    if j["lists"].is_object() {
        let mut l = j["lists"].clone();
        for k in ["fields", "relationships", "actions"] { ids(&mut l[k]); }
        l.as_object_mut().unwrap().retain(|_, v| !v.is_null());
        convert(&mut l, &conv)?;
        let x = lists::update(&o.kind, &obj.xml, &l)?;
        reparse(x, &mut obj)?;
        let guarded = o.data["fieldSecurity"].as_object().is_some_and(|m| !m.is_empty());
        if guarded && level_of(h, &o) < Level::Admin && (obj.data["fields"] != o.data["fields"] || obj.data["relationships"] != o.data["relationships"] || obj.data["source"] != o.data["source"] || obj.data["entity"] != o.data["entity"]) {
            return Err(Http(403, "This record type hides fields from some people. Only people with administrator rights on it can change its fields or relationships".into()).into())
        }
        if obj.data["fieldSecurity"] != o.data["fieldSecurity"] {
            if level_of(h, &o) < Level::Admin { return Err(Http(403, "Only people with administrator rights on this record type can change who sees which fields".into()).into()) }
            let fields = obj.data["fields"].as_array().cloned().unwrap_or_default();
            let linked: Vec<&str> = obj.data["relationships"].as_array().into_iter().flatten().flat_map(|r| [r["from"].as_str(), r["to"].as_str()]).flatten().collect();
            // Relationships from other record types that join on this one's fields
            let inbound: Vec<String> = h.reg.of("recordType").iter().flat_map(|x| x.data["relationships"].as_array().cloned().unwrap_or_default()).filter(|r| r["target"].as_str() == Some(o.uuid.as_str())).filter_map(|r| r["to"].as_str().map(str::to_string)).collect();
            for (f, groups) in obj.data["fieldSecurity"].as_object().into_iter().flatten() {
                let Some(fld) = fields.iter().find(|x| x["uuid"].as_str() == Some(f.as_str())) else { bail!("Field security names a field this record type doesn't have") };
                let name = fld["name"].as_str().unwrap_or("");
                if fld["key"] == true { bail!("{name} is the record's identifier, which everyone who sees the record can see") }
                if linked.contains(&f.as_str()) || inbound.iter().any(|x| x == f) { bail!("{name} joins a relationship, so it can't be hidden") }
                for g in groups.as_array().into_iter().flatten().filter_map(J::as_str) { if h.reg.get(g).is_none_or(|x| x.kind != "group") { bail!("Field security names something that isn't a group") } }
            }
        }
    }
    if j["model"].is_object() {
        if o.kind != "processModel" { bail!("This isn't a process model") }
        let mut m: Model = read_edit(&j["model"])?;
        // A default would be copied to design history, drafts and exported XML.
        for (ty, value) in m.pvs.iter().map(|p| (&p.ty, &p.value))
            .chain(m.nodes.iter().flat_map(|n| n.params.iter().map(|p| (&p.ty, &p.value)))) {
            if Value::encrypted_type(ty) && !Value::from_json(value).is_empty() {
                bail!("Leave Encrypted Text defaults empty. Supply values through an encrypted text field")
            }
        }
        if j["model"].get("cleanup").is_none() { m.cleanup = o.model()?.cleanup.clone(); }
        let before = { let mut s = String::new(); let mut x = (*o.model()?).clone(); let s2 = std::cell::RefCell::new(&mut s); convert_model(&mut x, &|e, _| { s2.borrow_mut().push_str(e); s2.borrow_mut().push('\n'); Ok(e.into()) })?; s };
        let had: std::collections::HashSet<&str> = before.lines().collect();
        convert_model(&mut m, &|s, w| {
            let t = refs::to_stored(s, &before, &*h.reg).map_err(|e| anyhow!("{w}: {e}"))?;
            // Mistakes that were already there don't block saving other changes
            if let Err(e) = papillon_expr::parse(&t) { if !had.contains(t.as_str()) && !before.contains(&t) { bail!("{w}: {e}") } }
            Ok(t)
        })?;
        if m.name.trim().is_empty() { bail!("Give it a name") }
        for node in &m.nodes {
            let Some(sub) = node.sub.as_ref().filter(|s| !s.asynchronous && !s.outputs.is_empty()) else { continue };
            let child;
            let vars = if sub.model == o.uuid { &m.pvs } else {
                let target = h.reg.get(&sub.model).context("Missing subprocess model")?;
                h.may_use(&target)?;
                child = target.model()?;
                &child.pvs
            };
            for mapping in &sub.outputs {
                let key = papillon_process::model::output_name(&mapping.expr);
                if !vars.iter().any(|v| v.name.eq_ignore_ascii_case(key)) {
                    bail!("{}: The subprocess has no output named {key}", node.name)
                }
            }
        }
        let x = papillon_process::write(&obj.xml, &m)?;
        reparse(x, &mut obj)?;
    }
    if j["table"].is_object() {
        if o.kind != "decision" { bail!("This isn't a decision") }
        let mut t = j["table"].clone();
        convert(&mut t, &conv)?;
        let x = edit::set_decision(&obj, &t)?;
        reparse(x, &mut obj)?;
    }
    if j["config"].is_object() {
        let mut c = j["config"].clone();
        convert(&mut c, &conv)?;
        let x = match o.kind.as_str() {
            "integration" => { if let Some(cs) = c["connectedSystem"].as_str().filter(|c| !c.is_empty() && o.data["connectedSystem"] != **c) { choice(h, cs, Level::Viewer, "Choose an available connected system or enter an address")?; } edit::integration(&obj.xml, &c)? }
            "connectedSystem" => edit::connected_system(&obj.xml, &c)?,
            "groupType" => { if !h.user.admin() { return Err(Http(403, "Only administrators can change group types".into()).into()) } edit::group_type(&obj.xml, &c)? }
            "group" => {
                if !h.user.admin() { return Err(Http(403, "Only administrators can change group settings".into()).into()) }
                if let Some(id) = c["addSubgroup"].as_str() {
                    if h.reg.get(id).is_none_or(|x| x.kind != "group" || x.xml.is_empty()) { bail!("Choose an existing application group") }
                    if h.c.borrow_mut().query_opt("with recursive ancestors(id) as (
                        select $1::text union select m.grp from pp_group_member m join ancestors a on a.id=m.member where m.is_group
                    ) select 1 from ancestors where id=$2", &[&o.uuid, &id])?.is_some() { bail!("A group cannot contain itself or a parent group") }
                }
                let t = c["groupType"].as_str().map_or(o.data["groupType"].as_str().unwrap_or("").to_string(), str::to_string);
                let defined = if t.is_empty() || (c.get("attributes").is_none() && c.get("groupType").is_none()) { vec![] } else { match h.reg.get(&t) { Some(x) if x.kind == "groupType" => x.data["attributes"].as_array().cloned().unwrap_or_default(), _ => bail!("Choose a group type") } };
                edit::group(&obj.xml, &c, &defined)?
            }
            _ => bail!("This object has no such settings"),
        };
        reparse(x, &mut obj)?;
    }
    Ok(obj)
}
