//! Interactive screens. State lives in PostgreSQL, so any node can handle any click.
use crate::auth::Level;
use crate::host::PHost;
use crate::proc;
use crate::records;
use anyhow::{bail, Context, Result};
use papillon_expr::eval::{Binding, Closure, Target};
use papillon_expr::value::Fields;
use papillon_expr::{Ctx, Env, UiState, Value};
use serde_json::{json, Value as J};

/// What a screen shows and what its form does when submitted.
struct Screen { original: Option<Value>, expr: String, env: Env, title: String, task: Option<proc::Task>, start: Option<(String, Fields)> }

fn inputs(ctx: &Ctx, env: &Env, dom: &str, v: &Fields, types: &dyn Fn(&str) -> Option<String>) {
    for (k, v) in v {
        let key = k.to_lowercase();
        let cur = ctx.ui.borrow().vars.get(dom).and_then(|s| s.get(&key)).map(|x| x.0.clone()).unwrap_or_else(|| v.clone());
        ctx.ui.borrow_mut().vars.entry(dom.into()).or_default().insert(key.clone(), (cur.clone(), 1));
        env.bind(dom, k, Binding { value: cur, target: Some(Target { scope: dom.into(), name: key, path: vec![], ty: types(k).and_then(|ty| if Value::encrypted_type(&ty) { Some(ty.into()) } else { ctx.structure(&ty) }) }), origin: None });
    }
}
fn saved(ctx: &Ctx, dom: &str, v: &Fields) -> Fields { v.keys().map(|k| (k.clone(), ctx.ui.borrow().vars.get(dom).and_then(|s| s.get(&k.to_lowercase())).map_or(Value::Null, |x| x.0.clone()))).collect() }
fn s<'a>(j: &'a J, k: &str) -> &'a str { j[k].as_str().unwrap_or("") }

fn valid_presets(value: &J) -> bool {
    let Some(rows) = value.as_array() else { return false };
    let mut names = std::collections::HashSet::new();
    let encoded = value.to_string();
    rows.len() <= 10 && encoded.len() <= 32768 && !encoded.contains(r"\u0000")
        && rows.iter().filter(|x| x["default"] == true).count() <= 1
        && rows.iter().all(|x| {
            let name = s(x, "name").trim();
            !name.is_empty() && name.chars().count() <= 80 && names.insert(name)
                && x["search"].is_string() && (x["default"].is_boolean() || x.get("default").is_none())
                && x["filters"].as_object().is_some_and(|m| m.values().all(|v| v.as_array().is_some_and(|a| a.iter().all(J::is_string))))
                && x.as_object().is_some_and(|m| m.keys().all(|k| matches!(k.as_str(), "name" | "search" | "filters" | "default")))
        })
}

/// Read one grid, or replace its presets if another tab hasn't changed them.
pub fn grid_filters(h: &PHost, body: &J) -> Result<J> {
    use crate::http::deny;
    let grid = s(body, "grid");
    let user = &h.user.username;
    if body["username"] != *user { return deny(403, "Check the signed-in account") }
    if grid.is_empty() || grid.len() > 65536 { return deny(400, "Invalid grid key") }
    // It names every filter of the grid, so it can be too long for an index.
    let grid = crate::auth::sha(grid);
    let mut c = h.c.borrow_mut();
    if let Some(next) = body.get("presets") {
        if !valid_presets(next) { return deny(400, "Use up to 10 named filters and 32 KiB per grid, with one default") }
        // Serialize even the first insert, including the account-wide quota check.
        c.query_one("select 1 from pp_user where username=$1 for no key update", &[user])?;
    }
    let current = c.query_opt("select presets from pp_grid_filter where username=$1 and grid=$2", &[user, &grid])?
        .map_or_else(|| json!([]), |r| r.get::<_, J>(0));
    let Some(next) = body.get("presets") else { return Ok(current) };
    if current != body["previous"] { return deny(409, "Saved filters changed. Reload before editing them.") }
    if next == &json!([]) {
        c.execute("delete from pp_grid_filter where username=$1 and grid=$2", &[user, &grid])?;
    } else {
        if current == json!([]) && c.query_one("select count(*) from pp_grid_filter where username=$1", &[user])?.get::<_, i64>(0) >= 100 {
            return deny(400, "You have saved filters on 100 grids. Clear one to make room.")
        }
        c.execute("insert into pp_grid_filter values ($1,$2,$3) on conflict (username,grid) do update set presets=excluded.presets", &[user, &grid, next])?;
    }
    Ok(next.clone())
}

fn screen(h: &PHost, ctx: &Ctx, src: &J) -> Result<Screen> {
    let env = Env::root();
    let mut out = Screen { original: None, expr: String::new(), env: env.clone(), title: String::new(), task: None, start: None };
    match s(src, "kind") {
        "page" => {
            let site = h.reg.named_site(s(src, "site")).context("There is no site at this address")?;
            if h.can(&site) < Level::Viewer { return crate::http::deny(403, "You don't have permission to see this site") }
            let p = pages(h, &site.data["pages"]).into_iter().find(|p| p["url"] == src["page"]);
            let Some(p) = p else { return crate::http::deny(404, "There is no such page, or you can't see it") };
            let t = h.reg.get(p["target"].as_str().unwrap_or("")).context("This page shows something that isn't here")?;
            out.title = s(&p, "name").into();
            match t.kind.as_str() {
                "recordType" => { if h.can(&t) < Level::Viewer { return crate::http::deny(403, "You don't have permission to see these records") } out.expr = list_expr(&t) }
                "processModel" => return start_form(h, ctx, &t, src, out),
                "interface" | "rule" => out.expr = format!("#\"{}\"({})", t.uuid, url_inputs(&t.data, src)),
                "report" => out.expr = s(&t.data, "definition").into(),
                k => bail!("Pages showing a {k} aren't supported yet"),
            }
        }
        // A public portal page. portal::route has already checked the portal and runs as its service account
        "portal" => {
            let p = h.reg.of("portal").into_iter().find(|o| o.data["urlStub"] == src["portal"] && o.data["published"] == true).context("There is no portal here")?;
            if src["portalVersion"] != p.version || !s(&p.data, "serviceAccount").eq_ignore_ascii_case(&h.user.username) {
                return crate::http::deny(409, "The portal changed. Reload the page")
            }
            let pg = crate::store::list(&p.data["pages"], "url", s(src, "page")).context("There is no such page")?;
            let face = h.reg.get(s(&pg, "target")).filter(|i| i.kind == "interface").context("The page interface is missing")?;
            if src["interfaceVersion"] != face.version { return crate::http::deny(409, "The interface changed. Reload the page") }
            let (args, fields) = crate::portal::parameters(&pg, &face, &src["parameters"])?;
            inputs(ctx, &env, "ri", &fields, &|_| None);
            out.title = s(&pg, "name").into();
            out.expr = format!("#\"{}\"({args})", face.uuid);
        }
        // A report on its own page, by its address
        "report" => {
            let t = h.reg.of("report").into_iter().find(|o| o.data["urlStub"] == src["report"] || o.uuid == s(src, "report")).filter(|o| h.can(o) >= Level::Viewer).context("There is no report here, or you can't see it")?;
            out.title = t.name.clone();
            out.expr = s(&t.data, "definition").into();
        }
        "preview" => {
            if !h.user.designer() { bail!("Only designers can preview") }
            out.expr = s(src, "expression").into();
            let mut f = Fields::new();
            for (k, v) in src["inputs"].as_object().into_iter().flatten() {
                // Test values are expressions, so any type can be tried
                let x = match v["expr"].as_str() { Some(e) if !e.trim().is_empty() => ctx.run(e, &Env::root()).with_context(|| format!("Test value for {k}"))?, _ => Value::Null };
                let ty = s(v, "type");
                f.insert(k.clone(), x.coerce(if Value::encrypted_type(ty) { ty } else { records::short(ty) })?);
            }
            inputs(ctx, &env, "ri", &f, &|k| src["inputs"][k]["type"].as_str().map(str::to_owned));
            // Use saved-call semantics for the exact saved display text only.
            // Evaluating the UUID source instead would shift the editor spans.
            if let Some(o) = src["interface"].as_str().and_then(|id| h.reg.get(id))
                .filter(|o| o.kind == "interface" && crate::studio::level_of(h, o) >= Level::Viewer) {
                let shown = papillon_expr::refs::to_display(s(&o.data, "definition"), &*h.reg);
                ctx.saved_preview.set(shown.is_ok_and(|text| text == out.expr));
            }
        }
        "task" => {
            let t = proc::view_task(h, src["id"].as_i64().context("No task given")?)?;
            let n = t.model.nodes.iter().find(|n| n.id == t.node).context("This task's step is gone")?;
            for (k, v) in &t.pvs { env.set("pv", k, v.clone()) }
            env.set("pp", "initiator", Value::obj("user", &t.initiator));
            env.set("pp", "id", Value::Int(t.process));
            env.set("pp", "name", Value::text(&t.process_name));
            env.set("pp", "starttime", Value::DateTime(t.started));
            env.set("pp", "priority", Value::text(papillon_process::model::priority_name(t.model.priority.unwrap_or(papillon_process::model::NORMAL))));
            env.set("pm", "name", Value::text(&t.model.name));
            env.set("tp", "id", Value::Int(t.id));
            env.set("tp", "name", Value::text(&t.name));
            env.set("tp", "priority", Value::text(papillon_process::model::priority_name(t.priority.into())));
            if let Some(token) = &t.instance {
                let item = Value::from_storage(&token["item"]);
                env.set("tp", "instanceindex", Value::from_json(&token["instance"][0]));
                env.set("tp", "instanceitem", item.clone());
                if let Some(mu) = n.multi.as_ref().filter(|m| m.kind == 2) {
                    let list = papillon_process::model::clean(&mu.expr);
                    if let Some(key) = t.pvs.keys().find(|k| k.eq_ignore_ascii_case(list.trim_start_matches("pv!"))) {
                        env.set("pv", key, item);
                    }
                }
            }
            env.set("tp", "owner", Value::obj("user", &h.user.username));
            let mut start = t.inputs.clone();
            // Not over what someone already typed, before stepping back or now, or a draft
            if n.refresh && !t.restored && !ctx.ui.borrow().vars.contains_key("ac") {
                for p in n.params.iter().filter(|p| !papillon_process::model::clean(&p.expr).is_empty()) {
                    let v = ctx.run(&p.expr, &env)?;
                    start.insert(p.name.clone(), if p.custom || Value::encrypted_type(&p.ty) { v.coerce(&p.ty)? } else { v });
                }
            }
            inputs(ctx, &env, "ac", &start, &|k| n.params.iter().find(|p| p.name == k).map(|p| p.ty.clone()));
            out.expr = n.form.as_ref().map(form_expr).filter(|e| !e.is_empty()).unwrap_or_else(|| "a!formLayout(label: \"Complete this task\", buttons: a!buttonLayout(primaryButtons: a!buttonWidget(label: \"Done\", submit: true)))".into());
            out.title = t.name.clone();
            out.task = Some(t);
        }
        "start" => { let o = h.reg.get(s(src, "model")).context("This action isn't here")?; return start_form(h, ctx, &o, src, out) }
        "recordList" => {
            let rt = h.reg.get(s(src, "type")).filter(|o| o.kind == "recordType" && h.can(o) >= Level::Viewer).context("Record type unavailable")?;
            out.title = rt.name.clone();
            out.expr = list_expr(&rt);
        }
        "record" if src["type"] == "papillon-user" => {
            let user = h.user_record(&Value::from_json(&src["id"]).to_text())?.context("Unknown user")?;
            out.title = user.field("username").unwrap().to_text();
            env.set("rv", "record", user);
            out.expr = r#"a!textField(label: "Name", value: trim(rv!record.firstName & " " & rv!record.lastName), readOnly: true)"#.into();
        }
        "record" => {
            let rt = h.reg.get(s(src, "type")).filter(|o| o.kind == "recordType").context("There is no such record type")?;
            let t = h.guards()?.strip(records::Table::shape(&h.reg, &h.readable_record(&Value::obj("recordType", &rt.uuid))?)?);
            let views: Vec<J> = rt.data["views"].as_array().cloned().unwrap_or_default();
            let v = views.iter().find(|v| v["url"] == src["view"]).or(views.first());
            // Load the related data the view uses along with the record
            let mut want = vec![];
            if let Ok(e) = papillon_expr::parse(v.map_or("", |v| s(v, "ui"))) { ctx.record_fields(&e, &mut want, &mut Default::default()) }
            // A view can pass a related record to another interface. Its
            // field references start at that record, not the outer one.
            nested_view_fields(h, &rt.uuid, &mut want);
            for action in rt.data["actions"].as_array().into_iter().flatten().filter(|a| a["list"] != true) {
                action_fields(ctx, action, &mut want);
            }
            want.retain(|f| matches!(f, Value::Obj(o) if o.id.starts_with(&rt.uuid)));
            let r = row(h, &rt.uuid, &src["id"], want)?.context("This record doesn't exist or you can't see it")?;
            let id = t.cols.iter().find(|c| c.key).and_then(|c| r.field(&c.name)).cloned().unwrap_or(Value::Null);
            record_values(&env, &rt, &r, &id);
            if let Some(v) = v { let may = visible(v); if !may.is_empty() && !ctx.run(&may, &env)?.truthy() { return crate::http::deny(403, "You don't have permission to see this view") } }
            out.expr = v.map(|v| s(v, "ui").to_string()).filter(|e| !e.trim().is_empty()).unwrap_or_else(|| summary(&t));
            out.title = ctx.run(s(&rt.data, "titleExpr"), &env).map(|v| v.to_text()).ok().filter(|t| !t.is_empty()).unwrap_or_else(|| format!("{} {}", rt.name, id.to_text()));
        }
        k => bail!("Unknown screen {k}"),
    }
    Ok(out)
}
fn nested_view_fields(h: &PHost, root: &str, want: &mut Vec<Value>) {
    // Only compose two to-one hops with an unambiguous parent. Never
    // expand a collection or recursively traverse the relationship graph.
    let mut parents = std::collections::HashMap::new();
    let mut children = vec![];
    for field in want.iter() {
        let Value::Obj(o) = field else { continue };
        let Some((rt, path, leaf)) = h.reg.field(&o.id) else { continue };
        let [rel] = path.as_slice() else { continue };
        if !matches!(s(rel, "type"), "MANY_TO_ONE" | "ONE_TO_ONE") { continue }
        if rt.uuid == root && leaf.is_none() {
            parents.entry(s(rel, "target").to_owned()).and_modify(|p| *p = None).or_insert(Some(o.id.clone()));
        } else if rt.uuid != root && leaf.is_some() {
            children.push((rt.uuid.clone(), s(rel, "uuid").to_owned()));
        }
    }
    for (target, child) in children {
        if let Some(Some(parent)) = parents.get(&target) {
            want.push(Value::obj("recordRelationship", &format!("{parent}/{child}")));
        }
    }
}
pub(crate) fn record_values(env: &Env, rt: &crate::store::Obj, r: &Value, id: &Value) {
    for d in ["rv", "rp"] { for (k, v) in [("record", r.clone()), ("identifier", id.clone()), ("id", id.clone()), ("type", Value::obj("recordType", &rt.uuid))] { env.set(d, k, v) } }
    for (k, v) in r.fields().into_iter().flatten() { env.set("rf", k, v.clone()) }
}
pub(crate) fn row(h: &PHost, rt: &str, id: &J, fields: Vec<Value>) -> Result<Option<Value>> {
    let mut f = Fields::new();
    f.insert("fields".into(), Value::list(fields));
    f.insert("recordType".into(), Value::obj("recordType", rt));
    f.insert("identifier".into(), Value::from_json(id));
    Ok(papillon_expr::Host::query(h, "queryrecordbyidentifier", &f)?.rows.into_iter().next())
}
// Hold the lock through the write. Relationships and fields computed from
// the clock can change independently, so compare only stored base fields.
fn check_original(h: &PHost, rt: &str, key: &Value, original: &Value) -> Result<()> {
    if unchanged(h, rt, key, original)? { return Ok(()) }
    crate::http::deny(409, "This record changed since you opened the form. Reopen it and apply your changes again.")
}
impl papillon_process::RecordCheck for PHost<'_> {
    fn check_update(&self, update: &papillon_process::RecordUpdate, inputs: &Fields) -> Result<bool, papillon_expr::ExprError> {
        let rt = &update.record_type;
        let key = Value::from_storage(&update.key);
        let arg = |name: &str| inputs.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v);
        let rows = arg("Records").unwrap_or(&Value::Null).items();
        // The generated expression returns an empty list if the row disappeared.
        // Other Write Records steps may be saving unrelated records.
        if !rows.is_empty() {
            let table = self.record_table(&Value::obj("recordType", rt))?;
            let explicit = arg("RecordType").filter(|v| !v.is_null()).map(|v| self.readable_record(v)).transpose()?;
            let matches = rows.iter().any(|r| {
                let same_type = explicit.as_ref().map_or_else(|| matches!(r, Value::Typed(id, _) if &**id == rt), |o| o.uuid == *rt);
                // Keys can arrive as text or numbers
                same_type && table.cols.iter().filter(|c| c.key).any(|c| r.field(&c.name).is_some_and(|v| !v.is_null() && v.to_text() == key.to_text()))
            });
            if !matches { return Ok(false) }
        }
        if unchanged_for(self, rt, &key, &Value::from_storage(&update.original), true).map_err(|e| papillon_expr::ExprError::new(e.to_string()))? { return Ok(true) }
        Err(papillon_expr::ExprError::new("This record changed since the form opened. Reopen the record and apply the changes again"))
    }
}
fn unchanged(h: &PHost, rt: &str, key: &Value, original: &Value) -> Result<bool> { unchanged_for(h, rt, key, original, false) }
/// In a process, someone other than the opener may move it on, and field security can show
/// them different fields. Compare only fields both of them can see.
fn unchanged_for(h: &PHost, rt: &str, key: &Value, original: &Value, shared: bool) -> Result<bool> {
    let table = h.record_table(&Value::obj("recordType", rt))?;
    table.lock_row(&mut **h.c.borrow_mut(), key)?;
    // Screen state keeps milliseconds, and a database can hold microseconds
    let kept = |v: Option<&Value>| v.map(|v| Value::from_storage(&v.to_storage()));
    Ok(row(h, rt, &key.to_json(), vec![])?.is_some_and(|r| table.cols.iter().all(|col|
        col.calc.is_some() || (shared && (original.field(&col.name).is_none() || r.field(&col.name).is_none()))
            || kept(r.field(&col.name)) == kept(original.field(&col.name)))))
}
/// The stored fields of a row, kept when a form opens to notice someone else's change.
fn snapshot(cols: &[records::Col], r: &Value) -> Value {
    Value::map(cols.iter().filter(|c| c.calc.is_none()).filter_map(|c| r.field(&c.name).map(|v| (c.name.clone(), v.clone()))).collect())
}
fn form_expr(f: &papillon_process::model::Form) -> String {
    if !papillon_process::model::clean(&f.expression).is_empty() { return f.expression.clone() }
    f.interface.as_ref().map(|i| format!("#\"{i}\"({})", f.inputs.iter().map(|(n, v)| format!("{n}: {v}")).collect::<Vec<_>>().join(", "))).unwrap_or_default()
}
/// Who may use an action or view: its visibility expression and its guided security, both of them.
fn visible(j: &J) -> String {
    // Saved by an older version, which didn't read guided security. Starting this version again repairs it
    if j["guided"].is_null() { return "false()".into() }
    let all: Vec<&str> = ["visible", "guided"].iter().map(|k| s(j, k).trim().trim_start_matches('=')).filter(|e| !e.is_empty()).collect();
    match all[..] { [] => String::new(), [one] => one.into(), _ => format!("and({})", all.join(", ")) }
}
fn action_fields(ctx: &Ctx, action: &J, want: &mut Vec<Value>) {
    for key in ["context", "visible", "title"] {
        if key == "title" && action["titleIsExpr"] != true { continue }
        if let Ok(expr) = papillon_expr::parse(&if key == "visible" { visible(action) } else { s(action, key).into() }) {
            ctx.record_fields(&expr, want, &mut Default::default())
        }
    }
}

