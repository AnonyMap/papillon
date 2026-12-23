//! Inspecting, importing and exporting application packages.
pub(crate) mod settings;
use crate::db::{Conn, Pool};
use crate::records::Table;
use crate::store::{self, Registry, Store};
use crate::App;
use anyhow::{bail, Context, Result};
use papillon_expr::refs;
use papillon_package::{icf, object, Object, Package};
use serde_json::{json, Value as J};
use std::collections::{BTreeMap, BTreeSet, HashSet};

/// Keep the gap text stable for plug-in discovery and machine readers.
pub fn advice(message: &str, mode: &str) -> String {
    let designer = crate::terms::term(mode, "designer");
    let key = message.to_ascii_lowercase();
    let text = match key.as_str() {
        "has an implicit end path" => "Papillon uses the only non-default path to End. Confirm this choice and set the XOR destination explicitly.",
        "has an unset gateway destination" => "Set the destination of each rule in the process model before starting it.",
        "requires a connected system plug-in" => "Papillon does not install connected system plug-ins. Replace the connector or configure an HTTP integration.",
        "requires a remote ai skill" => "The definition is retained. Configure a local replacement before calling it.",
        "has no portal pages" => "Add a page and a service account before publishing.",
        "uses a!mapfield()" => "Use a!safeLink() to open the location in a map service.",
        "uses a!exportdatastoreentitytoexcel()" => "Use the record list CSV export for spreadsheet data.",
        "uses regexextract()" => "Use regexfirstmatch() for the first matching substring.",
        _ if key.ends_with("field()") => "Replace the field in {designer} or install a compatible component under Plug-ins.",
        _ if key.contains(" step (internal3.exec_robotic_process2)") => "Papillon cannot run robots. Under Plug-ins, configure a step stand-in that finishes without waiting and returns the expected outputs, or replace this step.",
        _ if key.contains(" step (") => "Replace the process step or configure a step stand-in under Plug-ins.",
        _ if key.starts_with("calls a ") => "Rebuild the request as an HTTP integration.",
        _ if key.ends_with("has no effect here") => "Check the spelling. If the setting matters, get the same result another way in {designer}.",
        _ if key.starts_with("uses a!") => "Rewrite this call using supported functions in {designer}.",
        _ if key.starts_with("uses ") => "Replace the call with an expression rule or configure a function stand-in under Plug-ins.",
        _ if key.starts_with("has record-level") => "Set up Record-Level Security before granting access.",
        _ => "Open the object in {designer} and correct the definition before deployment.",
    };
    text.replace("{designer}", designer)
}

/// Functions and steps a package uses that Papillon can't run yet.
pub fn gaps(objects: &[Object]) -> Vec<(Object, String)> { gaps_with(objects, &HashSet::new()) }
/// Plug-in functions (lower case) and steps that have stand-ins here, so they aren't gaps.
pub fn standins(c: &mut Conn) -> Result<HashSet<String>> { Ok(c.query("select name from pp_plugin union select 'a!'||name from pp_component union select name from pp_component", &[])?.iter().map(|r| r.get(0)).collect()) }
/// What the objects use that Papillon can't run, apart from plug-ins with a stand-in.
pub fn gaps_with(objects: &[Object], covered: &HashSet<String>) -> Vec<(Object, String)> {
    let mut out = vec![];
    for o in objects {
        let mut src: Vec<String> = ["definition", "expression", "listExpr"].iter().filter_map(|k| o.data[k].as_str().map(Into::into)).collect();
        let mut miss = BTreeSet::new();
        if o.kind == "connectedSystem" && o.data["type"].as_str().is_some_and(|t| t.starts_with("plugin.")) { miss.insert("requires a connected system plug-in".into()); }
        if o.kind == "aiSkill" && o.xml.contains("remoteDesignObject") { miss.insert("requires a remote AI skill".into()); }
        if o.kind == "portal" && o.data["pages"].as_array().is_some_and(Vec::is_empty) { miss.insert("has no portal pages".into()); }
        if o.kind == "processModel" {
            match papillon_process::parse(&o.xml) {
                Ok(m) => for n in &m.nodes {
                    if n.rules.iter().any(|r| r.to == -1) {
                        miss.insert(if m.implicit_end(n).is_some() { "has an implicit end path" } else { "has an unset gateway destination" }.into());
                    }
                    if n.recurring && n.repeat.is_none() { miss.insert("has a step that starts again on a schedule. Papillon can't read when that ends, so it starts the step once. Set how often and until when under Start and repeat".into()); }
                    if crate::plugins::step(&n.kind).is_none() && !STEPS.contains(&n.kind.as_str()) && !covered.contains(&n.kind) { miss.insert(format!("uses the “{}” step ({})", papillon_process::model::kind_label(&n.kind), n.kind)); }
                    src.extend(n.params.iter().map(|p| p.expr.clone()).chain(n.outputs.iter().map(|x| x.expr.clone())).chain(n.form.iter().map(|f| f.expression.clone())));
                },
                Err(e) => { miss.insert(e.to_string()); }
            }
        }
        if o.kind == "integration" && o.data["type"].as_str().is_some_and(|t| !t.is_empty() && t != "system.http" && t != "papillon.ai") { miss.insert(format!("calls a {} integration", o.data["type"].as_str().unwrap_or(""))); }
        if o.data["recordSecurity"] == true && o.data["rowSecurity"].as_array().is_none_or(|a| a.is_empty()) { miss.insert("has record-level security rules. Papillon can't read them, so it shows these records to administrators only until rules are added under Record-Level Security".into()); }
        for e in src { if e.trim().is_empty() { continue } match papillon_expr::parse(&e) { Err(x) => { miss.insert(format!("has an expression that can't be read: {x}")); } Ok(t) => papillon_expr::parser::walk(&t, &mut |x| if let Some(f) = unknown(&x.kind) { if !covered.contains(&f.trim_end_matches("()").to_lowercase()) { miss.insert(format!("uses {f}")); } } else { for (c, k) in idle(&x.kind) { miss.insert(format!("sets {k} on a!{c}(), which has no effect here")); } }) } }
        out.extend(miss.into_iter().map(|m| (o.clone(), m)));
    }
    out
}
const STEPS: &[&str] = &[
    "appian.system.smart-services.complete-task-2", "appian.system.smart-services.constant-update",
    "a!cancelProcess", "a!moveFolder", "a!editFolderProperties", "a!exportProcessReportToExcel", "a!exportProcessReportToCSV",
    "a!writeToMultipleDataStoreEntities", "a!syncRecords", "a!reactivateUser", "a!incrementConstant", "a!executeStoredProcedureOnSave", "a!exportDataStoreEntityToExcel", "a!exportDataStoreEntityToCSV",
    "appian.system.smart-services.post-custom-event-to-feed-5", "appian.system.smart-services.post-comment-to-feed-2", "internal3.createGroup", "internal.adduser", "internal2.deactivateuser", "internal2.changeusertype", "internal.9", "internal2.movedocument", "internal2.deletedocument", "internal2.deletefolder", "core.0", "core.1", "core.2", "core.3", "core.4", "core.5", "core.7", "internal.16", "internal.17", "internal.38", "internal.19", "papillon.receive-message", "papillon.send-message", "papillon.remove-group-members", "papillon.update-user-profile", "papillon.change-user-groups", "internal2.lockdocument", "internal2.unlockdocument", "internal2.setgroupattributes", "a!editGroup", "a!deleteGroup", "a!addAdminsToGroup", "a!removeGroupAdmins", "papillon.edit-document-properties", "papillon.create-knowledge-center", "papillon.generate-pdf", "papillon.generate-docx", "papillon.generate-text",  "internal.sendemail", "internal.sendemail2", "internal3.sendemail3", "internal3.integration", "internal3.write_records_to_source", "internal3.write_records_to_source_23r3", "internal3.delete_records_from_source", "internal3.delete_records_from_source_23r4", "appian.system.smart-services.write-to-data-store", "appian.system.smart-services.delete-from-data-store", "appian.system.smart-services.start-process-2"];