/// Whether a form's input is this row itself: the same key, and at least one more of its values.
fn copies(v: &Value, original: &Value, key: &str) -> bool {
    let (Some(f), Some(o)) = (v.fields(), original.fields()) else { return false };
    let same = |name: &str, x: &Value| !x.is_empty() && o.iter().any(|(k, y)| k.eq_ignore_ascii_case(name) && x.to_text() == y.to_text());
    f.iter().any(|(k, x)| k.eq_ignore_ascii_case(key) && same(k, x)) && f.iter().any(|(k, x)| !k.eq_ignore_ascii_case(key) && same(k, x))
}
fn start_form(h: &PHost, ctx: &Ctx, o: &crate::store::Obj, src: &J, mut out: Screen) -> Result<Screen> {
    if o.kind != "processModel" { bail!("This isn't a process model") }
    if h.can(o) < Level::Viewer { return crate::http::deny(403, format!("You don't have permission to start {}", o.name)) }
    let m = o.model()?;
    // Link parameters are evaluated on the originating screen and retained for this start form.
    let mut given = Value::from_storage(&src["#parameters"]).fields().cloned().unwrap_or_default();
    // Record actions pass values in through their context expression
    if let (Some(rt), Some(a)) = (src["recordType"].as_str().and_then(|r| h.reg.get(r)), src["action"].as_str()) {
        let act = crate::store::list(&rt.data["actions"], "uuid", a).context("This action isn't here")?;
        h.readable_record(&Value::obj("recordType", &rt.uuid))?;
        if (act["list"] == true) != src["id"].is_null() { bail!("Choose the appropriate record for this action") }
        if act["target"] != J::String(o.uuid.clone()) { bail!("This action starts something else") }
        let e = Env::root();
        if !src["id"].is_null() {
            let mut want = vec![];
            action_fields(ctx, &act, &mut want);
            want.retain(|f| matches!(f, Value::Obj(o) if o.id.starts_with(&rt.uuid)));
            let r = row(h, &rt.uuid, &src["id"], want)?.context("This record doesn't exist or you can't see it")?;
            let table = records::Table::shape(&h.reg, &rt)?;
            let id = table.cols.iter().find(|c| c.key).and_then(|c| r.field(&c.name)).context("Missing record identifier")?;
            record_values(&e, &rt, &r, id);
            if records::Table::source_rule(&rt).is_none() {
                out.original = Some(snapshot(&table.cols, &r));
            }
        }
        let may = visible(&act);
        if !may.is_empty() && !ctx.run(&may, &e)?.truthy() { bail!("This action isn't available") }
        if !s(&act, "context").trim().is_empty() { given = ctx.run(s(&act, "context"), &e)?.fields().cloned().unwrap_or_default() }
        // A form that only points at the record, such as one adding a comment, has nothing stale to write back
        let key = h.reg.get(&rt.uuid).and_then(|o| records::Table::shape(&h.reg, &o).ok()).and_then(|t| t.cols.iter().find(|c| c.key).map(|c| c.name.clone())).unwrap_or_default();
        out.original = out.original.take().filter(|o| given.values().any(|v| v.items().iter().any(|v| copies(v, o, &key))));
        out.title = if act["titleIsExpr"] == true { ctx.run(s(&act, "title"), &e)?.to_text() } else { s(&act, "title").into() };
    }
    if out.title.is_empty() { out.title = o.name.clone() }
    let pvs = papillon_process::Engine::initial_pvs(&m, &given)?.into_iter().filter(|(k, _)| m.pvs.iter().any(|p| p.name == *k && p.parameter)).collect::<Fields>();
    inputs(ctx, &out.env, "pv", &pvs, &|k| m.pvs.iter().find(|p| p.name == k).map(|p| p.ty.clone()));
    out.expr = m.start_form.as_ref().map(form_expr).filter(|e| !e.is_empty()).unwrap_or_else(|| "a!formLayout(label: \"Start this process?\", buttons: a!buttonLayout(primaryButtons: a!buttonWidget(label: \"Start\", submit: true)))".into());
    out.start = Some((o.uuid.clone(), pvs));
    Ok(out)
}
fn list_expr(o: &crate::store::Obj) -> String {
    let t = s(&o.data, "listExpr").trim().to_string();
    // A designed list shows its own grid, but leaves the data to the platform
    if let Some(i) = t.find('(').filter(|_| t.contains("recordGridField") || t.starts_with("a!gridField")) {
        let data = if s(&o.data, "filterExpr").trim().is_empty() { format!("#\"{}{}\"", crate::store::TYPE, o.uuid) } else { format!("a!recordData(recordType: #\"{}{}\", filters: {})", crate::store::TYPE, o.uuid, s(&o.data, "filterExpr").trim().trim_start_matches('=')) };
        // A calculated cell can itself contain data: or userFilters:.
        let grid = papillon_expr::parse(&t).ok();
        // Only a grid at the root is read by argument. Wrapped or unparsed text keeps the older text check
        let root = grid.as_ref().and_then(|e| match &e.kind {
            papillon_expr::ExprKind::Call(f, args) if matches!(&f.kind, papillon_expr::ExprKind::Name(_, n) if n.eq_ignore_ascii_case("gridField") || n.eq_ignore_ascii_case("recordGridField")) => Some(args),
            _ => None,
        });
        let supplied = |key: &str| match root {
            Some(args) => args.iter().any(|a| a.name.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(key))),
            None => t.contains(&format!("{key}:")),
        };
        let uf = if has_filters(o) && !supplied("userFilters") { "userFilters: \"#all\", " } else { "" };
        if !supplied("data") { return format!("{}(label: \"{}\", showSearchBox: true, {uf}data: {data}, {}", &t[..i], o.data["plural"].as_str().unwrap_or("").replace('"', "\"\""), &t[i + 1..]) }
        return format!("{}({uf}{}", &t[..i], &t[i + 1..]);
    }
    auto_list(o)
}
/// Replay the list against one snapshot. Only the private copy of the paging state changes.
pub fn export(h: &PHost, id: &str, screen_id: Option<String>, format: Option<String>) -> Result<crate::http::Resp> {
    h.c.borrow_mut().batch_execute("set transaction isolation level repeatable read")?;
    let rt = h.reg.get(id).filter(|o| o.kind == "recordType" && h.can(o) >= Level::Viewer).context("Record type unavailable")?;
    let ctx = if let Some(key) = screen_id {
        let r = h.c.borrow_mut().query_opt("select source,state from pp_ui where id=$1 and username=$2 and expires>now()", &[&key, &h.user.username])?.context("Reload this list")?;
        let src: J = r.get(0);
        let mut ctx = Ctx::with_state(h, UiState::from_json(&r.get(1)));
        ctx.page_width = src["pageWidth"].as_u64();
        if !matches!(s(&src,"kind"), "page" | "recordList") || record_meta(h, &ctx, &src, &screen(h, &ctx, &src)?.env)?["type"] != id {
            bail!("Reload this list")
        }
        ctx
    } else { Ctx::new(h) };
    let expr = list_expr(&rt);
    let env = Env::root();
    download_grid(h, &ctx, &rt.name, format, || Ok(ctx.run(&expr, &env)?))
}

/// The system marking, for files that leave the browser.
pub(crate) fn marking(h: &PHost) -> Result<String> { h.app.cfg.effective(&mut h.c.borrow_mut(), "marking.text") }

fn grid_downloads(src: &J) -> bool {
    matches!(s(src,"kind"), "preview" | "report" | "page" | "record" | "recordList" | "task")
}

/// Re-evaluate the selected grid in private UI state. Export never advances
/// the live page or applies a save. The caller supplies no expressions.
pub fn export_grid(h: &PHost, screen_id: &str, id: &str, format: Option<String>) -> Result<crate::http::Resp> {
    h.c.borrow_mut().batch_execute("set transaction isolation level repeatable read")?;
    let row = h.c.borrow_mut().query_opt("select source,state from pp_ui where id=$1 and username=$2 and expires>now()",
        &[&screen_id, &h.user.username])?.context("Reload this screen")?;
    let src: J = row.get(0);
    if !grid_downloads(&src) { bail!("Open a signed-in page or report") }
    let mut ctx = Ctx::with_state(h, UiState::from_json(&row.get(1)));
    ctx.page_width = src["pageWidth"].as_u64();
    let scr = screen(h, &ctx, &src)?;
    let task_host = scr.task.as_ref().map(|t| proc::with_types(h, &t.types)).transpose()?;
    let h = task_host.as_ref().unwrap_or(h);
    ctx.host = h;
    if scr.task.as_ref().is_some_and(|t| src["#taskVersion"] != t.version) {
        return crate::http::deny(409, "The process was upgraded. Reopen the task")
    }
    download_grid(h, &ctx, "Grid", format, || {
        let tree = h.rendering(|| ctx.run(&scr.expr, &scr.env))?;
        find(&tree,id).filter(|g| kind(g) == "gridField" && on(g,"showExportButton")).context("This grid is not available for export")
    })
}