const OTHER: &[&str] = &["queryprocessanalytics", "localvariables", "foreach", "match", "save", "refreshvariable", "queryrecordtype", "queryentity", "queryrecordbyidentifier", "writerecords", "deleterecords", "writetodatastoreentity", "writetomultipledatastoreentities", "syncrecords", "deletefromdatastoreentities", "startprocess", "sendmessage", "sendemail", "submituploadedfiles", "createfolder", "movedocument", "deletedocument", "deletefolder", "createknowledgecenter", "editdocumentproperties", "lockdocument", "unlockdocument", "deleteknowledgecenter", "movefolder", "editfolderproperties", "editknowledgecenterproperties", "cancelprocess", "completetask", "isusermemberofgroup", "getgroupattribute", "groupmembers", "groupsbyname", "decisiondesigner_cache", "sectionlayoutcolumns"];
const PLATFORM: &[&str] = &["if", "and", "or", "choose", "load", "with", "override_exception_appian_internal", "getprocessmodelemail", "user", "group", "document", "isusermemberofgroup", "getdistinctusers", "topeople", "isusernametaken"];
/// Component settings the server uses itself, or works out by name, so the page's code never mentions them.
/// Forms never move the cursor by themselves, so skipAutoFocus is already met. The last two only make Appian faster.
const SERVER_SETTINGS: &[&str] = &["rootfolder", "roworderfield", "rootgroup", "navigationvalue", "navigationsaveinto", "hideusers", "pathvalue", "showintervalswithnodata", "trend", "secondarymeasure", "targetlocation", "searchfields", "exportwhen", "selectionrequired", "selectionrequiredmessage", "masked", "groupfilter", "filenames", "pagesize", "initialsorts", "userfilters", "sortfield", "primarygrouping", "secondarygrouping", "xaxismeasure", "yaxismeasure", "xaxismin", "xaxismax", "yaxismin", "yaxismax", "showallancestors", "nodeconfigs", "pathvalue", "nextlevelvalues", "firstcolumnvalues", "nextcolumnvalues", "config", "processmodel", "processparameters", "recordidentifier", "operations", "actors", "paginginfo", "changedfields", "eventdata", "secondarysorts", "disablerowselectionwhen", "columnconfigs", "connectedsystem", "datalimit", "folderfilter", "measures", "pagingsaveinto", "suggestfunction", "recaptchasaveinto", "refreshalways", "refreshinterval", "refreshonreferencedvarchange", "refreshonvarchange", "skipvalidation", "sizelimit", "skipautofocus", "loaddataasync", "securityondemand"];
/// Settings given to interface components that nothing here reads: (component, setting).
fn idle(k: &papillon_expr::ExprKind) -> Vec<(&'static str, String)> {
    use papillon_expr::{eval, ExprKind::*};
    static DRAWN: std::sync::OnceLock<HashSet<String>> = std::sync::OnceLock::new();
    let Call(c, args) = k else { return vec![] };
    let name = match &c.kind { Name(d, n) if d == "a" => n.as_str(), Ref(id) => eval::sysrule(id).unwrap_or(""), _ => "" };
    let Some(component) = eval::component_name(name) else { return vec![] };
    let drawn = DRAWN.get_or_init(|| ["core.js", "render.js", "run.js", "styled.js"].iter().flat_map(|f| crate::http::script(f).split(|c: char| !c.is_ascii_alphanumeric() && c != '_')).filter(|w| w.len() > 1).map(str::to_ascii_lowercase).collect());
    args.iter().filter_map(|a| a.name.as_ref()).filter(|n| { let l = n.to_ascii_lowercase(); !drawn.contains(&l) && !SERVER_SETTINGS.contains(&l.as_str()) }).map(|n| (component, n.clone())).collect()
}
fn unknown(k: &papillon_expr::ExprKind) -> Option<String> {
    use papillon_expr::{eval, functions, ExprKind::*};
    let Call(c, _) = k else { return None };
    let a = |n: &str| { let l = n.to_lowercase(); (eval::component_name(n).is_none() && eval::builder(n).is_none() && !OTHER.contains(&l.as_str()) && !l.starts_with("dd_") && !functions::known(&format!("a!{l}"))).then(|| format!("a!{n}()")) };
    match &c.kind {
        Name(d, n) if d == "a" => a(n),
        Ref(id) => a(eval::sysrule(id)?),
        Name(d, n) if d == "fn" || d.is_empty() => { let l = n.to_lowercase(); (!functions::known(&l) && !PLATFORM.contains(&l.as_str())).then(|| format!("{n}()")) }
        _ => None,
    }
}
fn skip_ref(id: &str) -> bool { id.starts_with("SYSTEM_") || id.is_empty() }
/// References that nothing in the package or this environment satisfies.
pub fn missing(o: &Object, have: &dyn Fn(&str) -> bool) -> Vec<String> {
    let refs = |src: &str| refs::references(src).into_iter().map(|r| {
        if r.starts_with("urn:appian:record-") { r.rsplit(':').next().unwrap_or("").split('/').next().unwrap_or("").to_string() } else { r }
    });
    let mut v: Vec<String> = ["definition", "expression"].iter().filter_map(|k| o.data[k].as_str()).flat_map(refs).collect();
    if let Some(c) = o.data["connectedSystem"].as_str() { v.push(c.into()) }
    if o.kind == "processModel" {
        if let Ok(m) = papillon_process::parse(&o.xml) {
            for pv in m.pvs {
                if pv.ty.starts_with("{urn:com:appian:types:") {
                    v.push(pv.ty.trim_end_matches("?list").to_owned());
                }
            }
            for form in m.start_form.into_iter().chain(m.nodes.iter().filter_map(|n| n.form.clone())) {
                v.extend(form.interface);
                v.extend(refs(&form.expression));
                for (_, expr) in form.inputs { v.extend(refs(&expr)); }
            }
            for n in m.nodes {
                if let Some(sub) = n.sub { v.push(sub.model) }
                for p in n.params {
                    v.extend(refs(&p.expr));
                    if p.expr.trim().is_empty() && p.ty.rsplit('}').next() == Some("OutboundIntegration") {
                        if let Some(id) = p.value.as_str() { v.push(id.to_owned()) }
                    }
                }
                for p in n.outputs { v.extend(refs(&p.expr)); }
            }
        }
    }
    v.retain(|r| !skip_ref(r) && !have(r));
    v.sort(); v.dedup(); v
}

pub struct Outcome { pub summary: J, pub log: String, pub failed: usize }