// Never execute saves during a download. Only move the start of a directly
// bound local pagingInfo, leaving its sort and batch size intact.
fn export_start(ctx: &Ctx, expr: &papillon_expr::Expr, env: &Env, start: i64) -> Result<()> {
    use papillon_expr::ExprKind;
    match &expr.kind {
        ExprKind::List(items) if items.len() == 1 => export_start(ctx, &items[0], env, start),
        ExprKind::Name(domain, name) if domain == "local" => {
            let mut target = env.get(domain, name).and_then(|b| b.target).context("Missing local paging variable")?;
            target.path.push(Value::text("startIndex"));
            ctx.save_to(&target, &Value::Int(start), env)?;
            Ok(())
        }
        // Automatic grids can page without the callback. The caller checks
        // that a manual subset actually moved before appending any rows.
        _ => Ok(()),
    }
}

fn download_grid(h: &PHost, ctx: &Ctx, name: &str, format: Option<String>, render: impl Fn() -> Result<Value>) -> Result<crate::http::Resp> {
    let xlsx = match format.as_deref() {
        None | Some("csv") => false,
        Some("xlsx") => true,
        _ => bail!("Choose csv or xlsx"),
    };
    ctx.ui.borrow_mut().recheck_queries = true;
    let mut grid = render()?;
    let total = grid.field("totalCount").and_then(Value::int).filter(|n| *n >= 0)
        .context("Grid export needs a total row count. For a query, set fetchTotalCount: true()")?;
    let scope = grid.field("#scope").context("Expected a record grid")?.to_text();
    let max: u64 = h.app.cfg.effective(&mut h.c.borrow_mut(), "export.max-rows")?.parse()?;
    if total as u64 > max { bail!("This list has {total} rows, more than the {max} an export may have (export.max-rows). Filter it first") }
    let mut headings = None;
    let mut output = if xlsx { String::new() } else { String::from("\u{feff}") };
    let mut start = 1;
    loop {
        if grid.field("startIndex").and_then(Value::int) != Some(start) {
            ctx.ui.borrow_mut().vars.entry(scope.clone()).or_default().insert("start".into(), (Value::Int(start), 1));
            if let Some(Value::Func(save)) = grid.field("pagingSaveInto") {
                if let Closure::Lazy(expr, env) = &**save {
                    export_start(ctx, expr, env, start)?;
                }
            }
            grid = render()?;
        }
        if grid.field("startIndex").and_then(Value::int) != Some(start) {
            bail!("Cannot export the full grid. Bind pagingSaveInto directly to the local paging variable used by the query")
        }
        let page = view(h, &grid, false)?;
        let labels = page["columns"].as_array().context("Missing grid columns")?.iter().map(|c| c["label"].clone()).collect::<Vec<_>>();
        if headings.get_or_insert_with(|| labels.clone()) != &labels || page["totalCount"] != total || grid.field("#scope").map(Value::to_text).as_deref() != Some(scope.as_str()) {
            bail!("The grid changed during export")
        }
        let n = records::export_page(&mut output, &page, start == 1, xlsx)?;
        start += n;
        if start - 1 > total { bail!("Inconsistent grid count") }
        if start > total { break }
        if n == 0 { bail!("Incomplete record list") }
    }
    if xlsx {
        return Ok(crate::http::Resp::bytes("application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
            crate::excel::grid(output, &marking(h)?)?).file(&format!("{name}.xlsx")))
    }
    Ok(crate::http::Resp::bytes("text/csv; charset=utf-8", output.into_bytes()).file(&format!("{name}.csv")))
}
fn has_filters(o: &crate::store::Obj) -> bool { o.data["filters"].as_array().is_some_and(|a| !a.is_empty()) }
fn fields_of(o: &crate::store::Obj) -> Vec<(String, String, bool)> { o.data["fields"].as_array().into_iter().flatten().filter(|f| f["custom"] != true).map(|f| (s(f, "uuid").into(), if s(f, "label").is_empty() { s(f, "name").into() } else { s(f, "label").into() }, f["key"] == true)).collect() }
fn auto_list(o: &crate::store::Obj) -> String {
    let cols: Vec<String> = fields_of(o).iter().take(8).enumerate().map(|(i, (u, l, _))| { let f = format!("#\"{}{}/{u}\"", crate::store::FIELD, o.uuid); let v = if i == 0 { format!("a!linkField(links: a!recordLink(label: fv!row[{f}], recordType: #\"{}{}\", identifier: fv!identifier))", crate::store::TYPE, o.uuid) } else { format!("fv!row[{f}]") }; format!("a!gridColumn(label: \"{}\", sortField: {f}, value: {v})", l.replace('"', "\"\"")) }).collect();
    let data = format!("#\"{}{}\"", crate::store::TYPE, o.uuid);
    let filter = s(&o.data, "filterExpr").trim().trim_start_matches('=');
    let data = if filter.is_empty() { data } else { format!("a!recordData(recordType: {data}, filters: {filter})") };
    format!("a!gridField(label: \"{}\", showSearchBox: true, {}data: {data}, pageSize: 25, columns: {{{}}})", o.data["plural"].as_str().unwrap_or("").replace('"', "\"\""), if has_filters(o) { "userFilters: \"#all\", " } else { "" }, cols.join(", "))
}
fn summary(t: &records::Table) -> String { format!("a!sectionLayout(contents: a!columnsLayout(columns: {{a!columnLayout(contents: {{{}}})}}))", t.cols.iter().map(|c| format!("a!textField(label: \"{}\", labelPosition: \"ADJACENT\", readOnly: true, value: rv!record[\"{}\"])", c.name.replace('"', ""), c.name.replace('"', ""))).collect::<Vec<_>>().join(", ")) }

/// Only cache the display fields, never page visibility or access decisions.
type Evaluated = Result<String, String>;
#[derive(Default)]
pub struct SiteCache(std::sync::Mutex<std::collections::HashMap<String, (i64, Evaluated)>>);

fn site_field(h: &PHost, o: &crate::store::Obj, field: &str, src: &str) -> Evaluated {
    let mut groups: Vec<_> = h.user.groups.iter().collect();
    groups.sort_unstable();
    let key = crate::auth::sha(&json!([h.reg.rev, o.uuid, o.version, field, h.user, groups]).to_string());
    let now = chrono::Utc::now().timestamp();
    let cache = &h.app.store.site_fields.0;
    if let Some((_, result)) = cache.lock().unwrap().get(&key).filter(|(until, _)| now < *until) {
        return result.clone()
    }
    // Expressions can call other rules or query records. Don't hold the lock while evaluating.
    let result = Ctx::new(h).run(src, &Env::root()).map(|v| v.to_text()).map_err(|e| e.to_string());
    if result.as_ref().unwrap_or_else(|e| e).len() <= 4096 {
        let mut entries = cache.lock().unwrap();
        if entries.len() >= 4096 { entries.retain(|_, (until, _)| *until > now); }
        if entries.len() >= 4096 { entries.clear(); }
        entries.insert(key, (now + 30, result.clone()));
    }
    result
}

fn display_name(h: &PHost, o: &crate::store::Obj) -> Evaluated {
    let name = s(&o.data, "displayName");
    if o.data["settings"]["isStaticDisplayName"] != "false" { return Ok(name.into()) }
    let value = site_field(h, o, "displayName", name)?;
    if value.trim().is_empty() { return Err("The expression returned a blank name".into()) }
    Ok(value)
}

fn colour(h: &PHost, o: &crate::store::Obj, key: &str) -> Result<Option<String>, String> {
    let settings = &o.data["settings"];
    let raw = s(settings, key).trim();
    let hex = |c: &str| c.len() == 7 && c.starts_with('#') && c[1..].bytes().all(|b| b.is_ascii_hexdigit());
    if hex(raw) { return Ok(Some(raw.into())) }
    let expr = s(settings, &format!("{key}Expr")).trim();
    let src = if expr.is_empty() { raw } else { expr };
    if hex(src) { return Ok(Some(src.into())) }
    if src.is_empty() { return Ok(None) }
    let value = site_field(h, o, key, src)?;
    if !hex(&value) { return Err("Expected a six-digit colour such as #46708C".into()) }
    Ok(Some(value))
}

/// Errors are for the site editor. Visitors get the original name and default colours.
pub fn site_name(h: &PHost, o: &crate::store::Obj) -> String {
    let name = display_name(h, o).unwrap_or_else(|_| o.name.clone());
    // Only alias the bundled sample's original static label. Respect edits and expressions.
    if o.uuid == "ae240c90-b55c-48d2-a878-938b5b7663a9" && name == "Case Control Panel"
        && o.data["settings"]["isStaticDisplayName"] != "false" {
        if let Ok(mode) = h.app.cfg.effective(&mut h.c.borrow_mut(), "ui.terminology") {
            return crate::terms::term(&mode, "casesetup").into()
        }
    }
    name
}
pub fn site_color(h: &PHost, o: &crate::store::Obj, key: &str) -> Option<String> { colour(h, o, key).ok().flatten() }
pub fn site_errors(h: &PHost, o: &crate::store::Obj) -> Vec<String> {
    let mut errors = vec![];
    if let Err(e) = display_name(h, o) { errors.push(format!("Display name — {e}")); }
    for (field, label) in [("accentColor", "Accent Color"), ("headerBackgroundColor", "Background Color"),
        ("selectedTabBackgroundColor", "Selected Color"), ("loadingBarColor", "Loading Bar Color"), ("pageBackgroundColor", "Page Background Color")] {
        if let Err(e) = colour(h, o, field) { errors.push(format!("{label} — {e}")); }
    }
    errors
}

/// Values from the page's address for the interface's inputs of the same name, as expression arguments.
/// Each is checked against the input's type and written as a literal, so the address can't add code.
/// Inputs of other types, and values that don't fit, are left out.
fn url_inputs(data: &J, src: &J) -> String {
    let Some(given) = src["params"].as_object() else { return String::new() };
    let mut out = vec![];
    for p in data["params"].as_array().into_iter().flatten() {
        let (name, ty) = (p["name"].as_str().unwrap_or(""), p["type"].as_str().unwrap_or(""));
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') || ty.ends_with("?list") { continue }
        let Some(v) = given.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).and_then(|(_, v)| v.as_str()) else { continue };
        if v.len() > 2000 { continue }
        let text = |v: &str| format!("\"{}\"", v.replace('"', "\"\""));
        let lit = match crate::records::short(ty).to_lowercase().as_str() {
            "string" | "text" => Some(text(v)),
            "int" | "integer" | "long" => v.trim().parse::<i64>().ok().map(|n| n.to_string()),
            "double" | "decimal" => v.trim().parse::<f64>().ok().filter(|n| n.is_finite()).map(|n| format!("{n:?}")),
            "boolean" => match v.trim().to_lowercase().as_str() { "true" => Some("true()".into()), "false" => Some("false()".into()), _ => None },
            "date" => chrono::NaiveDate::parse_from_str(v.trim(), "%Y-%m-%d").ok().map(|d| format!("date({}, {}, {})", d.format("%Y"), d.format("%-m"), d.format("%-d"))),
            "datetime" | "timestamp" => chrono::DateTime::parse_from_rfc3339(v.trim()).ok()
                .map(|d| format!("todatetime({})", text(&d.to_rfc3339()))),
            "time" => chrono::NaiveTime::parse_from_str(v.trim(), "%H:%M:%S%.f").ok()
                .map(|t| format!("time({},{})", t.format("%H,%M,%S"), t.format("%3f"))),
            "user" | "username" => Some(format!("touser({})", text(v))),
            _ => None,
        };
        if let Some(lit) = lit { out.push(format!("{name}: {lit}")) }
    }
    out.join(", ")
}
/// Visibility applies to direct links too. Navigation choices do not affect access.
fn pages(h: &PHost, list: &J) -> Vec<J> {
    let mut pending = nav(h, list);
    let mut out = vec![];
    while let Some(mut p) = pending.pop() {
        if p["group"] == true {
            if let J::Array(children) = p["children"].take() { pending.extend(children) }
        } else { out.push(p) }
    }
    out
}
/// The same pages, with page groups kept. Groups without a page to show are left out.
pub fn nav(h: &PHost, list: &J) -> Vec<J> {
    let mut out = vec![];
    for p in list.as_array().into_iter().flatten() {
        let v = s(p, "visible");
        // Never reuse screen state or another page's locals to decide access.
        let ctx = Ctx::new(h);
        // A visibility rule that fails hides the page
        if !v.trim().is_empty() && !ctx.run(v, &Env::root()).is_ok_and(|x| x.truthy()) { continue }
        let mut p = p.clone();
        if s(&p, "name").starts_with('=') || s(&p, "name").starts_with("#\"") { p["name"] = json!(ctx.run(s(&p, "name"), &Env::root()).map(|v| v.to_text()).unwrap_or_default()) }
        let group = p["group"] == true || p["children"].as_array().is_some_and(|c| !c.is_empty());
        p["group"] = json!(group);
        if group { let c = nav(h, &p["children"]); if c.is_empty() { continue } p["children"] = json!(c) }
        out.push(p);
    }
    out
}