/// Checks a package, and with `go` also imports it. Each object succeeds or fails on its own.
#[allow(clippy::too_many_arguments)]
pub fn run(app: &App, c: &mut Conn, pkg: &[u8], custom: Option<&str>, user: &str, go: bool, id: &str, extra: Vec<(String,String)>, approved: Option<&str>) -> Result<Outcome> {
    let mut p = papillon_package::read(pkg)?;
    if p.files.contains_key(papillon_package::ADMIN_SETTINGS) && !crate::auth::load(c, user)?.is_some_and(|u| u.admin() && !u.must_change) {
        bail!("Only an active administrator can deploy admin console settings")
    }
    let mut console = settings::inspect(&app.cfg, c, &p)?;
    if approved.is_some_and(|x| x != seen(&console.iter().map(settings::Change::row).collect())) {
        bail!("The admin console settings here changed right after the approval. Send the package again")
    }
    let tests = p.files.remove(papillon_package::RULE_TESTS).map(|bytes| read_tests(&bytes)).transpose()?.unwrap_or_default();
    let ic = match custom { Some(t) => icf::parse(t).map_err(|b| anyhow::anyhow!("The customization file has mistakes: {}", b.join("; ")))?, None => icf::Icf::default() };
    let mut unmapped = vec![];
    for o in p.objects.iter_mut().filter(|o| o.kind == "datatype") {
        // The mapping belongs to this environment, so a later import without the file keeps it
        let kept: Option<String> = c.query_opt("select value from pp_override where uuid=$1 and key='TABLE'", &[&o.uuid])?.and_then(|r| r.get(0));
        let given = ic.get("datatype", &o.uuid, "TABLE");
        let Some(table) = given.map(str::to_string).or(kept.filter(|_| o.data["table"].is_null())) else { continue };
        match object::map_table(o, &table) {
            Ok(mapped) => *o = mapped,
            Err(e) => unmapped.push((o.name.clone(), o.uuid.clone(), format!("Table mapping: {e:#}"))),
        }
    }
    if let Some(b) = p.files.get("META-INF/plugins.txt") {
        if std::str::from_utf8(b).map_or(true, |t| t.contains('\0')) { bail!("Expected plain UTF-8 text in plugins.txt") }
    }
    let reg = app.store.fresh(c)?;
    // A constant whose value differs per environment keeps the one it has here, unless the customization file gives another
    let (mut kept, mut replaced) = (HashSet::new(), vec![]);
    for o in p.objects.iter_mut().filter(|o| o.kind == "constant" && ic.get("content", &o.uuid, "VALUE").is_none()) {
        let Some(here) = reg.get(&o.uuid).filter(|x| x.kind == "constant" && x.data["value"] != o.data["value"]) else { continue };
        if o.data["environmentSpecific"] != true && c.query_opt("select 1 from pp_override where uuid=$1 and key='VALUE'", &[&o.uuid])?.is_none() { continue }
        if let Some(x) = object::keep_value(o, &here.object()) { *o = x; kept.insert(o.uuid.clone()); }
        else { replaced.push((o.name.clone(), o.uuid.clone())) }
    }
    let uuids: HashSet<&str> = p.objects.iter().map(|o| o.uuid.as_str()).collect();
    let have = |r: &str| uuids.contains(r) || reg.get(r).is_some();
    let (mut errors, mut warnings, mut log) = (vec![], vec![], vec![]);
    let mut bad: HashSet<String> = HashSet::new();
    for (name, uuid, why) in unmapped { bad.insert(uuid.clone()); errors.push(json!({ "errorMessage": why, "objectName": name, "objectUuid": uuid })) }
    for x in &p.problems { (if x.error { &mut errors } else { &mut warnings }).push(json!({ if x.error { "errorMessage" } else { "warningMessage" }: x.message, "objectName": x.name, "objectUuid": x.uuid })) }
    let (wrong, unused) = icf::check(&ic, &p.objects);
    if !wrong.is_empty() { bail!("The customization file has mistakes: {}", wrong.join("; ")) }
    for (name, uuid) in replaced { warnings.push(json!({ "warningMessage": "Its type changed, so the value set for this environment can't be kept. Check the new value, or give one in the customization file", "objectName": name, "objectUuid": uuid })) }
    for m in unused { warnings.push(json!({ "warningMessage": format!("Customization file: {m}"), "objectName": "", "objectUuid": J::Null })) }
    let record_tables: HashSet<_> = p.objects.iter().filter(|o| o.kind == "recordType" && o.data["sourceType"] == "RDBMS_TABLE")
        .filter_map(|o| Some(o.data["source"].as_str()?.split_once('@')?.0.to_lowercase())).collect();
    for o in &p.objects {
        if o.kind == "datatype" && o.data["table"].is_null() && o.name.contains('_') {
            let compact = o.name.replace('_', "").to_lowercase();
            let joined = p.objects.iter().any(|r| r.kind == "recordType" && r.data["source"].as_str().is_some_and(|x| x.split('@').next().unwrap_or("").eq_ignore_ascii_case(&compact)) && crate::records::alike(&r.data, &o.data));
            if !joined && record_tables.contains(&compact) && !record_tables.contains(&o.name.to_lowercase()) {
                let message = format!("This data type uses {} but a record uses {compact}. If they share rows, verify the columns and permissions, then set datatype.{}.TABLE={compact} in the import customization file. Existing rows are not moved.", o.name.to_lowercase(), o.uuid);
                warnings.push(json!({"warningMessage": message, "objectName":o.name, "objectUuid":o.uuid}));
            }
        }
        for m in missing(o, &have) { warnings.push(json!({ "warningMessage": format!("Refers to an object that isn't in this package or environment: {m}. Import the missing dependency or replace its reference."), "objectName": o.name, "objectUuid": o.uuid })) }
        // The same package may rename the object that has the name now
        let free = |x: &store::Obj| p.objects.iter().any(|y| y.uuid == x.uuid && !y.name.eq_ignore_ascii_case(&o.name));
        let leaves = |x: &store::Obj| p.objects.iter().any(|y| y.uuid == x.uuid && y.data["urlStub"] != o.data["urlStub"]);
        if o.kind == "site" { if let Some(x) = o.data["urlStub"].as_str().and_then(|u| reg.named_site(u)).filter(|x| x.uuid != o.uuid && !leaves(x)) {
            errors.push(json!({ "errorMessage": format!("The site {} already has the address {}", x.name, o.data["urlStub"].as_str().unwrap_or("")), "objectName": o.name, "objectUuid": o.uuid })); bad.insert(o.uuid.clone());
        } }
        if reg.named(&o.kind, &o.name).is_some_and(|x| x.uuid != o.uuid && x.kind == o.kind && !free(&x)) && matches!(o.kind.as_str(), "rule" | "interface" | "constant" | "decision" | "integration" | "group" | "recordType") { errors.push(json!({ "errorMessage": format!("A different {} named {} already exists here", o.kind, o.name), "objectName": o.name, "objectUuid": o.uuid })); bad.insert(o.uuid.clone()); }
    }
    let mut addresses = HashSet::new();
    for o in p.objects.iter().filter(|o| o.kind == "site") {
        let Some(at) = o.data["urlStub"].as_str() else { continue };
        if !addresses.insert(at.to_lowercase()) { errors.push(json!({ "errorMessage": format!("Another site in this package has the address {at} too"), "objectName": o.name, "objectUuid": o.uuid })); bad.insert(o.uuid.clone()); }
    }
    // A name or address is only free if the object that gives it up is imported too
    loop {
        let stays = |x: &store::Obj, o: &Object| x.uuid != o.uuid && x.kind == o.kind && bad.contains(&x.uuid);
        let clash = p.objects.iter().filter(|o| !bad.contains(&o.uuid)).find(|o| match o.kind.as_str() {
            "rule" | "interface" | "constant" | "decision" | "integration" | "group" | "recordType" => reg.named(&o.kind, &o.name).is_some_and(|x| stays(&x, o)),
            "site" => o.data["urlStub"].as_str().and_then(|u| reg.named_site(u)).is_some_and(|x| stays(&x, o)),
            _ => false,
        });
        let Some(o) = clash else { break };
        errors.push(json!({ "errorMessage": "The object that has this name or address here was going to change it, but can't be imported", "objectName": o.name, "objectUuid": o.uuid }));
        bad.insert(o.uuid.clone());
    }
    for (o, twin) in twins(&p, &reg, &bad) {
        errors.push(json!({ "errorMessage": format!("It would have the same {} as {twin}. Rename one of them", if o.kind == "site" { "address" } else { "name" }), "objectName": o.name, "objectUuid": o.uuid }));
        bad.insert(o.uuid.clone());
    }
    let mode = app.cfg.effective(c, "ui.terminology")?;
    for (o, m) in gaps_with(&p.objects, &standins(c)?) { warnings.push(json!({ "warningMessage": format!("This object {m}. {}", advice(&m, &mode)), "objectName": o.name, "objectUuid": o.uuid })) }
    let total = p.objects.len() + p.problems.iter().filter(|x| x.error).count();
    let (mut ok, mut skipped) = (0, 0);
    // Scripts commit before the objects. Don't change the database for a package that can't import cleanly
    if go && !(p.scripts.is_empty() && extra.is_empty()) {
        if let Some(key) = settings::invalid(&console) { bail!("Invalid setting {key}. Database scripts were not run") }
        if !errors.is_empty() { bail!("This package has errors, so its database scripts were not run. Fix the errors and deploy again") }
    }
    let scripts = crate::scripts::apply(c, id, user, go, &p, extra)?;
    for row in &scripts {
        log.push(format!("SQL      {}  {}  {}", row["status"].as_str().unwrap(), row["fileName"].as_str().unwrap(), row["sha256"].as_str().unwrap()));
    }
    if go { c.batch_execute("begin")? }
    for o in &p.objects {
        if bad.contains(&o.uuid) { log.push(format!("FAILED   {:<16} {}: see the errors", o.kind, o.name)); continue }
        let settings = ic.entries.keys().any(|(_, u)| *u == o.uuid);
        // Only the XML tells: Designer can change an object without giving it another package version UUID
        let mut same = reg.get(&o.uuid).is_some_and(|x| x.kind == o.kind && x.xml == o.xml);
        // Re-importing the same XML upgrades a previously unreadable policy.
        if same && o.kind == "constant" && o.data["type"].as_str().is_some_and(|t| t.trim_end_matches("?list").ends_with("UserOrGroup")) {
            same = reg.get(&o.uuid).is_some_and(|x| x.xml != o.xml || x.data["value"] == o.data["value"]);
        }
        if same && o.kind == "recordType" {
            same = reg.get(&o.uuid).is_some_and(|x| x.data["actions"] == o.data["actions"] && x.data["eventRelationship"] == o.data["eventRelationship"] && x.data["rowSecurity"] == o.data["rowSecurity"] && x.data["recordSecurity"] == o.data["recordSecurity"]);
        }
        if same && o.kind == "document" {
            let dir = format!("content/{}/", o.uuid);
            if let Some((path, bytes)) = p.files.iter().find(|(k, _)| k.starts_with(&dir)) {
                let ext = path.rsplit_once('.').map_or("", |x| x.1);
                same = crate::documents::matches(c, &o.uuid, ext, bytes)?;
            }
        }
        let cases = tests.get(&o.uuid).filter(|_| matches!(o.kind.as_str(), "rule" | "decision"));
        if same && !settings && !ic.force_update() {
            if let Some(data) = cases {
                // Test-only changes must not create an object version.
                let update = if go { import_tests(c, &o.uuid, data) } else { test_change(c, &o.uuid, data) };
                match update {
                    Ok(TestChange::Import) => {
                        log.push(format!("TESTS    {}: saved cases changed", o.name));
                        ok += 1;
                        continue
                    }
                    Ok(TestChange::Local) => log.push(format!("TESTS    {}: kept local test cases", o.name)),
                    Ok(TestChange::Same) => {}
                    Err(e) => { if go { let _ = c.batch_execute("rollback"); } return Err(e) }
                }
            }
            // Dependency files can change without an application XML revision.
            if go && o.kind == "application" {
                if let Err(e) = save_plugins(c, &o.uuid, &p) { let _ = c.batch_execute("rollback"); return Err(e) }
            }
            skipped += 1; log.push(format!("SKIPPED  {:<16} {}: no changes", o.kind, o.name)); continue }
        if !go { ok += 1; continue }
        c.batch_execute("savepoint o")?;
        // Access changes an import brings show in Design changes like a Designer save's
        let audited = import_one(app, c, o, &ic, &p, user).and_then(|mut notes| {
            if kept.contains(&o.uuid) { notes.push("kept the value it has here".into()) }
            if let Some(data) = cases {
                match import_tests(c, &o.uuid, data)? {
                    TestChange::Import => notes.push("imported test cases".into()),
                    TestChange::Local => notes.push("kept local test cases".into()),
                    TestChange::Same => {}
                }
            }
            let Some(before) = reg.get(&o.uuid).filter(|x| x.kind == o.kind) else { return Ok(notes) };
            let areas = crate::studio::security_areas(&o.kind, &before.data, &o.data);
            if !areas.is_empty() {
                let version: i32 = c.query_one("select version from pp_object where uuid=$1", &[&o.uuid])?.get(0);
                store::audit(&mut **c, user, "security-change", &o.uuid, &format!("Version {version} ({}), package import", areas.join(", ")))?;
            }
            Ok(notes)
        });
        match audited {
            Ok(notes) => { c.batch_execute("release savepoint o")?; ok += 1; log.push(format!("IMPORTED {:<16} {}{}", o.kind, o.name, if notes.is_empty() { String::new() } else { format!(" ({})", notes.join(", ")) })) }
            Err(e) => { c.batch_execute("rollback to savepoint o")?; bad.insert(o.uuid.clone()); errors.push(json!({ "errorMessage": format!("{e:#}"), "objectName": o.name, "objectUuid": o.uuid })); log.push(format!("FAILED   {:<16} {}: {e:#}", o.kind, o.name)) }
        }
    }
    if go {
        if let Err(e) = clashes(c, &p, &reg, &bad) { let _ = c.batch_execute("rollback"); return Err(e) }
        if let Err(e) = tables(c, &p, &mut log, &mut warnings, user) { let _ = c.batch_execute("rollback"); return Err(e) }
        if let Err(e) = settings::apply(&app.cfg, c, &mut console, user, id) { let _ = c.batch_execute("rollback"); return Err(e) }
    }
    let (counts, settings_failed) = settings::report(&console, &mut errors, &mut warnings, &mut log, go);
    let failed = total - ok - skipped;
    if go {
        let mut detail = format!("{ok} imported, {skipped} skipped, {failed} failed");
        if !console.is_empty() {
            detail.push_str(&format!(". Admin console settings: {} imported, {} skipped, {settings_failed} failed", counts["imported"], counts["skipped"]));
        }
        if let Err(e) = store::audit(&mut **c, user, "import", "", &detail) {
            c.batch_execute("rollback")?;
            return Err(e)
        }
        c.batch_execute("commit")?;
        app.store.fresh(c)?;
    }
    for e in &errors { log.push(format!("ERROR    {}: {}", e["objectName"].as_str().unwrap_or(""), e["errorMessage"].as_str().unwrap_or(""))) }
    for e in &warnings { log.push(format!("WARNING  {}: {}", e["objectName"].as_str().unwrap_or(""), e["warningMessage"].as_str().unwrap_or(""))) }
    let count = json!({ "total": total, "imported": ok, "failed": failed, "skipped": skipped });
    let problems = json!({ "totalErrors": errors.len(), "totalWarnings": warnings.len(), "errors": errors, "warnings": warnings });
    let mut summary = if go { json!({ "objects": count, "adminConsoleSettings": counts, "problems": problems }) } else { json!({ "objectsExpected": count, "adminConsoleSettingsExpected": counts, "problems": problems }) };
    if !console.is_empty() { summary["settingChanges"] = console.iter().map(settings::Change::row).collect(); }
    summary["databaseScripts"] = json!(scripts);
    Ok(Outcome { summary, log: log.join("\n"), failed: failed + settings_failed })
}
/// What an object's name must differ from: functions and values share one set of names, and sites go by address.
fn place(kind: &str, name: &str, data: &J) -> Option<(&'static str, String)> {
    Some((match kind {
        "rule" | "interface" | "constant" | "decision" | "integration" => "callable",
        "group" => "group", "recordType" => "recordType",
        "site" => return data["urlStub"].as_str().map(|u| ("site", u.to_lowercase())),
        _ => return None,
    }, name.to_lowercase()))
}
/// New or renamed objects that would share a name or address with another once this package is in. Known before anything,
/// database scripts included, is changed.
fn twins<'a>(p: &'a Package, reg: &store::Registry, bad: &HashSet<String>) -> Vec<(&'a Object, String)> {
    let comes: Vec<_> = p.objects.iter().filter(|o| !bad.contains(&o.uuid)).filter_map(|o| Some((o, place(&o.kind, &o.name, &o.data)?))).collect();
    if comes.is_empty() { return vec![] }
    let ids: HashSet<&str> = comes.iter().map(|(o, _)| o.uuid.as_str()).collect();
    let mut taken = std::collections::HashMap::new();
    for kind in ["rule", "interface", "constant", "decision", "integration", "group", "recordType", "site"] {
        for x in reg.of(kind).iter().filter(|x| !ids.contains(x.uuid.as_str())) { if let Some(at) = place(&x.kind, &x.name, &x.data) { taken.insert(at, x.name.clone()); } }
    }
    // Those that keep the place they have go first, so the newcomer gets the error
    let (stay, new): (Vec<_>, Vec<_>) = comes.into_iter().partition(|(o, at)| reg.get(&o.uuid).and_then(|x| place(&x.kind, &x.name, &x.data)).as_ref() == Some(at));
    for (o, at) in stay { taken.entry(at).or_insert_with(|| o.name.clone()); }
    let mut out = vec![];
    for (o, at) in new {
        match taken.entry(at) {
            std::collections::hash_map::Entry::Occupied(x) => out.push((o, x.get().clone())),
            std::collections::hash_map::Entry::Vacant(x) => { x.insert(o.name.clone()); }
        }
    }
    out
}
/// Objects may trade names and addresses within a package. If the one that had to give its up failed, or somebody took it
/// meanwhile, two would share it and one couldn't be reached, so nothing is imported.
fn clashes(c: &mut Conn, p: &Package, was: &store::Registry, bad: &HashSet<String>) -> Result<()> {
    let callable = ["rule", "interface", "constant", "decision", "integration"];
    for o in p.objects.iter().filter(|o| !bad.contains(&o.uuid)) {
        let old = was.get(&o.uuid);
        let twin = if o.kind == "site" {
            let Some(at) = o.data["urlStub"].as_str() else { continue };
            if old.is_some_and(|x| x.data["urlStub"] == o.data["urlStub"]) { continue }
            c.query_opt("select name from pp_object where kind='site' and not deleted and uuid<>$1 and lower(data->>'urlStub')=lower($2) limit 1", &[&o.uuid, &at])?
        } else {
            let kinds: Vec<&str> = if callable.contains(&o.kind.as_str()) { callable.to_vec() } else if matches!(o.kind.as_str(), "group" | "recordType") { vec![&o.kind] } else { continue };
            if old.is_some_and(|x| x.name.eq_ignore_ascii_case(&o.name)) { continue }
            c.query_opt("select name from pp_object where kind=any($1) and not deleted and uuid<>$2 and lower(name)=lower($3) limit 1", &[&kinds, &o.uuid, &o.name])?
        };
        if let Some(t) = twin { bail!("Nothing was imported: {} would have the same {} as {}, which this import couldn't change", o.name, if o.kind == "site" { "address" } else { "name" }, t.get::<_, String>(0)) }
    }
    Ok(())
}
fn read_tests(bytes: &[u8]) -> Result<BTreeMap<String, J>> {
    if bytes.len() > 32 << 20 { bail!("The saved rule tests in this package are too large") }
    let suites: BTreeMap<String, J> = serde_json::from_slice(bytes).context("Invalid saved rule tests")?;
    for (id, data) in &suites {
        if !data["cases"].as_array().is_some_and(|a| a.iter().all(J::is_object)) || serde_json::to_vec(data)?.len() > 2 << 20 {
            bail!("Invalid or oversized test cases for {id}")
        }
    }
    Ok(suites)
}

#[test]
fn test_metadata_requires_a_list_of_cases_per_rule() {
    assert!(read_tests(br#"{"r":{"cases":[{"name":"Zero"}]}}"#).is_ok());
    assert!(read_tests(br#"{"r":{"cases":null}}"#).is_err());
    assert!(read_tests(br#"{"r":{"cases":[1]}}"#).is_err());
}

// A local save (including clearing all cases) takes ownership of the suite.
enum TestChange { Import, Local, Same }

fn test_change(c: &mut Conn, id: &str, data: &J) -> Result<TestChange> {
    let row = c.query_opt("select data=$2,imported from pp_test where uuid=$1", &[&id, data])?;
    Ok(match row {
        Some(r) if r.get::<_, bool>(0) => TestChange::Same,
        Some(r) if !r.get::<_, bool>(1) => TestChange::Local,
        _ => TestChange::Import,
    })
}

fn import_tests(c: &mut Conn, id: &str, data: &J) -> Result<TestChange> {
    let changed = c.execute("insert into pp_test(uuid,data,imported) values ($1,$2,true)
        on conflict (uuid) do update set data=excluded.data where pp_test.imported and pp_test.data<>excluded.data", &[&id, data])?;
    if changed == 0 { return test_change(c, id, data) }
    Ok(TestChange::Import)
}

// Keep package requirements separate from editable XML and never install code.
fn save_plugins(c: &mut Conn, id: &str, p: &Package) -> Result<()> {
    let key = format!("app-plugins.{id}");
    if let Some(bytes) = p.files.get("META-INF/plugins.txt") {
        let text = std::str::from_utf8(bytes).context("Expected UTF-8 in plugins.txt")?;
        if text.contains('\0') { bail!("Unexpected zero byte in plugins.txt") }
        c.execute("insert into pp_setting(key,value) values ($1,$2) on conflict(key) do update set value=excluded.value", &[&key, &json!(text)])?;
    } else {
        c.execute("delete from pp_setting where key=$1", &[&key])?;
    }
    Ok(())
}

fn import_one(app: &App, c: &mut Conn, o: &Object, ic: &icf::Icf, p: &Package, user: &str) -> Result<Vec<String>> {
    let mut notes = vec![];
    let mut o = o.clone();
    if o.kind == "application" { save_plugins(c, &o.uuid, p)?; }
    if o.kind == "constant" {
        if let Some(v) = ic.get("content", &o.uuid, "VALUE") {
            let list = o.data["type"].as_str().is_some_and(|t| t.ends_with("?list"));
            let vals = if v.is_empty() { vec![] } else if list { v.split(',').map(|s| s.trim().to_string()).collect() } else { vec![v.to_string()] };
            let xml = object::apply(&o, &object::Change { value: Some(vals), ..Default::default() })?;
            o = papillon_package::parse_object(&o.path, &xml)?;
            store::set_override(&mut **c, app.cfg.get("secret.key"), &o.uuid, "VALUE", Some("set"))?;
            notes.push("value from customization file".into());
        }
    }
    if o.kind == "datatype" {
        if let Some(table) = ic.get("datatype", &o.uuid, "TABLE") {
            store::set_override(&mut **c, app.cfg.get("secret.key"), &o.uuid, "TABLE", Some(table))?;
            notes.push("table from customization file".into());
        }
    }
    if o.kind == "connectedSystem" {
        for (k, v) in ic.entries.get(&("connectedSystem".into(), o.uuid.clone())).into_iter().flatten().filter(|(k, _)| icf::SYSTEM.contains(&k.as_str())) {
            store::set_override(&mut **c, app.cfg.get("secret.key"), &o.uuid, k, Some(v))?;
            notes.push(format!("{k} set"));
        }
    }
    if o.kind == "document" {
        let dir = format!("content/{}/", o.uuid);
        if let Some((path, b)) = p.files.iter().find(|(k, _)| k.starts_with(&dir)) {
            let ext = path.rsplit_once('.').map_or("", |x| x.1);
            crate::documents::import(&app.cfg, c, &o, ext, b, user)?;
        } else { notes.push("its file isn't in the package".into()) }
    }
    store::save_as(&mut **c, &o, user, None, store::Publication::Import(&mut notes))?;
    Ok(notes)
}
/// Creates tables for imported record types and data stores, so apps can run straight away.
fn tables(c: &mut Conn, p: &Package, log: &mut Vec<String>, warnings: &mut Vec<J>, user: &str) -> Result<()> {
    let reg = Store::default().fresh(c)?;
    let mut ts: BTreeMap<String, Table> = BTreeMap::new();
    for o in &p.objects {
        let Some(x) = reg.get(&o.uuid) else { continue };
        let found: Vec<Table> = match o.kind.as_str() { "recordType" => Table::record(&reg, &x).into_iter().collect(), "dataStore" => x.data["entities"].as_array().into_iter().flatten().filter_map(|e| Table::entity(&reg, &format!("{}@{}", e["uuid"].as_str()?, x.uuid)).ok()).collect(), _ => vec![] };
        for t in found { t.ensure_events(&mut **c)?; ts.entry(t.name.clone()).and_modify(|h| for k in &t.cols { if !h.cols.iter().any(|y| y.column == k.column) { h.cols.push(k.clone()) } }).or_insert(t); }
    }
    for t in ts.values() {
        c.batch_execute("savepoint t")?;
        match t.ensure(&mut **c) { Ok(d) => { c.batch_execute("release savepoint t")?; log.extend(d.into_iter().map(|d| format!("DATABASE {d}"))) } Err(e) => { c.batch_execute("rollback to savepoint t")?; warnings.push(json!({ "warningMessage": format!("Its database table wasn't changed to match: {e}"), "objectName": t.name, "objectUuid": J::Null })) } }
    }
    // Custom record fields are worked out for the records already there, once the import is committed
    for o in p.objects.iter().filter(|o| o.kind == "recordType" && o.data["fields"].as_array().is_some_and(|f| f.iter().any(|f| f["custom"] == true))) {
        c.execute("insert into pp_job(kind,payload,run_at) values ('recalc',$1,now())", &[&serde_json::json!({ "recordType": o.uuid, "by": user })])?;
    }
    for o in p.objects.iter().filter(|o| o.kind == "recordType" && !o.data["constraints"].is_null()) {
        if let Some(x) = reg.get(&o.uuid) {
            Table::record(&reg, &x)?.constrain(&mut **c, &reg).with_context(|| format!("Constraints for {}", x.name))?;
        }
    }
    Ok(())
}

/// Include the live membership just as it would appear in an export.
fn export_object(c: &mut Conn, reg: &Registry, o: &store::Obj, visible: &impl Fn(&store::Obj) -> bool) -> Result<Object> {
    let u = &o.uuid;
    let mut x = o.object();
    if o.kind == "application" {
        let m: Vec<(String, String)> = c.query("select uuid from pp_member where app=$1 order by uuid", &[u])?.iter()
            .filter_map(|r| reg.get(r.get(0))).filter(visible)
            .map(member).collect();
        let had: BTreeSet<&str> = o.data["objects"].as_array().into_iter().flatten().filter_map(|v| v["uuid"].as_str()).collect();
        if m.len() != had.len() || m.iter().any(|(_, u)| !had.contains(u.as_str())) { x.xml = papillon_package::new::set_members(&x, &m)? }
    }
    Ok(x)
}

/// An application's member as its XML lists it.
pub(crate) fn member(o: store::Obj) -> (String, String) { (if o.xml.contains("taskReportHaul") { "taskReport".into() } else { o.kind.clone() }, o.uuid.clone()) }

/// Compare exported definitions, including content, without running import or SQL.
pub fn compare(app: &App, bytes: &[u8]) -> Result<J> {
    let _slot = ImportSlot::take()?;
    let mut p = papillon_package::read(bytes)?;
    let tests = p.files.remove(papillon_package::RULE_TESTS).map(|bytes| read_tests(&bytes)).transpose()?.unwrap_or_default();
    if (p.objects.is_empty() && !p.files.contains_key(papillon_package::ADMIN_SETTINGS)) || p.problems.iter().any(|x| x.error) {
        return crate::http::deny(400, "Inspect the package first. It is empty or contains errors")
    }
    let mut c = app.pool.get()?;
    let reg = app.store.fresh(&mut c)?;
    let mut rows = BTreeMap::new();
    let mut members = BTreeSet::new();
    for o in &p.objects {
        let id = &o.uuid;
        let status = if let Some(local) = reg.get(id) {
            let target = export_object(&mut c, &reg, &local, &|_| true)?;
            if target.kind == "application" {
                for row in c.query("select uuid from pp_member where app=$1", &[id])? {
                    members.insert(row.get::<_, String>(0));
                }
            }
            let mut same = target.xml == o.xml && target.kind == o.kind;
            if same && o.kind == "document" {
                let prefix = format!("content/{id}/");
                same = match p.files.iter().find(|(path, _)| path.starts_with(&prefix)) {
                    Some((path, bytes)) => crate::documents::matches(&mut c, id, path.rsplit_once('.').map_or("", |x| x.1), bytes)?,
                    None => c.query_opt("select 1 from pp_document where id=$1", &[id])?.is_none(),
                };
            }
            if let Some(data) = tests.get(id).filter(|_| same && matches!(o.kind.as_str(), "rule" | "decision")) {
                // Import keeps local edits, so only imported cases can change.
                same = !matches!(test_change(&mut c, id, data)?, TestChange::Import);
            }
            if same { "UNCHANGED" } else { "CHANGED" }
        } else { "SOURCE_ONLY" };
        rows.insert(id.clone(), json!({"uuid":id,"kind":o.kind,"name":o.name,"status":status}));
    }
    for id in members {
        if let Some(o) = reg.get(&id).filter(|o| !o.xml.is_empty()) {
            rows.entry(id).or_insert_with(|| json!({"uuid":o.uuid,"kind":o.kind,"name":o.name,"status":"TARGET_ONLY"}));
        }
    }
    let mut result = json!({"objects":rows.into_values().collect::<Vec<_>>(),"problems":p.problems});
    preview_settings(app, &mut c, &p, &mut result)?;
    Ok(result)
}

fn preview_settings(app: &App, c: &mut Conn, p: &Package, summary: &mut J) -> Result<()> {
    let changes = settings::inspect(&app.cfg, c, p)?;
    if !changes.is_empty() { summary["settingChanges"] = changes.iter().map(settings::Change::row).collect(); }
    Ok(())
}

/// A held deployment may sit for days. Read current values when the reviewer opens it.
/// Approval sends `settingsSeen` back, so what is imported is what the reviewer saw.
pub fn pending_settings(app: &App, bytes: &[u8], summary: &mut J) {
    match look(app, bytes) {
        Ok(Some((changes, seen))) => { summary["settingChanges"] = changes; summary["settingsSeen"] = json!(seen) }
        Ok(None) => (),
        Err(e) => summary["settingChangesError"] = json!(format!("{e:#}")),
    }
}
fn look(app: &App, bytes: &[u8]) -> Result<Option<(J, String)>> {
    let _slot = ImportSlot::take()?;
    let p = papillon_package::read(bytes)?;
    let mut summary = json!({});
    preview_settings(app, &mut app.pool.get()?, &p, &mut summary)?;
    let changes = summary["settingChanges"].take();
    Ok((!changes.is_null()).then(|| { let hash = seen(&changes); (changes, hash) }))
}
fn seen(changes: &J) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(changes.to_string()))
}

pub struct Export { pub zip: Vec<u8>, pub icf: String, pub count: usize }
/// Packs applications (with their members) or single objects.
pub fn export(cfg: &crate::config::Config, c: &mut Conn, reg: &Registry, ids: &[String], selected: &[String], visible: impl Fn(&store::Obj) -> bool) -> Result<Export> {
    let mut want: Vec<String> = vec![];
    for i in ids {
        let o = reg.get(i).with_context(|| format!("There is no object with UUID {i}"))?;
        if o.kind == "application" { for r in c.query("select uuid from pp_member where app=$1", &[&i])? { want.push(r.get(0)) } }
        want.push(i.clone());
    }
    want.sort(); want.dedup();
    let mut objs = vec![];
    let mut files = BTreeMap::new();
    let mut inventories = BTreeSet::new();
    let mut tests = BTreeMap::new();
    for u in &want {
        let Some(o) = reg.get(u) else { continue };
        if o.xml.is_empty() || !visible(&o) { continue } // built-in groups exist everywhere
        if o.kind == "application" {
            let key = format!("app-plugins.{u}");
            if let Some(row) = c.query_opt("select value from pp_setting where key=$1", &[&key])? {
                if let J::String(text) = row.get(0) { inventories.insert(text); }
            }
        }
        let x = export_object(c, reg, &o, &visible)?;
        if matches!(o.kind.as_str(), "rule" | "decision") {
            if let Some(row) = c.query_opt("select data from pp_test where uuid=$1", &[u])? {
                tests.insert(u, row.get::<_, J>(0));
            }
        }
        if o.kind == "document" { if let Some(r) = c.query_opt("select ext,bytes,object_key,size from pp_document where id=$1 and portal_screen is null", &[u])? { files.insert(format!("content/{u}/file.{}", r.get::<_, String>(0)), crate::documents::read(cfg, &r, 1)?); } }
        objs.push(x);
    }
    if !tests.is_empty() {
        files.insert(papillon_package::RULE_TESTS.into(), serde_json::to_vec(&tests)?);
    }
    if !inventories.is_empty() {
        files.insert("META-INF/plugins.txt".into(), inventories.into_iter().collect::<Vec<_>>().join("\r\n").into_bytes());
    }
    if !selected.is_empty() {
        if objs.iter().any(|o| o.path == papillon_package::ADMIN_SETTINGS) { bail!("An object already uses the admin console settings path") }
        files.insert(papillon_package::ADMIN_SETTINGS.into(), settings::export(cfg, c, selected)?);
    } else if objs.is_empty() { bail!("There is nothing to export") }
    let list: Vec<(String, String)> = objs.iter().map(|o| (o.path.clone(), o.xml.clone())).collect();
    Ok(Export { zip: papillon_package::write(&list, &files)?, icf: icf::template(&objs), count: objs.len() })
}

// Hold a slot from submission through the background job, even on early errors.
static ACTIVE_IMPORTS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
struct ImportSlot;
impl ImportSlot {
    fn take() -> Result<Self> {
        use std::sync::atomic::Ordering::Relaxed;
        if ACTIVE_IMPORTS.try_update(Relaxed, Relaxed, |n| (n < 2).then_some(n + 1)).is_err() {
            return Err(crate::http::Http(429, "This node is already importing or inspecting two packages. Try again shortly".into()).into())
        }
        Ok(Self)
    }
}
impl Drop for ImportSlot {
    fn drop(&mut self) { ACTIVE_IMPORTS.fetch_sub(1, std::sync::atomic::Ordering::Relaxed); }
}

#[test]
fn import_slots_are_shared_with_workers_and_released() {
    let first = ImportSlot::take().unwrap();
    let _second = ImportSlot::take().unwrap();
    std::thread::spawn(move || {
        assert!(matches!(ImportSlot::take().err().unwrap().downcast_ref(), Some(crate::http::Http(429, _))));
        drop(first);
    }).join().unwrap();
    assert!(ImportSlot::take().is_ok());
}

/// Records a deployment and runs it in the background.
pub fn begin(app: &'static App, kind: &str, name: &str, by: &str, pkg: Vec<u8>, custom: Option<String>, scripts: Vec<(String,String)>) -> Result<String> {
    let slot = ImportSlot::take()?;
    let id = uuid::Uuid::new_v4().to_string();
    let mut c = app.pool.get()?;
    let running: i64 = c.query_one("select count(*) from pp_deployment where status='IN_PROGRESS' and at > now() - interval '1 hour'", &[])?.get(0);
    if running >= 20 { bail!("20 deployments are already running. Try again shortly") }
    let mut t = c.transaction()?;
    t.execute("insert into pp_deployment(id,kind,name,status,by,artifact,node) values ($1,$2,$3,'IN_PROGRESS',$4,$5,$6)", &[&id, &kind, &name, &by, &pkg, &app.cfg.node()])?;
    store::audit(&mut t,by,"deployment",&id,kind)?;
    t.commit()?;
    launch(app, slot, &id, kind == "import", by, name, pkg, custom, scripts, None);
    Ok(id)
}

/// A package sent through the deployment API waits here, when `deploy.review` is on, until another administrator approves it.
pub fn hold(app: &'static App, name: &str, by: &str, pkg: Vec<u8>, custom: Option<String>, scripts: Vec<(String,String)>) -> Result<String> {
    let id = uuid::Uuid::new_v4().to_string();
    let mut c = app.pool.get()?;
    let mut t = c.transaction()?;
    t.execute("insert into pp_deployment(id,kind,name,status,by,artifact,icf,scripts) values ($1,'import',$2,'PENDING_REVIEW',$3,$4,$5,$6)", &[&id, &name, &by, &pkg, &custom, &json!(scripts)])?;
    store::audit(&mut t,by,"deployment-review-requested",&id,name)?;
    t.commit()?;
    app.log.deployment(&id, name, "PENDING_REVIEW", by);
    Ok(id)
}

/// Approves or rejects a held deployment. Whoever sent it can't review it.
pub fn review(app: &'static App, id: &str, reviewer: &str, approve: bool, note: &str, settings: Option<&str>) -> Result<()> {
    let mut c = app.pool.get()?;
    let mut approved = None;
    if approve {
        // Its sender gets the refusal below
        let pkg: Option<Vec<u8>> = c.query_opt("select artifact from pp_deployment where id=$1 and status='PENDING_REVIEW' and lower(by)<>lower($2)", &[&id, &reviewer])?.and_then(|r| r.get(0));
        drop(c);
        approved = pkg.map(|pkg| look(app, &pkg)).transpose()?.flatten().map(|x| x.1);
        if approved.is_some() && approved.as_deref() != settings { return crate::http::deny(409, "The admin console settings changed since you opened this review. Close it and look again") }
        c = app.pool.get()?;
    }
    let mut t = c.transaction()?;
    let Some(r) = t.query_opt("select name,by,artifact,icf,scripts from pp_deployment where id=$1 and status='PENDING_REVIEW' for update", &[&id])? else { bail!(crate::http::Http(409, "This deployment isn't waiting for review".into())) };
    let (name, by): (String, String) = (r.get(0), r.get(1));
    if by.eq_ignore_ascii_case(reviewer) { bail!(crate::http::Http(403, "Someone other than the person who sent a deployment must review it".into())) }
    if !approve {
        t.execute("update pp_deployment set status='REJECTED',log=$2,ended_at=now() where id=$1", &[&id, &format!("Rejected by {reviewer}. {note}").trim().to_string()])?;
        store::audit(&mut t,reviewer,"deployment-rejected",id,note)?;
        t.commit()?;
        app.log.deployment(id, &name, "REJECTED", reviewer);
        return Ok(())
    }
    let slot = ImportSlot::take()?;
    let pkg: Vec<u8> = r.get(2);
    let custom: Option<String> = r.get(3);
    let scripts: Vec<(String,String)> = serde_json::from_value(r.get::<_, Option<J>>(4).unwrap_or(json!([])))?;
    t.execute("update pp_deployment set status='IN_PROGRESS',at=now(),node=$2 where id=$1", &[&id, &app.cfg.node()])?;
    store::audit(&mut t,reviewer,"deployment-approved",id,note)?;
    t.commit()?;
    // The import runs with the sender's name, as it would have without review
    launch(app, slot, id, true, &by, &name, pkg, custom, scripts, approved);
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn launch(app: &'static App, slot: ImportSlot, id: &str, go: bool, by: &str, name: &str, pkg: Vec<u8>, custom: Option<String>, scripts: Vec<(String,String)>, approved: Option<String>) {
    let (i, by, name) = (id.to_string(), by.to_string(), name.to_string());
    crate::db::background(move || {
        let _slot = slot;
        let r = app.pool.get().map_err(anyhow::Error::from).and_then(|mut c| run(app, &mut c, &pkg, custom.as_deref(), &by, go, &i, scripts, approved.as_deref()));
        let (st, sum, log) = match &r { Ok(o) if o.failed > 0 && go => ("COMPLETED_WITH_IMPORT_ERRORS", o.summary.clone(), o.log.clone()), Ok(o) => ("COMPLETED", o.summary.clone(), o.log.clone()), Err(e) => ("FAILED", json!({}), format!("ERROR    {e:#}")) };
        finish(&app.pool, &i, st, &sum, &log);
        app.log.deployment(&i, &name, st, &by);
    });
}
pub fn finish(p: &Pool, id: &str, st: &str, sum: &J, log: &str) {
    // The work is done by now. A database that is away for a moment mustn't hide how it ended
    for wait in [0, 1, 5, 15, 30] {
        if !cfg!(target_arch = "wasm32") { std::thread::sleep(std::time::Duration::from_secs(wait)); }
        let saved = p.get().map_err(anyhow::Error::from).and_then(|mut c| Ok(c.execute("update pp_deployment set status=$2,summary=$3,log=$4,ended_at=now() where id=$1", &[&id, &st, &sum, &log])?));
        if saved.is_ok() || cfg!(target_arch = "wasm32") { return }
    }
}
/// Closes deployments whose node stopped in the middle of them: nothing works on those any more.
pub fn close_interrupted(c: &mut crate::db::Conn) -> Result<u64> {
    Ok(c.execute("update pp_deployment d set status='FAILED', ended_at=now(),
        log=concat_ws(E'\\n', nullif(d.log,''), 'ERROR    The server stopped while this was running. Nothing was imported unless the objects show it. Run it again.')
        where status='IN_PROGRESS' and (case when node is null then at < now()-interval '1 day'
            else not exists(select from pp_node n where n.name=d.node and n.seen_at > now()-interval '2 minutes' and n.started_at <= d.at) end)", &[])?)
}

/// Exports in the background. The artifact is the package; `icf` is a customization file to fill in.
pub fn begin_export(app: &'static App, ids: Vec<String>, selected: Vec<String>, name: &str, by: &str) -> Result<String> {
    let id = uuid::Uuid::new_v4().to_string();
    let mut c = app.pool.get()?;
    let mut t = c.transaction()?;
    t.execute("insert into pp_deployment(id,kind,name,status,by,node) values ($1,'export',$2,'IN_PROGRESS',$3,$4)", &[&id, &name, &by, &app.cfg.node()])?;
    store::audit(&mut t,by,"deployment",&id,"export")?;
    t.commit()?;
    drop(c);
    let (i, by, name) = (id.clone(), by.to_string(), name.to_string());
    crate::db::background(move || {
        let r = (|| -> Result<Export> { let mut c = app.pool.get()?; let reg = app.store.fresh(&mut c)?; let e = export(&app.cfg, &mut c, &reg, &ids, &selected, |_| true)?; c.execute("update pp_deployment set artifact=$2, icf=$3 where id=$1", &[&i, &e.zip, &e.icf])?; Ok(e) })();
        let console = if selected.is_empty() { String::new() } else { format!("\nEXPORTED admin console settings ({})", selected.join(", ")) };
        let (st, sum, log) = match r { Ok(e) => ("COMPLETED", json!({ "objects": { "total": e.count, "exported": e.count, "failed": 0 } }), format!("EXPORTED {} objects{console}\nNOTE     Papillon writes the package format it learned from real exports, but this has not been tried against a live Appian environment. Inspect the package there before importing it.", e.count)), Err(e) => ("FAILED", json!({}), format!("ERROR    {e:#}")) };
        finish(&app.pool, &i, st, &sum, &log);
        app.log.deployment(&i, &name, st, &by);
    });
    Ok(id)
}

/// Plug-in functions and steps that objects use and Papillon can't run: candidates for stand-ins.
/// Functions in the a! namespace are Appian's own, not plug-ins, so they are left out.
pub fn plugin_needs(objects: &[Object]) -> std::collections::BTreeMap<(String, String), Vec<String>> {
    let mut out: std::collections::BTreeMap<(String, String), Vec<String>> = Default::default();
    for (o, m) in gaps(objects) {
        let key = if let Some(f) = m.strip_prefix("uses ").and_then(|f| f.strip_suffix("()")).filter(|f| !f.starts_with("a!") && !f.contains(' ')) { ("function".to_string(), f.to_lowercase()) }
            else if let Some(k) = m.strip_suffix(')').and_then(|m| m.rsplit_once(" step (")).map(|x| x.1) { ("step".to_string(), k.to_string()) }
            else { continue };
        let v = out.entry(key).or_default();
        if !v.contains(&o.name) { v.push(o.name.clone()) }
    }
    out
}

#[test]
fn palette_services_round_trip_without_import_gaps() {
    use papillon_process::model::{self, Node};
    let (_, xml) = model::blank("Services", "", "");
    let mut m = model::parse(&xml).unwrap();
    for (i, kind) in [
        "a!editGroup", "a!deleteGroup", "a!addAdminsToGroup", "a!removeGroupAdmins",
        "appian.system.smart-services.complete-task-2", "appian.system.smart-services.constant-update",
        "a!cancelProcess", "a!moveFolder", "a!editFolderProperties", "internal2.movedocument",
        "internal2.lockdocument", "internal2.unlockdocument", "papillon.edit-document-properties",
        "a!exportProcessReportToExcel", "a!exportProcessReportToCSV", "a!writeToMultipleDataStoreEntities", "a!syncRecords",
        "a!reactivateUser", "a!incrementConstant", "a!executeStoredProcedureOnSave", "a!exportDataStoreEntityToExcel", "a!exportDataStoreEntityToCSV",
    ].into_iter().enumerate() {
        assert_ne!(model::kind_label(kind), kind);
        m.nodes.push(Node { id: i as i64 + 2, kind: kind.into(), ..Default::default() });
    }
    let xml = model::write(&xml, &m).unwrap();
    let o = papillon_package::parse_object("processModel/services.xml", &xml).unwrap();
    assert!(gaps(&[o]).is_empty());
}

#[test]
fn process_dependencies_and_robot_advice() {
    use papillon_process::model::{self, Node, Param};
    let (_, xml) = model::blank("Collect", "", "");
    let mut m = model::parse(&xml).unwrap();
    m.pvs.push(model::Pv { name: "entries".into(), ty: "{urn:com:appian:types:Warehouse}Entry".into(), ..Default::default() });
    m.nodes.push(Node {
        id: 5, kind: "internal3.exec_robotic_process2".into(), name: "Collect".into(),
        params: vec![
            Param { name: "Integration".into(), ty: "OutboundIntegration".into(), value: json!("external-service"), ..Default::default() },
            Param { name: "Rows".into(), ty: "Text".into(), expr: r##"=#"convert"()"##.into(), ..Default::default() },
        ],
        ..Default::default()
    });
    let xml = model::write(&xml, &m).unwrap();
    let o = papillon_package::parse_object("processModel/sample.xml", &xml).unwrap();
    assert_eq!(missing(&o, &|_| false), ["convert", "external-service", "{urn:com:appian:types:Warehouse}Entry"]);
    assert!(missing(&o, &|_| true).is_empty());
    let objects = [o];
    let warnings = gaps(&objects);
    assert_eq!(warnings.len(), 1);
    assert!(advice(&warnings[0].1, "papillon").contains("robots"));
    assert!(gaps_with(&objects, &["internal3.exec_robotic_process2".into()].into_iter().collect()).is_empty());
}

#[test]
fn settings_without_effect_are_reported() {
    let idle = |src: &str| {
        let mut out = vec![];
        papillon_expr::parser::walk(&papillon_expr::parse(src).unwrap(), &mut |x| out.extend(idle(&x.kind)));
        out.into_iter().map(|(c, k)| format!("{c}.{k}")).collect::<Vec<_>>()
    };
    assert_eq!(idle("a!textField(label: \"A\", glowInTheDark: true, SAVEINTO: ri!a, helpTooltip: \"?\", showWhen: true)"), ["textField.glowInTheDark"]);
    assert_eq!(idle("{ #\"SYSTEM_SYSRULES_textField_v1\"(glitterLevel: 1), rule!own(glitterLevel: 1), a!map(glitterLevel: 1), a!pieChartField(config: a!pieChartConfig(primaryGrouping: 1)) }"), ["textField.glitterLevel"]);
}