// Resolve history at display time. A component kept in screen state must never cache an
// earlier viewer's history or bypass a later change to the record's access rules.
/// Event records use the same row and field guards as a record grid.
fn record_events(h: &PHost, sources: &Value, page: i64, size: usize) -> Result<(J, bool)> {
    struct Stream {
        source: Value,
        query: Fields,
        sort: Value,
        start: i64,
        pending: std::collections::VecDeque<(chrono::NaiveDateTime, Value, Value)>,
    }
    const PAGE: usize = 100;
    let ctx = Ctx::new(h);
    let mut events = vec![];
    let mut streams = vec![];
    // The documented limit: sources after the 20th are left out.
    for source in sources.items().into_iter().take(20) {
        let mut q = Fields::new();
        for k in ["recordType", "filters"] {
            if let Some(v) = source.field(k) { q.insert(k.into(), v.clone()); }
        }
        let mut fields = vec![];
        for key in ["timestamp", "user", "comment", "eventTypeName"] {
            match source.field(key) {
                Some(Value::Func(c)) => if let Closure::Lazy(x, _) = &**c {
                    ctx.record_fields(x, &mut fields, &mut Default::default());
                },
                Some(v) => fields.push(v.clone()),
                None => {}
            }
        }
        let timestamp = source.field("timestamp").context("Choose an event timestamp")?;
        let sort = Value::map([("field".into(), timestamp.clone()), ("ascending".into(), Value::Bool(false))].into());
        q.insert("fields".into(), Value::list(fields));
        q.insert("fetchTotalCount".into(), Value::Bool(false));
        streams.push(Stream { source, query: q, sort, start: 1, pending: Default::default() });
    }
    // Merge ordered streams. Ties keep source order, then the query's key order.
    let mut skip = page * size as i64;
    loop {
        let mut next = None;
        for (i, Stream { source, query, sort, start, pending }) in streams.iter_mut().enumerate() {
            if pending.is_empty() && *start > 0 {
                query.insert("pagingInfo".into(), Value::map([("startIndex".into(), Value::Int(*start)),
                    ("batchSize".into(), Value::Int(PAGE as i64 + 1)), ("sort".into(), sort.clone())].into()));
                let result = ctx.host.query("queryrecordtype", query)?;
                let rows = result.rows;
                *start = if rows.len() > PAGE { *start + rows.len() as i64 } else { 0 };
                let timestamp = source.field("timestamp").unwrap();
                for (index, row) in rows.into_iter().enumerate() {
                    if let Value::DateTime(at) = ctx.index(&row, timestamp)? {
                        pending.push_back((at, row, result.ids.get(index).cloned().unwrap_or(Value::Null)));
                    }
                }
                // Descending timestamp puts nulls last.
                if pending.is_empty() { *start = 0; }
            }
            if let Some((at, _, _)) = pending.front() {
                if next.is_none_or(|(_, best)| *at > best) { next = Some((i, *at)); }
            }
        }
        let Some((i, at)) = next else { return Ok((J::Array(events), false)) };
        if events.len() == size { return Ok((J::Array(events), true)) }
        let Stream { source, pending, .. } = &mut streams[i];
        let (_, row, id) = pending.pop_front().unwrap();
        if skip > 0 { skip -= 1; continue }
        let read = |key: &str| -> Result<Value> {
            let Some(v) = source.field(key) else { return Ok(Value::Null) };
            let mut value = v.clone();
            if let Value::Func(c) = v {
                if let Closure::Lazy(x, parent) = &**c {
                    let env = parent.child("event");
                    env.set("fv", "data", row.clone());
                    value = ctx.eval(x, &env)?;
                }
            }
            if matches!(&value, Value::Obj(o) if o.kind == "recordField") {
                value = ctx.index(&row, &value)?;
            }
            Ok(value)
        };
        let mut event = json!({"at":at.to_string(), "actor":read("user")?.to_text(),
            "label":read("eventTypeName")?.to_text(), "comment":read("comment")?.to_text()});
        crate::replies::identify(&mut event, source, &id, page);
        events.push(event);
    }
}

// Older history expressions use batches of 100. Explicit pagingInfo still owns tracked-change paging.
fn event_size(fields: &Fields) -> usize {
    let default = if fields.contains_key("eventStyle") || fields.contains_key("previewListPageSize") { 10 } else { 100 };
    fields.get("pageSize").and_then(Value::int).unwrap_or(default).clamp(1, 100) as usize
}

#[test]
fn event_sizes_keep_old_batches_and_bound_explicit_requests() {
    let mut fields = Fields::new();
    assert_eq!(event_size(&fields), 100);
    fields.insert("eventStyle".into(), Value::text("TIMELINE"));
    assert_eq!(event_size(&fields), 10);
    for (requested, expected) in [(0, 1), (4, 4), (300, 100)] {
        fields.insert("pageSize".into(), Value::Int(requested));
        assert_eq!(event_size(&fields), expected);
    }
}

fn event_list(h: &PHost, fields: &Fields, page: i64, posting: bool) -> Result<J> {
    let mut out = J::Object(fields.iter()
        .filter(|(k, _)| matches!(k.as_str(), "#t" | "#id" | "#span" | "label" | "labelPosition" | "instructions" | "marginAbove" | "marginBelow" | "showSearchBox" | "showReverseSortButton"
            | "helpTooltip" | "accessibilityText" | "emptyListMessage" | "eventStyle" | "formatTimestamp" | "displayUser" | "displayUserColorScheme"
            | "previewListPageSize" | "collapseDetailsByDefault"))
        .map(|(k, v)| Ok((k.clone(), view(h, v, false)?))).collect::<Result<_>>()?);
    out["events"] = json!([]);
    // A portal's visitors are anonymous: its service account never shows record history, which holds every field and the staff who changed it
    if h.reg.of("portal").iter().any(|p| p.data["serviceAccount"].as_str().is_some_and(|a| a.eq_ignore_ascii_case(&h.user.username))) { return Ok(out) }
    let size = event_size(fields);
    if let Some(sources) = fields.get("eventData") {
        // One source this person can't read mustn't take the whole screen down
        match h.step(|| record_events(h, sources, page, size).map_err(|e| papillon_expr::ExprError::new(format!("{e:#}")))) {
            Ok((mut events, more)) => {
                if !posting { crate::replies::attach(h, events.as_array_mut().unwrap())?; }
                out["events"] = events; out["more"] = json!(more);
            }
            Err(_) => out["unavailable"] = json!(true),
        }
        return Ok(out)
    }
    let Some(rt) = fields.get("recordType") else { return Ok(out) };
    let Some(id) = fields.get("identifier").or_else(|| fields.get("recordIdentifier")).filter(|v| !v.is_empty()) else { return Ok(out) };
    let Ok(table) = h.record_table(rt) else { return Ok(out) };
    let events = h.step(|| {
        let guards = h.guards()?;
        let mut options = fields.clone();
        options.entry("pagingInfo".to_string()).or_insert_with(|| Value::map([("batchSize".into(), Value::Int(size as i64))].into()));
        table.history(&mut **h.c.borrow_mut(), id, &h.reg, &guards, &options, &h.reader(), page)
    });
    match events {
        Ok((events, more)) if events.is_array() => { out["events"] = events; out["more"] = json!(more); }
        Err(_) => out["unavailable"] = json!(true),
        _ => {}
    }
    Ok(out)
}
/// Turns an evaluated interface into JSON for the browser. Code never leaves the server.
/// Only an interactive screen with access already checked can reveal a password.
/// Export and inspector paths keep the mask, even on a whole component.
/// Names a record action as its record type does, and hides one this person can't run.
fn action_item(h: &PHost, m: &Fields, out: &mut serde_json::Map<String, J>) -> Result<()> {
    let Some(Value::Obj(o)) = m.get("action").filter(|v| matches!(v, Value::Obj(o) if o.kind == "recordAction")) else { return Ok(()) };
    let Some((rt, a)) = o.id.split_once('/').and_then(|(rt, id)| { let rt = h.reg.get(rt)?; let a = crate::store::list(&rt.data["actions"], "uuid", id)?; Some((rt, a)) }) else { return Ok(()) };
    let mut shown = h.can(&rt) >= Level::Viewer && a["target"].as_str().and_then(|t| h.reg.get(t)).is_some_and(|p| h.can(&p) >= Level::Viewer);
    let named = a["titleIsExpr"] == true;
    let may = visible(&a);
    if shown && (named || !may.is_empty()) {
        let (ctx, env) = (Ctx::new(h), Env::root());
        let mut found = true;
        if a["list"] != true {
            let id = m.get("identifier").cloned().unwrap_or(Value::Null);
            let mut want = vec![];
            for k in ["title", "visible"] { if k == "visible" || named { if let Ok(e) = papillon_expr::parse(if k == "visible" { &may } else { s(&a, k) }) { ctx.record_fields(&e, &mut want, &mut Default::default()) } } }
            want.retain(|f| matches!(f, Value::Obj(o) if o.id.starts_with(&rt.uuid)));
            match if id.is_empty() { None } else { row(h, &rt.uuid, &id.to_json(), want)? } { Some(r) => record_values(&env, &rt, &r, &id), None => found = false }
        }
        shown = found && (may.is_empty() || ctx.run(&may, &env).is_ok_and(|v| v.truthy()));
        if shown && named { out.insert("label".into(), json!(ctx.run(s(&a, "title"), &env).map(|v| v.to_text()).unwrap_or_default())); }
    }
    if !shown { out.insert("showWhen".into(), J::Bool(false)); }
    else if let Some(icon) = a["icon"].as_str() { out.insert("icon".into(), json!(icon)); }
    Ok(())
}
fn view(h: &PHost, v: &Value, interactive: bool) -> Result<J> {
    Ok(match v {
        Value::List(l) => J::Array(l.iter().map(|x| view(h, x, interactive)).collect::<Result<_>>()?),
        Value::Map(m) if matches!(m.get("#t"), Some(Value::Text(k)) if matches!(&**k, "eventHistoryList" | "eventHistoryListField")) => event_list(h, m, 0, false)?,
        Value::Map(m) | Value::Typed(_, m) => {
            let password = interactive && m.contains_key("#id") && kind(v) == "encryptedTextField";
            let mut out = serde_json::Map::new();
            for (k, item) in m.iter() {
                let field = match (k.as_str(), item) {
                    ("#scope" | "#choices", _) => continue,
                    ("value", Value::Encrypted(secret)) if password => J::String(secret.open()?),
                    (_, Value::Func(_)) => J::Bool(true),
                    _ => view(h, item, interactive)?,
                };
                out.insert(k.clone(), field);
            }
            let description = if kind(v) == "signatureField" { "fileDescription" } else { "fileDescriptions" };
            if matches!(kind(v).as_str(), "fileUploadField" | "signatureField") && m.contains_key(description) && h.portal_screen.borrow().is_none() {
                let descriptions = m.get("value").map(Value::items).unwrap_or_default().into_iter().map(|d| {
                    papillon_expr::Host::system(h, "document", &[d, Value::text("description")]).and_then(|v| v.ok()).unwrap_or(Value::Null).to_text() // A deleted file must not take the form down
                }).collect::<Vec<_>>();
                out.insert(description.into(), json!(descriptions));
            }
            if kind(v) == "recordLink" {
                if let Some(page) = m.get("targetLocation").filter(|p| !p.is_empty() && !p.to_text().eq_ignore_ascii_case("SAME_PAGE")) {
                    // Resolve the page with the same visibility checks as a!urlForRecord.
                    let arg = |key: &str| m.get(key).cloned().unwrap_or(Value::Null);
                    let args = [arg("recordType"), page.clone(), arg("identifier"), arg("dashboard")];
                    let url = papillon_expr::Host::system(h, "a!urlforrecord", &args).and_then(Result::ok)
                        .and_then(|v| v.items().first().map(Value::to_text));
                    out.insert("targetPath".into(), json!(url.and_then(|s| s.find("/suite/").map(|i| s[i..].to_string()))));
                }
            }
            if kind(v) == "recordActionItem" { action_item(h, m, &mut out)?; }
            if kind(v) == "pickerFieldRecords" {
                if let Ok(rt) = h.readable_record(m.get("recordType").unwrap_or(&Value::Null)) {
                    let ctx = Ctx::new(h);
                    let names = m.get("value").map(Value::items).unwrap_or_default().iter().filter(|x| !x.is_null()).map(|id| Ok(json!(crate::pick::record_title(h, &ctx, &rt, id)?.unwrap_or_else(|| "[Not Available]".into())))).collect::<Result<_>>()?;
                    out.insert("selectedLabels".into(), J::Array(names));
                }
            }
            J::Object(out)
        }
        Value::Obj(o) => {
            let label = match o.kind.as_str() {
                "user" => papillon_expr::Host::system(h, "user", &[v.clone(), Value::text("firstName")]).and_then(|r| r.ok()).map(|f| format!("{} {}", f.to_text(), papillon_expr::Host::system(h, "user", &[v.clone(), Value::text("lastName")]).and_then(|r| r.ok()).map(|x| x.to_text()).unwrap_or_default()).trim().to_string()).filter(|s| !s.is_empty()).unwrap_or_else(|| o.id.clone()),
                "recordAction" => o.id.split_once('/').and_then(|(rt, id)| {
                    let rt = h.reg.get(rt)?;
                    if h.can(&rt) < Level::Viewer { return None }
                    crate::store::list(&rt.data["actions"], "uuid", id)
                })
                    .filter(|a| a["titleIsExpr"] != true).map(|a| s(&a, "title").to_string()).unwrap_or_default(),
                "document" => papillon_expr::Host::system(h, "document", &[v.clone(), Value::text("name")]).and_then(|r| r.ok()).map(|x| x.to_text()).unwrap_or_default(),
                _ => h.reg.get(&o.id).map(|x| x.name.clone()).unwrap_or_else(|| o.id.clone()),
            };
            let mut out = json!({ "$obj": o.kind, "id": o.id, "label": label });
            if o.kind == "document" {
                let ext = papillon_expr::Host::system(h, "document", &[v.clone(), Value::text("extension")]).and_then(|r| r.ok()).map(|x| x.to_text()).unwrap_or_default();
                if !ext.is_empty() { out["ext"] = json!(ext) }
            }
            out
        }
        v => v.to_json(),
    })
}
fn find(v: &Value, id: &str) -> Option<Value> {
    match v {
        Value::List(l) => l.iter().find_map(|x| find(x, id)),
        Value::Map(m) => if m.get("#id").is_some_and(|x| x.to_text() == id) { Some(v.clone()) } else { m.values().find_map(|x| find(x, id)) },
        _ => None,
    }
}
/// As in Appian, a file upload (or signature) with a target files what was uploaded there: into a folder,
/// or as a new version of a document. It happens when the form is submitted, or when a!submitUploadedFiles() runs.
/// In a portal the service account files them, so it needs Editor rights on the target. Only files this
/// person uploaded on this screen are filed, and only once: a filed document leaves the portal screen.
/// `only` limits it to these document IDs. Returns the documents filed.
pub(crate) fn file_uploads(h: &PHost, fields: &[(Value, Vec<Value>)], only: Option<&[String]>) -> Result<Vec<String>> {
    let mut done = vec![];
    // Documents to replace, in one order everywhere, or two forms that replace the same ones can block each other
    let replaced: Vec<&str> = fields.iter().filter(|(_, docs)| docs.iter().any(|d| !d.is_empty())).filter_map(|(t, _)| match t { Value::Obj(o) if o.kind == "document" => Some(&*o.id), _ => None }).collect();
    if replaced.len() > 1 { h.c.borrow_mut().query("select 1 from pp_document where id=any($1) order by id for update", &[&replaced])?; }
    for (target, docs) in fields {
        // Documents that come with an application are part of the design and never move
        let ids: Vec<String> = docs.iter().filter_map(|d| match d { Value::Obj(o) if o.kind == "document" && h.reg.get(&o.id).is_none() => Some(o.id.clone()), _ => None })
            .filter(|id| only.is_none_or(|l| l.contains(id))).collect();
        if ids.is_empty() { continue }
        let mine: Vec<String> = h.c.borrow_mut().query("select id from pp_document where id=any($1) and lower(created_by)=lower($2) and folder is null and version_of is null and portal_screen is not distinct from $3 order by id for update",
            &[&ids, &h.user.username, &*h.portal_screen.borrow()])?.iter().map(|r| r.get(0)).collect();
        if mine.is_empty() { continue }
        // A folder, knowledge center or record type, or the ID of a folder
        let folder = match target {
            Value::Obj(o) if o.kind == "document" => {
                let [file] = mine.as_slice() else { bail!("An upload that replaces a document takes one file at a time") };
                crate::documents::upload_version(h, &o.id, file)?;
                done.extend(mine);
                continue
            }
            Value::Obj(o) if o.kind == "recordType" => format!("record:{}", o.id),
            Value::Obj(o) => o.id.clone(),
            Value::Text(_) | Value::Int(_) => target.to_text(),
            _ => continue,
        };
        if h.can_add_to(&folder, true).is_err() {
            return Err(anyhow::anyhow!(if h.portal_screen.borrow().is_some() { "This form can't save files: the portal's service account needs Editor rights on the upload folder" }
                else { "You can't save files to this upload's folder. Ask for Editor rights on it" }))
        }
        // A filed visitor file remembers its form, so inside portals only that form and its processes reach it
        h.c.borrow_mut().execute("update pp_document set folder=$2, from_portal=portal_screen, portal_screen=null where id=any($1)", &[&mine, &folder])?;
        done.extend(mine);
    }
    Ok(done)
}
/// The upload and signature fields on a screen that have a target, with the files in them.
fn uploads(tree: &Value) -> Vec<(Value, Vec<Value>)> { let mut fields = vec![]; uploads_in(tree, &mut fields); fields }
fn uploads_in(v: &Value, out: &mut Vec<(Value, Vec<Value>)>) {
    match v {
        Value::List(l) => l.iter().for_each(|x| uploads_in(x, out)),
        Value::Map(m) => {
            if matches!(kind(v).as_str(), "fileUploadField" | "signatureField") {
                if let Some(t) = m.get("target").filter(|t| !t.is_null()) { out.push((t.clone(), m.get("value").map(Value::items).unwrap_or_default())) }
            }
            m.values().for_each(|x| uploads_in(x, out));
        }
        _ => {}
    }
}
fn kind(v: &Value) -> String { v.field("#t").map(|t| t.to_text()).unwrap_or_default() }
fn on(v: &Value, k: &str) -> bool { v.field(k).is_some_and(|x| x.truthy()) }

/// Problems that stop a form from being submitted.
/// Required fields left empty and failed validations, among the components in validation `group` ("" for those in none).
fn problems(v: &Value, group: &str, components: &J, out: &mut Vec<J>) {
    match v {
        Value::List(l) => l.iter().for_each(|x| problems(x, group, components, out)),
        Value::Map(m) => {
            let mine = m.get("validationGroup").map(|g| g.to_text()).unwrap_or_default().trim().eq_ignore_ascii_case(group);
            if let (Some(id), true) = (m.get("#id"), mine) {
                let mut say = |t: String| out.push(json!({ "id": id.to_text(), "message": t }));
                // Frame messages are client input, never a substitute for a rule on the saved value.
                if kind(v) == "pluginField" && !on(v, "disabled") && !on(v, "readOnly") {
                    match components.get(id.to_text()).and_then(J::as_str) {
                        Some("") => (),
                        Some(message) => say(message.chars().take(2000).collect()),
                        // A frame that isn't on the page (another tab or wizard step), or a client without
                        // frames, hasn't reported: that isn't a problem, or the form could never be submitted
                        None => (),
                    }
                }
                if matches!(kind(v).as_str(), "gridField" | "gridLayout") && on(v, "selectable") && on(v, "selectionRequired")
                    && !on(v, "disabled") && !on(v, "selectionDisabled") && m.get("selectionValue").is_none_or(Value::is_empty) {
                    say(m.get("selectionRequiredMessage").map(Value::to_text).filter(|s| !s.is_empty()).unwrap_or_else(|| "Select at least one row".into()));
                }
                if on(v, "required") && !on(v, "readOnly") && !on(v, "disabled") && m.contains_key("saveInto") && m.get("value").is_none_or(|x| x.is_empty()) { say(m.get("requiredMessage").map(|x| x.to_text()).filter(|x| !x.is_empty()).unwrap_or_else(|| format!("{} is required", m.get("label").map(|l| l.to_text()).filter(|l| !l.is_empty()).unwrap_or("This field".into())))) }
                for x in m.get("validations").map(|x| x.items()).unwrap_or_default() { let t = x.field("message").cloned().unwrap_or(x).to_text(); if !t.is_empty() { say(t) } }
            }
            m.iter().filter(|(k, _)| *k != "validations").for_each(|(_, x)| problems(x, group, components, out));
        }
        _ => {}
    }
}
/// What a click in a folder or group browser saves, in order: where it leads, then what it selects.
fn picked(c: &Value, people: bool, v: &J) -> Result<Vec<(&'static str, Value)>> {
    let depth = v["level"].as_u64().context("Choose a column")? as usize;
    let i = v["index"].as_u64().context("Choose something in this browser")? as usize;
    let at = |key: &str| c.field(key)?.items().get(depth)?.items().get(i).cloned();
    let (choice, node) = at("#choices").zip(at("levels")).context("Choose something in this browser")?;
    let mut out = vec![];
    if on(&node, "opens") {
        if people {
            let mut path = c.field("path").map(Value::items).unwrap_or_default();
            path.truncate(depth);
            path.push(choice.clone());
            out.push(("pathSaveInto", Value::list(path)));
        } else { out.push(("navigationSaveInto", choice.clone())) }
    }
    if on(&node, "picks") { out.push(("selectionSaveInto", if people && on(&node, "selected") { Value::Null } else { choice })) }
    if out.is_empty() { bail!("That can't be selected") }
    Ok(out)
}
/// Reads a browser value as the component's type, refusing choices that weren't offered.
fn incoming(h: &PHost, ctx: &Ctx, env: &Env, c: &Value, v: &J, pending: &mut J) -> Result<Value> {
    let k = kind(c);
    if k == "encryptedTextField" {
        if v.is_null() { return Ok(Value::Null) }
        return Ok(Value::text(v.as_str().context("Enter text")?).cast("EncryptedText")?)
    }
    if k == "pluginField" {
        // Never turn plug-in JSON into typed document references or UI nodes.
        fn plain(v:&J) -> bool {
            match v {
                J::Array(a) => a.iter().all(plain),
                J::Object(m) => m.iter().all(|(key,v)| !key.starts_with(['#','$']) && plain(v)),
                _ => true,
            }
        }
        if !plain(v) || v.to_string().len()>65536 { bail!("Invalid component value") }
        return Ok(Value::from_json(v))
    }
    if k == "tabLayout" {
        let tabs: Vec<_> = c.field("tabs").map(Value::items).unwrap_or_default().into_iter().filter(|t| !t.is_null()).collect();
        let ids = tabs.iter().all(|t| t.field("id").is_some_and(|id| !id.is_empty()));
        return tabs.iter().enumerate().map(|(i, t)| if ids { t.field("id").unwrap().clone() } else { Value::Int(i as i64 + 1) })
            .find(|key| matches!(key, Value::Text(_) | Value::Int(_)) && key.to_json() == *v).context("Choose a visible tab")
    }
    if k == "orgChartField" {
        return ["ancestors", "reports"].iter().filter_map(|key| c.field(key)).flat_map(Value::items)
            .find(|p| matches!(p, Value::Obj(o) if v.as_str() == Some(&o.id))).context("Choose someone on this chart")
    }
    if papillon_expr::eval::browses(&k).is_some() { bail!("Choose something in this browser") }
    if k.starts_with("hierarchyBrowserField") {
        let depth = v["level"].as_u64().context("Choose a level")? as usize;
        let i = v["index"].as_u64().context("Choose a node")? as usize;
        let at = |key: &str| c.field(key)?.items().get(depth)?.items().get(i).cloned();
        let choice = at("#choices").context("Choose a node in this browser")?;
        let node = at("levels").context("No such node")?;
        if v["select"] == true {
            if !k.ends_with("Columns") || node.field("isSelectable").is_some_and(|x| !x.truthy()) { bail!("That node isn't selectable") }
            return Ok(choice)
        }
        if k.ends_with("Columns") && node.field("isDrillable").is_some_and(|x| !x.truthy()) { bail!("That node has no children") }
        let mut path = c.field("pathValue").map(Value::items).unwrap_or_default();
        path.truncate(depth);
        path.push(choice);
        return Ok(Value::list(path))
    }
    if k == "dateTimeField" {
        if let Some(local) = v.get("$wall").and_then(J::as_str) {
            if v.get("$zone").and_then(J::as_str).is_some_and(|zone| zone != h.user.zone) {
                anyhow::bail!("Your time zone changed. Reload before entering a time")
            }
            let dt = chrono::NaiveDateTime::parse_from_str(local, "%Y-%m-%dT%H:%M")?;
            return Ok(Value::DateTime(papillon_expr::zone::utc(dt, papillon_expr::zone::parse(&h.user.zone)?)?))
        }
    }
    if k == "styledTextEditorField" {
        // Far more than any page of text needs. Pictures are left out, so they don't count towards sizeLimit
        if v.as_str().is_some_and(|s| s.len() > 4 << 20) { bail!("This text is too long") }
        let html = crate::styled::clean(v.as_str().unwrap_or(""));
        if let Some(most) = c.field("sizeLimit").and_then(Value::int).filter(|n| *n > 0) {
            if html.chars().count() as i64 > most { bail!("This text is too long. With its formatting it may have {most} characters") }
        }
        return Ok(if crate::styled::blank(&html) { Value::Null } else { Value::text(html) })
    }
    let ty = match k.as_str() { "integerField" => "Integer", "floatingPointField" => "Decimal", "dateField" => "Date", "dateTimeField" => "DateTime", "toggleField" | "booleanCheckboxField" => "Boolean", "textField" | "paragraphField" | "barcodeField" => "Text", _ => "" };
    if !ty.is_empty() { let x = Value::from_json(v); return Ok(if x.is_empty() { Value::Null } else { x.cast(ty)? }) }
    if k == "cardChoiceField" { return card_selection(c, v) }
    if k.contains("dropdownField") || k.contains("DropdownField") || k.starts_with("radioButtonField") || k.starts_with("checkboxField") {
        let n = c.field("choiceValues").or(c.field("data")).map(|v| v.items()).unwrap_or_default();
        let many = k.starts_with("checkbox") || k.starts_with("multiple");
        if c.field("choiceValue").is_some() && !v.is_null() {
            let offered = |x: &J| -> Result<Value> {
                let key = Value::from_json(x.get("recordChoice").context("Choose a record")?);
                n.iter().find(|item| **item == key).cloned().context("That record is no longer available")
            };
            if many {
                let values = v.as_array().context("Choose records")?.iter().map(offered).collect::<Result<Vec<_>>>()?;
                return Ok(if values.is_empty() { Value::Null } else { Value::list(values) })
            }
            return offered(v)
        }
        let ix: Vec<i64> = match v { J::Array(a) => a.iter().filter_map(|x| x.as_i64()).collect(), J::Null => vec![], x => x.as_i64().into_iter().collect() };
        if k.ends_with("ByIndex") { let l = ix.into_iter().map(Value::Int).collect::<Vec<_>>(); return Ok(if many { Value::list(l) } else { l.into_iter().next().unwrap_or(Value::Null) }) }
        let mut l = vec![];
        for i in ix { let x = n.get((i - 1).max(0) as usize).cloned().context("That isn't one of the choices")?; l.push(x) }
        return Ok(if many { if l.is_empty() { Value::Null } else { Value::list(l) } } else { l.into_iter().next().unwrap_or(Value::Null) });
    }
    if crate::pick::by_label(&k) { return crate::pick::chosen(h, ctx, env, c, v) }
    if k.starts_with("pickerField") { let a = v.as_array().cloned().unwrap_or_default(); let l: Vec<Value> = a.iter().map(Value::from_json).filter(|x| matches!(x, Value::Obj(o) if matches!(o.kind.as_str(), "user" | "group" | "document" | "folder"))).collect();
        if k == "pickerFieldUsers" {
            if l.len() != a.len() || l.iter().any(|x| !matches!(x, Value::Obj(o) if o.kind == "user")) { bail!("Choose a user") }
            if let Some(limit) = c.field("maxSelections").and_then(Value::int) {
                if l.len() as i64 > limit { bail!("Choose at most {limit} users") }
            }
        }
        // A document only if it's already in the field or the person may open it, so a picker can't pass someone else's file into a process
        let had = c.field("value").map(Value::items).unwrap_or_default();
        for x in l.iter().filter(|x| !had.contains(x)) {
            if h.portal_screen.borrow().is_some() { bail!("This picker requires sign-in") }
            let Value::Obj(o) = x else { continue };
            if o.kind == "document" && !crate::http::can_download(h, &o.id).unwrap_or(false) { bail!("You can't choose that document") }
            if !crate::pick::offers(h, &k, o) || !crate::pick::allowed(h, c, x)? { bail!("That isn't one of the choices") }
        }
        return Ok(if l.is_empty() { Value::Null } else if l.len() == 1 { l.into_iter().next().unwrap() } else { Value::list(l) }) }
    if k == "fileUploadField" || k == "signatureField" {
        let mut allowed = std::collections::HashSet::new();
        for item in c.field("value").map(Value::items).unwrap_or_default() {
            if let Value::Obj(o) = item { if o.kind == "document" { allowed.insert(o.id.clone()); } }
        }
        let ids: Vec<String> = v.as_array().context("Expected a list of documents")?.iter()
            .map(|x| x.as_str().map(String::from).context("Expected a document ID")).collect::<Result<_>>()?;
        if ids.iter().any(|id| !allowed.contains(id)) {
            for row in h.c.borrow_mut().query("select id from pp_document where created_by=$1 and id=any($2) and portal_screen is not distinct from $3", &[&h.user.username, &ids, &*h.portal_screen.borrow()])? {
                allowed.insert(row.get(0));
            }
            if ids.iter().any(|id| !allowed.contains(id)) { bail!("Upload the file yourself before attaching it") }
        }
        if let Some(max) = c.field("maxSelections").and_then(Value::int).filter(|m| *m > 0 && k == "fileUploadField") {
            if ids.len() as i64 > max { bail!("Upload at most {max} file{}", if max == 1 { "" } else { "s" }) }
        }
        // fileNames names what this person just uploaded, never a document that was already here or filed
        let had: std::collections::HashSet<String> = c.field("value").map(Value::items).unwrap_or_default().into_iter().filter_map(|x| match x { Value::Obj(o) => Some(o.id.clone()), _ => None }).collect();
        let new: Vec<Value> = ids.iter().filter(|id| !had.contains(*id)).map(|id| Value::obj("document", id)).collect();
        // Keep descriptions private to the screen until a successful submit. Removal drops the draft.
        let field = c.field("#id").context("Missing upload ID")?.to_text();
        if let Some(drafts) = pending.get_mut(&field).and_then(J::as_object_mut) { drafts.retain(|id, d| ids.contains(id) || d["attached"] == false); }
        for (doc, (name, description)) in new.iter().zip(ctx.file_metadata(c, &new)?) {
            let Value::Obj(o) = doc else { continue };
            if pending[&field][&o.id]["attached"] == false {
                let draft = &mut pending[&field][&o.id];
                draft["attached"] = json!(true);
                if let Some(n) = &name { draft["initial"] = json!(n); }
                draft["default"] = json!(description);
            } else if let Some(description) = description {
                pending[&field][&o.id] = json!(description);
            }
            if let Some(name) = name {
                h.c.borrow_mut().execute("update pp_document set name=$2 where id=$1 and folder is null and lower(created_by)=lower($3) and portal_screen is not distinct from $4
                    and not exists(select 1 from pp_object where uuid=$1)", &[&o.id, &name, &h.user.username, &*h.portal_screen.borrow()])?;
            }
        }
        let l: Vec<Value> = ids.iter().map(|id| Value::obj("document", id)).collect();
        return Ok(if l.is_empty() { Value::Null } else if l.len() == 1 { l[0].clone() } else { Value::list(l) })
    }
    if matches!(k.as_str(), "gridField" | "gridLayout") { return grid_selection(c, v) }
    Ok(c.field("value").cloned().unwrap_or(Value::Null))
}

/// Asked before the files are stored: a closed screen shouldn't leave them in document storage.
pub fn accepts_upload(c: &mut crate::db::Conn, user: &str, screen: &str) -> Result<()> {
    c.query_opt("select 1 from pp_ui where id=$1 and username=$2 and expires>now()", &[&screen, &user])?.context("This screen has expired")?;
    Ok(())
}

/// Only the upload endpoint can issue a receipt. Attaching an existing document,
/// even one owned by this user, does not give the form permission to rename it.
pub fn remember_upload(c: &mut crate::db::Conn, user: &str, screen: &str, field: &str, doc: &str, name: &str) -> Result<()> {
    if field.is_empty() || field.len() > 4096 { bail!("Invalid upload field") }
    let row = c.query_opt("select state->'#descriptions' from pp_ui where id=$1 and username=$2 and expires>now() for update",
        &[&screen, &user])?.context("This screen has expired")?;
    let mut pending = row.get::<_, Option<J>>(0).unwrap_or(J::Null);
    pending[field][doc] = json!({"attached":false,"initial":name});
    c.execute("update pp_ui set state=jsonb_set(state,'{#descriptions}',$2) where id=$1", &[&screen, &pending])?;
    Ok(())
}

fn offers_edit(field: &Value, action: &str) -> bool {
    kind(field) == "fileUploadField" && !on(field, "disabled") && !on(field, "readOnly")
        && field.field("documentActions").is_some_and(|a| a.items().iter().any(|v| v.to_text() == action))
}

fn edit_upload(h: &PHost, field: &Value, edit: &J, pending: &mut J) -> Result<()> {
    let (doc, action) = (s(edit, "document"), s(edit, "action"));
    let id = field.field("#id").context("Missing upload ID")?.to_text();
    let present = field.field("value").is_some_and(|v| v.items().iter().any(|v| matches!(v, Value::Obj(o) if o.kind == "document" && o.id == doc)));
    if !present || !offers_edit(field, action) || pending[&id][doc]["attached"] != true { bail!("This file can't be edited here") }
    let text = edit["text"].as_str().context("Enter text")?;
    let (key, value) = match action {
        "EDIT_NAME" => {
            let name = text.trim();
            if name.is_empty() || matches!(name, "." | "..") || name.chars().count() > 200
                || name.chars().any(|c| c.is_control() || "\\/\";:|?'<>*".contains(c)) { bail!("Enter a valid file name of up to 200 characters") }
            ("name", name)
        }
        "EDIT_DESCRIPTION" if !text.contains('\0') && text.chars().count() <= 4000 => ("description", text),
        _ => bail!("Enter a description of up to 4,000 characters"),
    };
    if h.c.borrow_mut().query_opt("select 1 from pp_document where id=$1 and created_by=$2 and portal_screen is not distinct from $3
        and folder is null and version_of is null and version=1 and not exists(select 1 from pp_object where uuid=$1)",
        &[&doc, &h.user.username, &*h.portal_screen.borrow()])?.is_none() { bail!("This upload is no longer editable") }
    pending[&id][doc][key] = json!(value);
    Ok(())
}

/// Overlay the drafts only on this upload field. Downloads and document()
/// continue to see the stored metadata until submission.
fn show_drafts(ui: &mut J, pending: &J) {
    if pending.is_null() { return }
    if ui["#t"] == "fileUploadField" {
        let drafts = &pending[s(ui, "#id")];
        let apply = |doc: &mut J| {
            let d = &drafts[s(doc, "id")];
            if d["attached"] == true {
                doc["upload"] = json!({"name":d.get("name").unwrap_or(&d["initial"]), "description":d.get("description").unwrap_or(&d["default"])});
                if let Some(name) = d.get("name") { doc["label"] = name.clone(); }
            }
        };
        match &mut ui["value"] { J::Array(a) => a.iter_mut().for_each(apply), d => apply(d) }
    } else {
        match ui {
            J::Array(a) => a.iter_mut().for_each(|v| show_drafts(v, pending)),
            J::Object(m) => m.values_mut().for_each(|v| show_drafts(v, pending)),
            _ => {}
        }
    }
}

fn describe(h: &PHost, tree: &Value, pending: &J, before_saves: bool) -> Result<()> {
    for (id, drafts) in pending.as_object().into_iter().flatten() {
        let Some(field) = find(tree, id) else { continue };
        for doc in field.field("value").map(Value::items).unwrap_or_default() {
            let Value::Obj(o) = doc else { continue };
            if o.kind != "document" { continue }
            let d = &drafts[&o.id];
            let name = d["name"].as_str().filter(|_| offers_edit(&field, "EDIT_NAME"));
            let edited = d["description"].as_str().filter(|_| offers_edit(&field, "EDIT_DESCRIPTION"));
            let description = edited.or_else(|| d["default"].as_str()).or_else(|| d.as_str());
            if name.is_some() || description.is_some() {
                let manual = edited.is_some() || name.is_some();
                let changed = h.c.borrow_mut().execute("update pp_document set name=coalesce($5,name), description=coalesce($2,description)
                    where id=$1 and folder is null and version_of is null and (not $6 or version=1)
                    and created_by=$3 and portal_screen is not distinct from $4 and not exists(select 1 from pp_object where uuid=$1)",
                    &[&o.id, &description, &h.user.username, &*h.portal_screen.borrow(), &name, &manual])?;
                // The submit button itself may file the upload before the second pass.
                if before_saves && manual && changed == 0 { bail!("This upload is no longer editable") }
            }
        }
    }
    Ok(())
}
/// Drops the edits of uploads that have been filed or deleted, by this form or elsewhere. They can't change the file any more.
fn forget_filed(h: &PHost, pending: &mut J) -> Result<()> {
    let ids: Vec<String> = pending.as_object().into_iter().flatten().filter_map(|(_, d)| d.as_object()).flat_map(|d| d.keys().cloned()).collect();
    if ids.is_empty() { return Ok(()) }
    let open: Vec<String> = h.c.borrow_mut().query("select id from pp_document where id=any($1) and folder is null and version_of is null", &[&ids])?.iter().map(|r| r.get(0)).collect();
    for drafts in pending.as_object_mut().into_iter().flat_map(|p| p.values_mut()).filter_map(J::as_object_mut) { drafts.retain(|id, _| open.contains(id)) }
    Ok(())
}
// Match IDs again after re-evaluation. A newly sorted card must not inherit another card's click.
fn card_selection(c: &Value, v: &J) -> Result<Value> {
    let ids: Vec<_> = c.field("data").map(Value::items).unwrap_or_default().iter().filter_map(|x| x.field("id").cloned()).collect();
    let max = c.field("maxSelections").and_then(Value::int).filter(|n| *n > 0);
    let choices = match v { J::Null => &[][..], J::Array(a) => a.as_slice(), _ => std::slice::from_ref(v) };
    if max.is_some_and(|n| choices.len() > n as usize) { bail!("Too many cards selected") }
    let mut selected = vec![];
    for choice in choices {
        let key = if let Some(id) = choice.get("cardChoice") {
            let value = Value::from_json(id);
            ids.iter().find(|x| **x == value)
        } else {
            // Older screens send one-based positions.
            choice.as_u64().and_then(|i| i.checked_sub(1)).and_then(|i| ids.get(i as usize))
        }.context("That card is no longer available")?;
        if selected.contains(key) { bail!("Choose each card only once") }
        selected.push(key.clone());
    }
    Ok(if selected.is_empty() { Value::Null } else if max == Some(1) || !v.is_array() { selected.remove(0) } else { Value::list(selected) })
}

#[test]
fn card_selection_checks_keys_count_and_legacy_positions() {
    let field = Value::from_json(&json!({"data":[{"id":5},{"id":8}],"maxSelections":2}));
    assert_eq!(card_selection(&field, &json!([{"cardChoice":8},{"cardChoice":5}])).unwrap().to_json(), json!([8,5]));
    assert_eq!(card_selection(&field, &json!(2)).unwrap().to_json(), json!(8));
    for bad in [json!(0), json!(-1), json!(3), json!({"cardChoice":1}), json!([1,1]), json!([1,2,1])] {
        assert!(card_selection(&field, &bad).is_err());
    }
}

fn grid_selection(c: &Value, v: &J) -> Result<Value> {
    // A selection is rows this grid showed, or rows already selected (on other pages), as plain keys
    if !c.field("selectable").is_some_and(Value::truthy) { bail!("This grid's rows can't be selected") }
    if on(c, "selectionDisabled") { bail!("Grid selection is disabled") }
    let J::Array(keys) = v else { bail!("Send the selected rows as a list") };
    let max = c.field("maxSelections").and_then(Value::int).filter(|m| *m > 0);
    if max.is_some_and(|m| keys.len() as i64 > m) { bail!("Select at most {} rows", max.unwrap_or(0)) }
    if kind(c) == "gridLayout" {
        // Editable rows are all on this screen. Keep the key's type and forbid changes
        // to a locked row in either direction, including a row selected on load.
        let selected = c.field("selectionValue").map(Value::items).unwrap_or_default();
        let rows = c.field("rows").map(Value::items).unwrap_or_default();
        let mut offered = vec![];
        for (i, row) in rows.iter().filter(|r| !r.is_null()).enumerate() {
            let key = row.field("id").filter(|v| !v.is_null()).cloned().unwrap_or(Value::Int(i as i64 + 1));
            if on(row, "selectionDisabled") && keys.contains(&key.to_json()) != selected.contains(&key) {
                bail!("Row selection is disabled")
            }
            offered.push(key.to_json());
        }
        for (i, key) in keys.iter().enumerate() {
            if !matches!(key, J::String(_) | J::Number(_)) || !offered.contains(key) || keys[..i].contains(key) {
                bail!("Select rows shown in this grid")
            }
        }
        return Ok(Value::from_json(v))
    }
    let from = c.field("startIndex").and_then(Value::int).unwrap_or(1);
    let ids = c.field("ids").map(Value::items).unwrap_or_default();
    let cells = c.field("rows").and_then(|r| r.field("cells")).map(Value::items).unwrap_or_default();
    let mut known: Vec<String> = c.field("selectionValue").map(Value::items).unwrap_or_default().iter().map(Value::to_text).collect();
    let disabled = c.field("disabledRows").map(Value::items).unwrap_or_default();
    for (n, cell) in cells.iter().enumerate() {
        // A disabled key is allowed only if already in selectionValue.
        if disabled.get(n).is_some_and(Value::truthy) { continue }
        let key = cell.field("k").filter(|k| !k.is_null()).cloned().or_else(|| ids.get(n).cloned()).unwrap_or(Value::Int(n as i64 + from));
        known.push(key.to_text());
    }
    for key in keys {
        let plain = matches!(key, J::String(_) | J::Number(_));
        let text = match key { J::String(t) => t.clone(), other => other.to_string() };
        if !plain || !known.contains(&text) { bail!("Select rows shown in this grid") }
    }
    Ok(Value::from_json(v))
}

#[test]
fn editable_selection_and_required_message() {
    let mut grid = json!({"#t":"gridLayout","#id":"g","selectable":true,"selectionRequired":true,
        "selectionRequiredMessage":"Pick one", "rows":[{"id":5},{"id":7,"selectionDisabled":true}]});
    let value = Value::from_json(&grid);
    let mut errors = vec![];
    problems(&value, "", &J::Null, &mut errors);
    assert_eq!(errors, [json!({"id":"g","message":"Pick one"})]);
    assert!(grid_selection(&value, &json!([5])).is_ok());
    assert!(grid_selection(&value, &json!([7])).is_err());
    assert!(grid_selection(&value, &json!(["5"])).is_err());
    assert!(grid_selection(&value, &json!([5,5])).is_err());
    grid["selectionValue"] = json!([7]);
    assert!(grid_selection(&Value::from_json(&grid), &json!([5])).is_err());
    assert!(grid_selection(&Value::from_json(&grid), &json!([5,7])).is_ok());
    grid["selectionDisabled"] = json!(true);
    assert!(grid_selection(&Value::from_json(&grid), &json!([5])).is_err());
}

#[test]
fn disabled_grid_keys_must_already_be_selected() {
    let grid = Value::from_json(&json!({
        "selectable":true, "ids":[20,30,40], "rows":{"cells":[{},{},{}]},
        "disabledRows":[true,true,false], "selectionValue":[10,20]
    }));
    let allowed = json!([10,20,40]);
    assert_eq!(grid_selection(&grid, &allowed).unwrap().to_json(), allowed);
    assert!(grid_selection(&grid, &json!([10,20,30])).is_err());
    assert!(grid_selection(&grid, &json!(["30"])).is_err());
}

fn show(h: &PHost, ctx: &Ctx, scr: &Screen) -> Result<(Value, J)> {
    let v = h.rendering(|| ctx.run(&scr.expr, &scr.env))?;
    let j = view(h, &v, true)?;
    Ok((v, j))
}

fn refresh_ms(ctx: &Ctx) -> Option<i64> {
    ctx.next_refresh.get().map(|due| (due - chrono::Utc::now().timestamp_millis()).max(1))
}

/// Opens a screen and remembers it. Returns its id, title and contents.
pub fn open(h: &PHost, src: &J) -> Result<J> {
    if ["#parameters", "#recordActionParent", "#recordActionsDone"].iter().any(|k| src.get(*k).is_some()) {
        bail!("Open the process link on its screen")
    }
    open_screen(h, src)
}
fn open_screen(h: &PHost, src: &J) -> Result<J> {
    let mut ctx = Ctx::new(h);
    ctx.page_width = src["pageWidth"].as_u64();
    let scr = screen(h, &ctx, src)?;
    let task_host = scr.task.as_ref().map(|t| proc::with_types(h, &t.types)).transpose()?;
    let h = task_host.as_ref().unwrap_or(h);
    ctx.host = h;
    if src["kind"] == "preview" && src["performance"] == true { ctx.start_profile(); }
    let (_, j) = show(h, &ctx, &scr)?;
    let performance = ctx.finish_profile();
    let id = crate::auth::token();
    let mut src = src.clone();
    // Initial arguments now live in typed screen state. Never retain a second,
    // untyped copy of a process link parameter or an encrypted preview input.
    if let Some(obj) = src.as_object_mut() { obj.remove("#parameters"); }
    if src["kind"] == "preview" {
        for input in src["inputs"].as_object_mut().into_iter().flat_map(|m| m.values_mut()) {
            if Value::encrypted_type(s(input, "type")) { input["expr"] = J::Null; }
        }
    }
    if let Some(original) = &scr.original {
        // Keep the snapshot in private state alongside other sealed values.
        ctx.ui.borrow_mut().vars.entry("#record".into()).or_default().insert("original".into(), (original.clone(), 1));
    }
    if let Some(task) = &scr.task { src["#taskVersion"] = json!(task.version); }
    let hours: i32 = h.app.cfg.effective(&mut h.c.borrow_mut(), "cleanup.screen-hours")?.parse()?;
    h.c.borrow_mut().execute("insert into pp_ui values ($1,$2,$3,$4, now() + make_interval(hours => $5))", &[&id, &h.user.username, &src, &ctx.ui.borrow().to_json(), &hours])?;
    let cancel = match &scr.task { Some(t) => proc::cancellable_token(h, t)?.is_some(), None => false };
    let deadline = match &scr.task {
        Some(t) => h.c.borrow_mut().query_one("select deadline from pp_task where id=$1", &[&t.id])?.get::<_, Option<chrono::DateTime<chrono::Utc>>>(0),
        None => None,
    };
    let mut result = json!({ "screen": id, "form": scr.task.is_some() || scr.start.is_some(), "gridDownloads": grid_downloads(&src), "refreshMs": refresh_ms(&ctx), "responsive": ctx.responsive.get(), "zone": h.user.zone, "revision": 0, "title": scr.title, "task": scr.task.as_ref().map(|t| json!({"id":t.id, "cancel":cancel, "processPaused":t.held, "back":t.can_go_back, "shared":t.shared, "reassign":t.can_reassign(&h.user), "pool":t.handoff() == "pool", "return":t.can_give_back(), "returnAll":t.people, "deadline":deadline})), "ui": j, "record": record_meta(h, &ctx, &src, &scr.env)?, "vars": vars(h, &ctx, &src)? });
    if let Some(profile) = performance { result["performance"] = profile }
    Ok(result)
}
/// Current variables of an interface being designed, leaving out those inside rules it calls.
fn vars(h: &PHost, ctx: &Ctx, src: &J) -> Result<J> {
    if s(src, "kind") != "preview" { return Ok(J::Null) }
    let ui = ctx.ui.borrow();
    let own = |p: &str| p == "ri" || p.split('/').skip(1).all(|s| s.strip_prefix('L').is_some_and(|n| n.chars().all(|c| c.is_ascii_digit())));
    let mut out = json!({});
    for (scope, v) in ui.vars.iter().filter(|(k, _)| own(k)) { let d = if scope == "ri" { "ri" } else { "local" }; for (n, (x, _)) in v { let j = view(h, x, false)?; out[d][n] = if j.to_string().len() > 20_000 { json!({ "$long": x.items().len() }) } else { j } } }
    Ok(out)
}
/// Views and actions around a record or record list, limited to what this person may use.
fn record_meta(h: &PHost, ctx: &Ctx, src: &J, env: &Env) -> Result<J> {
    if src["kind"] == "record" && src["type"] == "papillon-user" {
        return Ok(json!({"views": [], "actions": []}))
    }
    let rt = match s(src, "kind") {
        "record" | "recordList" => h.reg.get(s(src, "type")),
        "page" => h.reg.named_site(s(src, "site")).and_then(|o| pages(h, &o.data["pages"]).into_iter().find(|p| p["url"] == src["page"])).and_then(|p| h.reg.get(p["target"].as_str()?)),
        _ => None,
    };
    let Some(rt) = rt.filter(|o| o.kind == "recordType") else { return Ok(J::Null) };
    let list = s(src, "kind") != "record";
    let show = |e: &str| e.trim().is_empty() || ctx.run(e, env).is_ok_and(|v| v.truthy());
    let actions: Vec<J> = rt.data["actions"].as_array().into_iter().flatten().filter(|a| (a["list"] == true) == list && a["target"].as_str().and_then(|t| h.reg.get(t)).is_some_and(|o| h.can(&o) >= Level::Viewer) && show(&visible(a))).map(|a| json!({ "uuid": a["uuid"], "target": a["target"], "description": a["description"], "icon": a["icon"], "dialogSize": a["dialogSize"], "title": if a["titleIsExpr"] == true { ctx.run(s(a, "title"), env).map(|v| v.to_text()).unwrap_or_default() } else { s(a, "title").into() } })).collect();
    let views: Vec<J> = rt.data["views"].as_array().into_iter().flatten().filter(|v| !list && show(&visible(v))).map(|v| { let n = s(v, "name"); json!({ "url": v["url"], "name": ctx.run(n, env).map(|x| x.to_text()).ok().filter(|x| !x.is_empty()).unwrap_or_else(|| if n.contains("SummaryViewName") { "Summary".into() } else { s(v, "url").into() }) }) }).collect();
    let (history, more) = if !list && rt.data["events"] == true {
        record_history(h, env, &rt, 0)?
    } else { (J::Null, false) };
    Ok(json!({ "type": rt.uuid, "headerColor": rt.data["headerColor"], "actions": actions, "views": views, "history": history, "more": more }))
}

fn record_history(h: &PHost, env: &Env, rt: &crate::store::Obj, page: i64) -> Result<(J, bool)> {
    let id = env.get("rv", "identifier").context("Missing record identifier")?;
    let guards = h.guards()?;
    Ok(guards.strip(records::Table::record(&h.reg, rt)?).history(&mut **h.c.borrow_mut(), &id.value, &h.reg, &guards, &Fields::new(), &h.reader(), page)?)
}

/// Handles one click or change: runs its saves, then evaluates the screen again.
const SENT: &str = "This form was already sent. Reload the page to send another";
/// What a submitted screen answered, for a browser that lost the answer and sends the same press again.
pub fn answered(h: &PHost, ev: &J) -> Result<Option<J>> {
    if s(ev, "key").is_empty() { return Ok(None) }
    Ok(h.c.borrow_mut().query_opt("select answer from pp_ui_done where screen=$1 and username=$2 and key=$3 and expires>now()", &[&s(ev, "screen"), &h.user.username, &s(ev, "key")])?.map(|r| r.get(0)))
}
/// The screen as its last change left it. Runs no saves and advances no timers.
fn unchanged_screen(h: &PHost, src: &J, st: &J, revision: u64) -> Result<J> {
    let mut ctx = Ctx::with_state(h, UiState::from_json(st));
    ctx.page_width = src["pageWidth"].as_u64();
    let scr = screen(h, &ctx, src)?;
    let task_host = scr.task.as_ref().map(|t| proc::with_types(h, &t.types)).transpose()?;
    let h = task_host.as_ref().unwrap_or(h);
    ctx.host = h;
    if scr.task.as_ref().is_some_and(|t| src["#taskVersion"] != t.version) { return crate::http::deny(409, "The process was upgraded. Reopen the task") }
    let (_, mut ui) = show(h, &ctx, &scr)?;
    show_drafts(&mut ui, &st["#descriptions"]);
    let record = if src["kind"] == "record" { record_meta(h, &ctx, src, &scr.env)? } else { J::Null };
    Ok(json!({ "ui": ui, "refreshMs": refresh_ms(&ctx), "responsive": ctx.responsive.get(), "revision": revision, "title": scr.title, "vars": vars(h, &ctx, src)?, "record": record }))
}
pub fn event(h: &PHost, ev: &J) -> Result<J> {
    let id = s(ev, "screen");
    // Names this change, so sending it again after a lost answer doesn't make it twice
    let key = Some(s(ev, "key")).filter(|k| !k.is_empty());
    if key.is_some_and(|k| k.len() > 64) { return crate::http::deny(400, "Invalid key") }
    let r = h.c.borrow_mut().query_opt("select source,state,once,spent,last_key from pp_ui where id=$1 and username=$2 and expires > now() for update", &[&id, &h.user.username])?;
    let Some(r) = r else { return answered(h, ev)?.context("This screen has expired. Reload the page") };
    let (mut src, mut st): (J, J) = (r.get(0), r.get(1));
    let (once, spent): (bool, bool) = (r.get(2), r.get(3));
    if src["kind"] == "portal" && h.portal_screen.borrow().as_deref() != Some(id) { return crate::http::deny(403, "Open the portal to use this form") }
    // The row lock orders writes; the revision also catches edits based on an older render.
    let revision = st["#revision"].as_u64().unwrap_or(0);
    if key.is_some() && r.get::<_, Option<&str>>(4) == key { return unchanged_screen(h, &src, &st, revision) }
    // The browser only asks whether this press arrived
    if ev["replay"] == true { return Ok(json!({ "unseen": true })) }
    if ev.get("revision").map_or(Some(0), J::as_u64) != Some(revision) {
        return crate::http::deny(409, "This screen changed. Reload before continuing")
    }
    // A width change is a queued refresh. Save the new width and revision
    // together so later events are validated against the same component tree.
    let resize = ev["refresh"] == true && ev["pageWidth"].as_u64().is_some_and(|w| w > 0 && Some(w) != src["pageWidth"].as_u64());
    if resize { src["pageWidth"] = ev["pageWidth"].clone() }
    let mut pending = st.as_object_mut().and_then(|m| m.remove("#descriptions")).unwrap_or(J::Null);
    let mut ctx = Ctx::with_state(h, UiState::from_json(&st));
    ctx.page_width = src["pageWidth"].as_u64();
    // Validate edits against the tree the user saw. Only a queued refresh advances timers.
    ctx.check_timers = ev["refresh"] == true;
    // Consume this child's completion under the parent screen lock. A stale
    // revision, failed render or lost response must not grant another rerun.
    if ctx.check_timers && ev.get("historyPage").is_none() {
        if let (Some(child), Some(done)) = (ev["recordAction"].as_str(), src.get_mut("#recordActionsDone").and_then(J::as_array_mut)) {
            if let Some(i) = done.iter().position(|x| x == child) {
                done.remove(i);
                ctx.record_action = true;
            }
        }
    }
    let scr = screen(h, &ctx, &src)?;
    let task_host = scr.task.as_ref().map(|t| proc::with_types(h, &t.types)).transpose()?;
    let h = task_host.as_ref().unwrap_or(h);
    ctx.host = h;
    if let Some(task) = &scr.task {
        if src["#taskVersion"] != task.version { return crate::http::deny(409, "The process was upgraded. Reopen the task") }
    }
    let profile = src["kind"] == "preview" && ev["performance"].as_bool().unwrap_or(src["performance"] == true);
    if profile && ev["refresh"] == true { ctx.start_profile(); }
    // Read the next page from the current screen without advancing its revision.
    if let Some(page) = ev.get("historyPage") {
        let page = page.as_u64().and_then(|n| u32::try_from(n).ok()).context("Invalid history page")? as i64;
        // Each page rereads earlier events, so keep the walk bounded.
        if page >= 50 { return crate::http::deny(400, "Only the latest 5,000 events can be listed. Narrow the history with filters") }
        if s(ev, "id").is_empty() && src["kind"] == "record" {
            let rt = h.reg.get(s(&src, "type")).filter(|o| o.data["events"] == true).context("History unavailable")?;
            let (events, more) = record_history(h, &scr.env, &rt, page)?;
            return Ok(json!({"events": events, "more": more}))
        }
        let tree = h.rendering(|| ctx.run(&scr.expr, &scr.env))?;
        let c = find(&tree, s(ev, "id")).filter(|c| matches!(kind(c).as_str(), "eventHistoryList" | "eventHistoryListField")).context("History unavailable")?;
        let result = event_list(h, c.fields().unwrap(), page, ev.get("reply").is_some())?;
        if let Some(reply) = ev.get("reply") {
            if src["kind"] == "portal" { return crate::http::deny(403, "Sign in to reply") }
            return crate::replies::post(h, &result, reply)
        }
        return Ok(result)
    }
    let (tree, mut ui) = show(h, &ctx, &scr)?;
    if ev["refresh"] == true {
        show_drafts(&mut ui, &pending);
        let mut state = ctx.ui.borrow().to_json();
        if let Some(m) = st.as_object_mut() { m.remove("#revision"); }
        let changed = resize || ctx.record_action || state != st;
        if changed {
            if !pending.is_null() { state["#descriptions"] = pending; }
            state["#revision"] = json!(revision + 1);
            h.c.borrow_mut().execute("update pp_ui set source=$2,state=$3,last_key=$4 where id=$1", &[&id, &src, &state, &key])?;
        }
        let mut result = json!({"ui": ui, "refreshMs": refresh_ms(&ctx), "responsive": ctx.responsive.get(), "revision": revision + u64::from(changed), "record": record_meta(h, &ctx, &src, &scr.env)?});
        if let Some(trace) = ctx.finish_profile() { result["performance"] = trace }
        return Ok(result)
    }
    let c = find(&tree, s(ev, "id")).context("That control is no longer on the screen")?;
    // A read-only browser can still be looked through; picked() leaves its selection alone
    if on(&c, "disabled") || on(&c, "readOnly") && papillon_expr::eval::browses(&kind(&c)).is_none() { bail!("This control can't be changed") }
    if let Some(q) = ev["suggest"].as_str() {
        if !kind(&c).starts_with("pickerField") { bail!("This control has no suggestions") }
        let (choices, more) = h.rendering(|| crate::pick::suggest(h, &ctx, &scr.env, &c, q, &ev["page"]))?;
        return Ok(json!({"suggestions": crate::pick::listed(&choices), "more": more, "revision": revision}))
    }
    if matches!(kind(&c).as_str(), "startProcessLink" | "recordActionItem") {
        if src["kind"] == "portal" { bail!("Process links require sign-in") }
        let mut start = if kind(&c) == "startProcessLink" {
            let model = c.field("processModel").context("Choose a process model")?.to_text();
            json!({"kind": "start", "model": model, "#parameters": c.field("processParameters").map(Value::to_storage)})
        } else {
            let Some(Value::Obj(action)) = c.field("action").filter(|v| matches!(v, Value::Obj(o) if o.kind == "recordAction")) else { bail!("Choose a record action") };
            let (rt, uuid) = action.id.split_once('/').context("Unknown record action")?;
            let record = h.reg.get(rt).context("Unknown record type")?;
            let a = crate::store::list(&record.data["actions"], "uuid", uuid).context("Unknown record action")?;
            json!({"kind": "start", "recordType": rt, "action": uuid, "model": a["target"], "id": c.field("identifier").map(Value::to_json)})
        };
        start["pageWidth"] = src["pageWidth"].clone();
        if kind(&c) == "recordActionItem" { start["#recordActionParent"] = json!(id); }
        let opened = open_screen(h, &start)?;
        let banner = c.field("bannerMessage").map(Value::to_text);
        return Ok(json!({"start": opened, "recordAction": kind(&c) == "recordActionItem", "bannerMessage": banner}))
    }
    let mut submit = false;
    let mut untouched = false;
    let opened = scr.original.as_ref().and(st["#record"]["original"].get(0)).map(Value::from_storage).zip(src["recordType"].as_str());
    if let Some(edit) = ev.get("editUpload") {
        edit_upload(h, &c, edit, &mut pending)?;
    } else if let Some(g) = ev["grid"].as_object() {
        // Paging, sorting and searching a grid
        let scope = c.field("#scope").map(|x| x.to_text()).context("That grid can't be changed")?;
        let mut ui = ctx.ui.borrow_mut();
        let m = ui.vars.entry(scope).or_default();
        if let Some(n) = g.get("start").and_then(|x| x.as_i64()) { m.insert("start".into(), (Value::Int(n.max(1)), 1)); }
        if let Some(t) = g.get("search").and_then(|x| x.as_str()) { m.insert("search".into(), (Value::text(t), 1)); m.insert("start".into(), (Value::Int(1), 1)); }
        if let Some(fs) = g.get("filters").and_then(|x| x.as_object()) {
            // The choices made in each user filter, by filter and option ID
            let v: Fields = fs.iter().take(50).map(|(k, v)| (k.clone(), Value::list(v.as_array().into_iter().flatten().take(200).map(|x| Value::text(x.as_str().map(String::from).unwrap_or_else(|| x.to_string()))).collect()))).collect();
            m.insert("filters".into(), (Value::map(v), 1)); m.insert("start".into(), (Value::Int(1), 1));
        }
        if let Some(i) = g.get("sort").and_then(|x| x.as_i64()) {
            let col = c.field("columns").map(|v| v.items()).unwrap_or_default().get(i.max(0) as usize).cloned().context("No such column")?;
            let f: Fields = [("#t".to_string(), Value::text("sortInfo")), ("field".to_string(), col.field("sortField").cloned().context("This column can't be sorted")?), ("ascending".to_string(), Value::Bool(g.get("asc").and_then(|x| x.as_bool()).unwrap_or(true)))].into_iter().collect();
            m.insert("sort".into(), (Value::map(f), 1));
            m.insert("start".into(), (Value::Int(1), 1));
        }
        if let Some(Value::Func(save)) = c.field("pagingSaveInto") {
            if let Closure::Lazy(e, en) = &**save {
                let primary = m.get("sort").map(|x| &x.0).or_else(|| c.field("initialSorts"));
                let mut sorts = primary.map(Value::items).unwrap_or_default();
                sorts.extend(c.field("secondarySorts").map(Value::items).unwrap_or_default());
                let page = Value::map([
                    ("startIndex".into(), m.get("start").map_or(Value::Int(1), |x| x.0.clone())),
                    ("batchSize".into(), c.field("batch").cloned().unwrap_or(Value::Int(10))),
                    ("sort".into(), match sorts.len() { 0 => Value::Null, 1 => sorts.remove(0), _ => Value::list(sorts) }),
                ].into_iter().collect());
                drop(ui);
                ctx.exec_saves(e, en, &page)?;
            }
        }
    } else if let Some(order) = ev["value"]["order"].as_array().filter(|_| kind(&c) == "gridLayout") {
        if !on(&c, "allowRowReordering") || on(&c, "readOnly") || on(&c, "disabled") { bail!("The rows of this grid can't be moved") }
        let order = order.iter().map(|n| n.as_u64().map(|n| n as usize)).collect::<Option<Vec<_>>>().context("Send the rows in their new order")?;
        ctx.reorder(&c, &order)?;
    } else {
        submit = on(&c, "submit") || kind(&c) == "submitLink";
        // A named group opts in even on a non-submit button. An explicit
        // validate: false (for example Cancel) takes precedence over the group.
        let button = matches!(kind(&c).as_str(), "buttonWidget" | "submitLink");
        let group = if button { c.field("validationGroup").map(|g| g.to_text()).unwrap_or_default().trim().to_string() } else { String::new() };
        let check = (button || submit) && !(kind(&c) == "submitLink" && on(&c, "skipValidation")) && c.field("validate").filter(|v| !v.is_null()).map_or(submit || !group.is_empty(), Value::truthy);
        if check { let mut p = vec![]; problems(&tree, &group, &ev["componentValidations"], &mut p); if !p.is_empty() { return Ok(json!({ "problems": p })) } }
        // A record action may start another process inside saveInto, before the
        // start form itself submits. Serialize the comparison with that write.
        if let Some((original, rt)) = &opened {
            let key = Value::from_json(&src["id"]);
            if submit && check { check_original(h, rt, &key, original)? }
            else if !submit { untouched = unchanged(h, rt, &key, original)? }
        }
        // Before anything is saved. Completing the task looks again, under the locks
        if submit && scr.task.as_ref().is_some_and(|t| t.held) { return proc::pause::stopped() }
        if submit && once && spent { return crate::http::deny(409, SENT) }
        let browsed = papillon_expr::eval::browses(&kind(&c)).map(|(people, _)| picked(&c, people, &ev["value"])).transpose()?;
        let v = if browsed.is_some() { Value::Null } else { incoming(h, &ctx, &scr.env, &c, &ev["value"], &mut pending)? };
        let target;
        let which = match kind(&c).as_str() {
            "pluginField" => {
                target = format!("#save:{}",s(ev,"parameter"));
                target.as_str()
            }
            "tabLayout" => "selectedTabSaveInto",
            "gridField" | "gridLayout" => "selectionSaveInto",
            "hierarchyBrowserFieldColumns" if ev["value"]["select"] == true => "selectionSaveInto",
            "hierarchyBrowserFieldColumns" | "hierarchyBrowserFieldTree" => "pathSaveInto",
            _ => "saveInto",
        };
        // This control may file the uploads itself, and a filed document keeps the name and description it had
        forget_filed(h, &mut pending)?;
        describe(h, &tree, &pending, true)?;
        // a!submitUploadedFiles() files what the screen's uploads hold, as the person saw them when they clicked
        h.uploads.replace(Some(uploads(&tree)));
        let save = |which: &str, v: &Value| c.field(which).map(|f| match f { Value::Func(f) => match &**f { Closure::Lazy(e, en) => ctx.exec_saves(e, en, v), _ => Ok(()) }, _ => Ok(()) });
        let saves = match &browsed {
            Some(l) => l.iter().map(|(which, v)| save(which, v)).collect::<Option<Result<(), _>>>(),
            None => save(which, &v),
        };
        h.uploads.replace(None);
        if !submit { forget_filed(h, &mut pending)? }
        if let Some(r) = saves { r? }
        else if !submit && kind(&c) != "buttonWidget" && kind(&c) != "dynamicLink" { bail!("This control doesn't save anything") }
    }
    // A draft saved by this form is no one else's change. Anyone's earlier change still counts
    if let Some((_, rt)) = opened.as_ref().filter(|_| untouched && h.wrote.get()) {
        let cols = h.record_table(&Value::obj("recordType", *rt))?.cols;
        if let Some(r) = row(h, rt, &src["id"], vec![])? {
            ctx.ui.borrow_mut().vars.entry("#record".into()).or_default().insert("original".into(), (snapshot(&cols, &r), 1));
        }
    }
    // One solved check, one change: writing again needs the page opened, and checked, again.
    // The error rolls back what this event wrote
    if once && h.wrote.get() { if spent { return crate::http::deny(409, SENT) } h.c.borrow_mut().execute("update pp_ui set spent=true where id=$1", &[&id])?; }
    if submit && once { h.c.borrow_mut().execute("update pp_ui set spent=true where id=$1", &[&id])?; }
    if submit {
        // The submit button's own saves may change an upload's target or files: file against the form as it is now
        let (now, _) = show(h, &ctx, &scr)?;
        describe(h, &now, &pending, false)?;
        pending = J::Null;
        file_uploads(h, &uploads(&now), None)?;
        let mut next = None;
        if let Some(t) = &scr.task {
            proc::complete(h, t, saved(&ctx, "ac", &t.inputs))?;
            next = proc::follow(h, t)?;
        }
        let mut stopped = None;
        if let Some((m, pv)) = &scr.start {
            let o = h.reg.get(m).context("This action isn't here")?;
            let values = saved(&ctx, "pv", pv);
            let cancelled = values.get("cancel").is_some_and(Value::truthy);
            let started = match (values.get("papillonOriginal"), values.get("identifier"), src["recordType"].as_str()) {
                (Some(original), Some(key), Some(rt)) if !cancelled => {
                    check_original(h, rt, key, original)?;
                    let original = opened.as_ref().map(|(v, _)| v).unwrap_or(original);
                    proc::start_update(h, &o, &values, papillon_process::RecordUpdate {
                        record_type: rt.into(), key: key.to_storage(), original: original.to_storage(),
                    })?
                }
                _ => proc::start(h, &o, &values, None)?,
            };
            stopped = proc::stopped_at(h, started.id)?;
            // Commit the right to refresh together with the successful start.
            // Closing a dialog, a validation error or a cancelled form grants none.
            if let Some(parent) = src["#recordActionParent"].as_str().filter(|_| !cancelled) {
                let mut c = h.c.borrow_mut();
                if let Some(row) = c.query_opt("select source->'#recordActionsDone' from pp_ui where id=$1 and username=$2 and expires>now() for update", &[&parent, &h.user.username])? {
                    let prior = row.get::<_, Option<J>>(0).unwrap_or_default();
                    let mut done = prior.as_array().cloned().unwrap_or_default();
                    done.push(json!(id));
                    // Bound outstanding completions if the user leaves the page open.
                    if done.len() > 20 { done.remove(0); }
                    c.execute("update pp_ui set source=jsonb_set(source,'{#recordActionsDone}',$2) where id=$1", &[&parent, &J::Array(done)])?;
                }
            }
            if o.model()?.nodes.iter().filter(|n| n.kind == "core.0" && !n.message_start && n.schedule.is_none()).count() == 1 {
                next = proc::next_task(h, started.id, 0, 0)?;
            }
        }
        if scr.task.is_some() || scr.start.is_some() {
            h.c.borrow_mut().execute("delete from pp_ui where id=$1", &[&id])?;
            let mut response = json!({ "done": true });
            if let Some((step, reason)) = stopped {
                response["stopped"] = json!(step);
                // Workers can't open the process, and the reason can name things they don't know
                if h.user.designer() { response["reason"] = json!(reason); }
            }
            // Refresh a surviving record after an action, or return to the list after deletion.
            if let (Some(_), Some(rt), Some(_)) = (&scr.start, src["recordType"].as_str(), src["action"].as_str()) {
                if !src["id"].is_null() && row(h, rt, &src["id"], vec![])?.is_none() {
                    response["recordGone"] = json!(true);
                }
            }
            if let Some(task) = next { response["nextTask"] = json!(task) }
            if key.is_some() { h.c.borrow_mut().execute("insert into pp_ui_done(screen,username,key,answer,expires) values ($1,$2,$3,$4,now()+interval '10 minutes')", &[&id, &h.user.username, &key, &response])?; }
            return Ok(response)
        }
    }
    ctx.next_refresh.set(None);
    // Inputs bound from the screen's state (a start form's pv!, a task's ac!) are bound again, so what was just saved shows at once
    let scr = screen(h, &ctx, &src)?;
    if profile { ctx.start_profile(); }
    let (_, mut j) = show(h, &ctx, &scr)?;
    show_drafts(&mut j, &pending);
    let performance = ctx.finish_profile();
    let mut state = ctx.ui.borrow().to_json();
    if !pending.is_null() { state["#descriptions"] = pending; }
    state["#revision"] = json!(revision + 1);
    h.c.borrow_mut().execute("update pp_ui set state=$2,last_key=$3 where id=$1", &[&id, &state, &key])?;
    let record = if src["kind"] == "record" { record_meta(h, &ctx, &src, &scr.env)? } else { J::Null };
    let mut result = json!({ "ui": j, "refreshMs": refresh_ms(&ctx), "responsive": ctx.responsive.get(), "revision": revision + 1, "title": scr.title, "vars": vars(h, &ctx, &src)?, "record": record });
    if let Some(profile) = performance { result["performance"] = profile }
    if let Some(t) = &scr.task { result["processPaused"] = json!(t.held); }
    Ok(result)
}
impl crate::store::Registry { pub fn named_site(&self, url: &str) -> Option<crate::store::Obj> { self.of("site").into_iter().find(|o| o.data["urlStub"] == url) } }

#[test]
fn the_case_sample_keeps_its_ids() {
    // A rebuilt sample with new IDs would be added beside the installed one instead of updating it: run tools/keep_ids.py
    let k = papillon_package::read(include_bytes!("../../../examples/case-management.zip")).unwrap();
    assert!(k.objects.iter().any(|o| o.uuid == "ae240c90-b55c-48d2-a878-938b5b7663a9" && o.name == "Case Control Panel"));
}
