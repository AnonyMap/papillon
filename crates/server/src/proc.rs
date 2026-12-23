//! Running processes: starting, tasks, timers and recovery.
use crate::auth::User;
use crate::db::Conn;
use crate::host::PHost;
use crate::store::Obj;
use crate::App;
use anyhow::{bail, Context, Result};
use papillon_expr::value::Fields;
use papillon_expr::{Ctx, Value};
use papillon_process::{Engine, Flow, RecordUpdate, Started, State};
use serde_json::Value as J;

mod alerts;
mod details;
pub use details::details;
pub(crate) mod pause;
mod repair;
mod schedule;
pub use alerts::alerts;
pub use pause::control;
pub use repair::{can_repair, repair, repair_view, still_stopped};
pub use schedule::publish_timers;

/// Both callers are in a transaction. A sparse substring match can read
/// the entire history. Never return a partial selection for a bulk action.
pub fn list_rows(c: &mut impl postgres::GenericClient, sql: &str, args: &[&(dyn postgres::types::ToSql + Sync)]) -> Result<Vec<postgres::Row>> {
    #[cfg(not(target_arch = "wasm32"))]
    let old: String = c.query_one("select setting,
        set_config('statement_timeout',least(nullif(setting::int,0),1600)::text,true)
        from pg_settings where name='statement_timeout'", &[])?.get(0);
    let rows = c.query(sql, args);
    #[cfg(not(target_arch = "wasm32"))]
    if let Err(e) = &rows {
        if e.code() == Some(&postgres::error::SqlState::QUERY_CANCELED) {
            return crate::http::deny(422, "Process search took too long. Narrow the search by status or use a more specific filter.");
        }
    } else {
        c.query_one("select set_config('statement_timeout',$1,true)", &[&old])?;
    }
    Ok(rows?)
}

fn fields(j: &J) -> Fields { Value::from_storage(j).fields().cloned().unwrap_or_default() }
fn word(f: Flow) -> &'static str { match f { Flow::Active => "active", Flow::Completed => "completed", Flow::Failed => "paused" } }

/// Starts a process inside the caller's transaction. `parent` is (process, step) for a synchronous subprocess.
pub fn start(h: &PHost, o: &Obj, given: &Fields, parent: Option<(i64, i64)>) -> Result<Started> {
    start_at(h, o, given, parent, Entry::Manual(None))
}
pub fn start_update(h: &PHost, o: &Obj, given: &Fields, update: RecordUpdate) -> Result<Started> {
    start_at(h, o, given, None, Entry::Manual(Some(update)))
}
enum Entry {
    Manual(Option<RecordUpdate>),
    Message(i64, Fields),
    Timer(i64),
}
/// Counts something for the rest of this transaction. A savepoint that is undone takes its counts with it.
fn bump(h: &PHost, what: &str, by: i32) -> Result<i32> {
    Ok(h.c.borrow_mut().query_one("select set_config($1, (coalesce(nullif(current_setting($1, true), ''), '0')::int + $2)::text, true)::int", &[&what, &by])?.get(0))
}
fn start_at(h: &PHost, o: &Obj, given: &Fields, parent: Option<(i64, i64)>, entry: Entry) -> Result<Started> {
    let current = h.scoped(h.current.clone(), h.user.clone());
    let h = &current;
    let m = o.model()?;
    let depth: i64 = match parent { Some((p, _)) => h.c.borrow_mut().query_one("with recursive a(id,n) as (select $1::bigint,1::bigint union all select p.parent,n+1 from pp_process p join a on p.id=a.id where p.parent is not null and n<60) select max(n) from a", &[&p])?.get(0), None => 0 };
    if depth > 50 { bail!("Subprocesses are nested more than 50 deep. {} may be starting itself", o.name) }
    // A process can also start itself without waiting for it. Those run here too, one inside the other
    if bump(h, "papillon.start_depth", 1)? > 50 { bail!("Processes are starting others more than 50 deep. {} may be starting itself", o.name) }
    if bump(h, "papillon.starts", 1)? > 5000 { bail!("This started more than 5,000 processes at once. {} may be starting itself", o.name) }
    let mut pvs = Engine::initial_pvs(&m, given)?;
    let versions = crate::pins::versions(&h.reg, &m, &pvs)?;
    let initiator = h.user.username.clone();
    let id: i64 = h.c.borrow_mut().query_one("insert into pp_process(model,model_version,name,status,pvs,state,initiator,parent,parent_token,portal_screen,type_versions) values ($1,$2,$3,'active','{}','{}',$4,$5,$6,case when $7::bigint=0 then $8::text else (select portal_screen from pp_process where id=$7) end,$9) returning id", &[&o.uuid, &o.version, &o.name, &initiator, &parent.map(|p| p.0), &parent.map(|p| p.1), &h.pid.get(), &*h.portal_screen.borrow(), &versions])?.get(0);
    let outer = h.pid.replace(id);
    let _waits = h.nested(outer);
    let mut e = Engine { model: &m, host: h, pid: id, initiator, started: chrono::Utc::now().naive_utc(), name: String::new() };
    let name = if m.process_name.is_empty() { o.name.clone() } else if m.process_name.trim_start().starts_with('=') { Ctx::new(h).run(&m.process_name, &e.env(&pvs, None)).map(|v| v.to_text()).unwrap_or_else(|_| o.name.clone()) } else { m.process_name.clone() };
    e.name = name.chars().take(500).collect();
    h.c.borrow_mut().execute("update pp_process set name=$2 where id=$1", &[&id, &e.name])?;
    let mut s = match entry {
        Entry::Timer(node) => e.event_entry(node),
        Entry::Message(node, ac) => {
            let mut s = e.event_entry(node);
            let token = s.tokens[0].clone();
            e.finish(&mut s, &mut pvs, &token, ac)?;
            s
        }
        Entry::Manual(update) => {
            let mut s = e.start();
            s.update = update;
            if s.tokens.is_empty() { bail!("This model needs a message start event or a scheduled start") }
            s
        }
    };
    let f = e.run(&mut s, &mut pvs);
    persist(h, &e, &mut s, &pvs, f)?;
    h.pid.set(outer);
    bump(h, "papillon.start_depth", -1)?;
    Ok(Started { id, finished: (f == Flow::Completed).then_some(pvs) })
}
fn persist(h: &PHost, e: &Engine, s: &mut State, pvs: &Fields, f: Flow) -> Result<()> {
    let id = e.pid;
    for t in &mut s.tokens {
        if t.state != "error" { t.alerted = false; continue }
        if !t.alerted {
            alerts::notify_error(h, e, t, pvs)?;
            t.alerted = true;
        }
    }
    if f == Flow::Failed { for t in s.tokens.iter().filter(|t| t.state == "error") { h.app.log.error(&format!("process {id} paused at step {}: {}", t.node, t.message)) } }
    let mut c = h.c.borrow_mut();
    if !s.events.is_empty() {
        c.execute("insert into pp_process_steps(process,events) values($1,$2)", &[&id, &serde_json::to_value(&s.events)?])?;
    }
    // A finished process no longer needs its data types pinned, so their history can be cleaned up
    c.execute("update pp_process set state=$2, pvs=$3, status=$4, ended_at=case when $4='completed' then now() end, type_versions=case when $4='completed' then null else type_versions end where id=$1", &[&id, &serde_json::to_value(&*s)?, &Value::map(pvs.clone()).to_storage(), &word(f)])?;
    // Tasks whose step is gone (terminated or timed out) close with it
    let open: Vec<i64> = s.tokens.iter().filter(|t| t.state == "task").map(|t| t.id).collect();
    c.execute("update pp_task set status='cancelled', completed_at=now() where process=$1 and status in ('assigned','accepted') and not (token = any($2))", &[&id, &open])?;
    // So do subprocesses nothing waits for any more
    if e.model.nodes.iter().any(|n| n.kind == "internal.38") {
        let waiting: Vec<i64> = s.tokens.iter().filter(|t| t.state == "sub" && f != Flow::Completed).map(|t| t.id).collect();
        let orphans = c.query("update pp_process set status='cancelled', ended_at=now(), type_versions=null, held_by='{}', pending_children='[]'
            where parent=$1 and status in ('active','paused') and not (parent_token = any($2)) returning id", &[&id, &waiting])?.iter().map(|r| r.get(0)).collect();
        close(&mut c, orphans)?;
    }
    Ok(())
}
/// Take a snapshot of active subscriptions in the sender's transaction. Address
/// jobs to token IDs so a delayed delivery can never wake a later iteration.
pub fn send_message(h: &PHost, model: &str, key: &str, body: &Value) -> Result<i64> {
    let n = match_message(h, model, key, body, None)?;
    // The sender, or whoever started it, may only begin to wait for this later in the same run, a reply for example.
    // Look once more when that run is saved
    if n == 0 && h.pid.get() != 0 {
        h.c.borrow_mut().execute("insert into pp_job(kind,payload,run_at) values('message-late',$1 || jsonb_build_object('sent',now()::text),now())",
            &[&serde_json::json!({"model":model,"key":key,"body":body.to_json(),"sender":h.user.username})])?;
    }
    Ok(n)
}
/// With `sent`, only processes that were already running then can still take it.
fn match_message(h: &PHost, model: &str, key: &str, body: &Value, sent: Option<&str>) -> Result<i64> {
    if key.trim().is_empty() || key.len() > 512 { bail!("A message needs a correlation value of 1 to 512 bytes") }
    let body = body.to_json();
    if serde_json::to_vec(&body)?.len() > 65536 { bail!("A message is limited to 64 KiB") }
    let inputs: Fields = [("Body".into(), Value::from_json(&body)), ("Correlation".into(), Value::text(key)),
        ("Sender".into(), Value::obj("user", &h.user.username))].into_iter().collect();
    let candidates = h.c.borrow_mut().query("select p.id,p.model_version,p.initiator,p.started_at,p.pvs,p.type_versions,t,p.name
        from pp_process p cross join lateral jsonb_array_elements(p.state->'tokens') t
        where p.model=$1 and (p.status='active' or p.held_by<>'{}') and ($2 or lower(p.initiator)=lower($3))
          and t->>'state'='message' and t->>'correlation'=$4 and ($5::text is null or p.started_at <= $5::text::timestamptz)
        order by p.id,t->>'id' limit 1001", &[&model, &h.user.admin(), &h.user.username, &key, &sent])?;
    if candidates.len() > 1000 { bail!("More than 1,000 listeners match this message key") }
    // A step that sends as its designer doesn't lend those rights to whoever edits the receiving model
    let taker = || h.scoped(h.reg.clone(), h.runner.clone().unwrap_or_else(|| h.user.clone()));
    let mut count = 0;
    for r in candidates {
        let pid: i64 = r.get(0);
        let m = self::model(h, model, r.get(1))?;
        let t: papillon_process::engine::Token = serde_json::from_value(r.get(6))?;
        let n = m.nodes.iter().find(|n| n.id == t.node).context("Missing listener")?;
        if !n.message_filter.trim().is_empty() {
            let scoped = with_types(&taker(), &r.get(5))?;
            scoped.pid.set(pid);
            let e = Engine { model: &m, host: &scoped, pid, initiator: r.get(2), started: r.get::<_, chrono::DateTime<chrono::Utc>>(3).naive_utc(), name: r.get(7) };
            let env = e.env(&fields(&r.get(4)), Some(&t));
            for (k, v) in &inputs { env.set("ac", k, v.clone()) }
            // A listener whose filter fails just doesn't match: it mustn't stop the message reaching the others
            match Ctx::new(&scoped).run(&n.message_filter, &env) {
                Ok(v) if v.truthy() => {}
                Ok(_) => continue,
                Err(e) => { h.app.log.warn(&format!("process {pid}: message filter failed: {e}")); continue }
            }
        }
        let payload = serde_json::json!({"process":pid,"token":t.id,"body":body,"sender":h.user.username});
        count += h.c.borrow_mut().execute("insert into pp_job(kind,payload,run_at) values('message',$1,now()) on conflict do nothing", &[&payload])?;
    }
    if sent.is_some() { return Ok(count as i64) }
    let o = h.current.get(model).context("Missing receiving model")?;
    let m = o.model()?;
    let mut failed = None;
    for n in m.nodes.iter().filter(|n| n.kind == "core.0" && n.message_start) {
        if !n.message_filter.trim().is_empty() {
            let env = papillon_expr::Env::root();
            for (k, v) in &inputs { env.set("ac", k, v.clone()) }
            match Ctx::new(&taker()).run(&n.message_filter, &env) {
                Ok(v) if v.truthy() => {}
                Ok(_) => continue,
                Err(e) => { h.app.log.warn(&format!("{}: message start filter failed: {e}", o.name)); continue }
            }
        }
        // Processes started by messages can send messages that start more. Count them for the whole transaction
        if bump(h, "papillon.message_starts", 1)? > 200 { bail!("Messages started more than 200 processes at once. A process may be messaging itself") }
        if bump(h, "papillon.message_depth", 1)? > 10 { bail!("Messages are starting processes more than 10 deep. A process may be messaging itself") }
        let outer = h.pid.get();
        // A start that can't take the message mustn't keep it from the others
        match h.step(|| start_at(&taker(), &o, &Fields::new(), None, Entry::Message(n.id, inputs.clone())).map_err(|e| papillon_expr::ExprError::new(format!("{e:#}")))) {
            Ok(_) => count += 1,
            Err(e) => { h.pid.set(outer); h.app.log.error(&format!("{}: a message couldn't start it: {e}", o.name)); failed = Some(e) }
        }
        bump(h, "papillon.message_depth", -1)?;
    }
    if let (0, Some(e)) = (count, failed) { bail!("{} couldn't start with this message: {e}", o.name) }
    Ok(count as i64)
}

/// Overlay only the changed types. Permissions, rules and other objects stay live.
/// Missing history must never silently change the meaning of a waiting step.
pub fn with_types<'a>(h: &PHost<'a>, versions: &J) -> Result<PHost<'a>> {
    let mut reg = h.current.clone();
    for (id, v) in versions.as_object().into_iter().flatten() {
        if reg.get(id).is_some_and(|o| o.kind == "datatype" && v == o.version) { continue }
        let version = i32::try_from(v.as_i64().context("Invalid data type version")?)?;
        let row = h.c.borrow_mut().query_opt("select xml from pp_object_version where uuid=$1 and version=$2", &[id, &version])?
            .with_context(|| format!("Missing version {version} of {id}"))?;
        // A deleted type has no live registry entry. Its schema identifies itself.
        let old = papillon_package::parse_object(id, row.get(0))?;
        anyhow::ensure!(old.uuid == *id && old.kind == "datatype", "Invalid history for {id}");
        std::sync::Arc::make_mut(&mut reg).put(crate::store::ObjInner::of(old, version));
    }
    Ok(h.scoped(reg, h.user.clone()))
}

// Take process locks before any task lock. A child can finish its parent,
// and cancellation walks the same tree in the opposite direction.
pub(crate) fn lock_tree(h: &PHost, id: i64) -> Result<()> {
    h.c.borrow_mut().query("with recursive ancestors as (
        select id,parent from pp_process where id=$1
        union select p.id,p.parent from pp_process p join ancestors a on p.id=a.parent
    ), tree(id) as (
        select id from ancestors where parent is null
        union select p.id from pp_process p join tree t on p.parent=t.id where p.status in ('active','paused')
    ) select p.id from pp_process p join tree t on t.id=p.id order by p.id for update of p", &[&id])?;
    Ok(())
}

/// Locks a process, lets `act` move it, runs it on, and passes results to a waiting parent.
fn resume(h: &PHost, id: i64, act: &dyn Fn(&Engine, &mut State, &mut Fields) -> Result<bool>) -> Result<bool> {
    lock_tree(h, id)?;
    let r = h.c.borrow_mut().query_opt("select model,model_version,state,pvs,initiator,parent,parent_token,status,started_at,type_versions,name,held_by<>'{}' from pp_process where id=$1 for update", &[&id])?;
    let Some(r) = r else { return Ok(false) };
    if matches!(r.get::<_, String>(7).as_str(), "completed" | "cancelled") { return Ok(false) }
    if r.get::<_,bool>(11) { return pause::stopped() }
    let scoped = with_types(h, &r.get(9))?;
    let h = &scoped;
    let uuid: String = r.get(0);
    let m = model(h, &uuid, r.get(1))?;
    let mut s: State = serde_json::from_value(r.get(2))?;
    let mut pvs = fields(&r.get(3));
    let outer = h.pid.replace(id);
    let waits = h.nested(outer);
    let e = Engine { model: &m, host: h, pid: id, initiator: r.get(4), started: r.get::<_, chrono::DateTime<chrono::Utc>>(8).naive_utc(), name: r.get(10) };
    // Old states have no launch zone. Pin the initiator's current zone
    // before an assignee or designer can schedule the next wait.
    if s.zone.is_empty() { s.zone = initiator(&mut h.c.borrow_mut(), e.initiator.clone())?.zone; }
    if !act(&e, &mut s, &mut pvs)? { h.pid.set(outer); return Ok(false) }
    let f = e.run(&mut s, &mut pvs);
    persist(h, &e, &mut s, &pvs, f)?;
    h.pid.set(outer);
    drop(waits);
    if let (Flow::Completed, Some(p), Some(t)) = (f, r.get::<_, Option<i64>>(5), r.get::<_, Option<i64>>(6)) {
        pause::child_result(h, p, t, pvs, None)?;
    }
    Ok(true)
}
/// Running processes keep the version of the model they started with.
pub(crate) fn model(h: &PHost, uuid: &str, v: i32) -> Result<std::sync::Arc<papillon_process::Model>> {
    if let Some(o) = h.reg.get(uuid).filter(|o| o.version == v) { return o.model() }
    let r = h.c.borrow_mut().query_opt("select xml from pp_object_version where uuid=$1 and version=$2", &[&uuid, &v])?;
    match r { Some(r) => Ok(std::sync::Arc::new(papillon_process::parse(r.get(0))?)), None => h.reg.get(uuid).context("This process's model was deleted")?.model() }
}

/// Move a waiting instance without replaying steps, replacing tasks, or rescheduling jobs.
pub fn upgrade(h: &PHost, id: i64, expected: Option<i32>) -> Result<()> {
    if !h.user.admin() { return crate::http::deny(403, "Only administrators can upgrade processes") }
    lock_tree(h, id)?;
    let mut c = h.c.borrow_mut();
    let row = c.query_opt("select model,model_version,status,state,pvs,type_versions,held_by<>'{}' from pp_process where id=$1 for update", &[&id])?.context("No such process")?;
    if row.get::<_,bool>(6) { return pause::stopped() }
    let uuid: String = row.get(0);
    let version: i32 = row.get(1);
    if !matches!(row.get::<_, String>(2).as_str(), "active" | "paused") { bail!("This process has already ended") }
    let latest = c.query_opt("select version,xml from pp_object where uuid=$1 and kind='processModel' and not deleted and data->>'published' is distinct from 'false' for share", &[&uuid])?.context("The model is missing or unpublished")?;
    let target: i32 = latest.get(0);
    if expected.is_some_and(|v| v != target) { return crate::http::deny(409, "The model changed. Refresh before upgrading") }
    if version >= target { bail!("This process already uses the latest version") }
    let original = c.query_opt("select xml from pp_object_version where uuid=$1 and version=$2", &[&uuid, &version])?.context("The original model version is unavailable")?;
    let old = papillon_process::parse(original.get(0))?;
    let new = papillon_process::parse(latest.get(1))?;
    let state: State = serde_json::from_value(row.get(3))?;
    let check = |step: i64| -> Result<()> {
        let before = old.nodes.iter().find(|n| n.id == step).context("Unknown step in the running process")?;
        let after = new.nodes.iter().find(|n| n.id == step).with_context(|| format!("Step {step} ({}) is missing from version {target}", before.name))?;
        if before.kind != after.kind || before.uuid != after.uuid { bail!("Step {step} ({}) was replaced", before.name) }
        // Pending jobs reference these settings by index. They cannot safely be reinterpreted.
        let waiting = |n: &papillon_process::model::Node| serde_json::json!([n.join, n.multi, n.escalations, n.exceptions, n.timers, n.repeat, n.quick_task, n.conditions, n.message_filter, n.sub, (n.kind == "papillon.receive-message").then_some(&n.params)]);
        if waiting(before) != waiting(after) { bail!("Waiting settings changed for step {step} ({})", before.name) }
        if before.kind == "internal.17" {
            let inputs = |n: &papillon_process::model::Node| n.params.iter().map(|p| (p.name.clone(), p.ty.clone())).collect::<Vec<_>>();
            if inputs(before) != inputs(after) { bail!("Task inputs changed for step {step} ({})", before.name) }
        }
        if before.join != papillon_process::model::Join::Each || matches!(before.kind.as_str(), "core.2" | "core.5") {
            let incoming = |m: &papillon_process::Model| m.nodes.iter().filter(|n| n.to.iter().any(|c| c.to == step)).map(|n| (n.id, n.uuid.clone())).collect::<std::collections::BTreeSet<_>>();
            if incoming(&old) != incoming(&new) { bail!("Incoming paths changed for waiting gateway {step}") }
        }
        Ok(())
    };
    for token in &state.tokens { check(token.node)? }
    for step in &state.quick { check(*step)? }
    for step in state.first.keys() { check(*step)? }
    for (step, arrivals) in &state.arrived { if !arrivals.is_empty() { check(*step)? } }
    // The last edge into a join can survive even when a new route cuts off
    // its source. Quick task copies finish without following that route.
    let live: Vec<_> = state.tokens.iter().filter(|t| t.quick_by.is_none()).map(|t| t.node).collect();
    if let Some(reason) = new.stuck_join(&state.arrived, &live) {
        bail!("Cannot upgrade to version {target}. {reason}")
    }
    for pv in &old.pvs {
        if !new.pvs.iter().any(|p| p.name == pv.name && p.ty == pv.ty) { bail!("Process variable {} was removed or changed type", pv.name) }
    }
    let mut vars = fields(&row.get(4));
    for (name, value) in Engine::initial_pvs(&new, &Fields::new())? { vars.entry(name).or_insert(value); }
    // The new version was saved against today's types, so it runs with them
    drop(c);
    let types = crate::pins::versions(&h.reg, &new, &vars)?;
    let mut c = h.c.borrow_mut();
    c.execute("update pp_process set model_version=$2,pvs=$3,type_versions=$4 where id=$1", &[&id, &target, &Value::map(vars).to_storage(), &types])?;
    crate::store::audit(&mut **c, &h.user.username, "process-upgrade", &id.to_string(), &format!("Version {version} to {target}"))
}

/// How many copies of one quick task a person can have open in one process. Each is kept in the process's state.
const QUICK_OPEN: usize = 50;
fn quick_name(h: &PHost, e: &Engine, s: &State, pvs: &Fields, node: i64) -> Option<String> {
    let (name, people) = h.step(|| e.quick_offer(s, pvs, node)).ok()?;
    people.iter().any(|v| {
        let (kind, id) = h.task_assignee(v);
        (kind == "group" && h.user.groups.contains(&id)) || (kind == "user" && h.user.username.eq_ignore_ascii_case(&id))
    }).then_some(name)
}

/// The step a process that was just started has failed on, and why.
pub fn stopped_at(h: &PHost, id: i64) -> Result<Option<(String, String)>> {
    let row = h.c.borrow_mut().query_opt("select model,model_version,(select t from jsonb_array_elements(state->'tokens') t where t->>'state'='error' limit 1)
        from pp_process where id=$1 and status='paused'", &[&id])?;
    let Some(row) = row else { return Ok(None) };
    let Some(token) = row.get::<_, Option<J>>(2) else { return Ok(None) };
    let m = model(h, row.get(0), row.get(1))?;
    let name = m.nodes.iter().find(|n| Some(n.id) == token["node"].as_i64()).map_or("a step", |n| &n.name).to_string();
    Ok(Some((name, token["message"].as_str().unwrap_or_default().to_string())))
}
/// Whether any running process offers quick tasks, so Home leaves the button out where nobody uses them.
pub fn has_quick_tasks(h: &PHost) -> Result<bool> {
    Ok(h.c.borrow_mut().query_one("select exists(select from pp_process where quick and status='active' and held_by='{}')", &[])?.get(0))
}
/// The steps this person may start, with the process name their task list would show. Working out who may start a step
/// takes time, so only the newest processes are looked at; an older one still lists its own.
pub fn quick_tasks(h: &PHost, process: Option<i64>) -> Result<Vec<J>> {
    let rows = h.c.borrow_mut().query("select id,model,model_version,state,pvs,type_versions,initiator,started_at,name
        from pp_process where quick and status='active' and held_by='{}' and ($1::bigint is null or id=$1) order by id desc limit 300", &[&process])?;
    let mut tasks = vec![];
    for row in rows {
        let id = row.get(0);
        let scoped = with_types(h, &row.get(5))?;
        scoped.pid.set(id);
        let m = model(&scoped, row.get(1), row.get(2))?;
        let s: State = serde_json::from_value(row.get(3))?;
        let pvs = fields(&row.get(4));
        let e = Engine { model: &m, host: &scoped, pid: id, initiator: row.get(6), started: row.get::<_, chrono::DateTime<chrono::Utc>>(7).naive_utc(), name: row.get(8) };
        for &node in &s.quick {
            if let Some(name) = quick_name(&scoped, &e, &s, &pvs, node) {
                tasks.push(serde_json::json!({"process":id,"node":node,"name":name,"processName":e.name}));
            }
        }
    }
    Ok(tasks)
}

pub fn start_quick(h: &PHost, id: i64, node: i64) -> Result<i64> {
    let token = std::cell::Cell::new(0);
    let started = resume(h, id, &|e, s, pvs| {
        // resume holds the process row lock. A listing may predate reassignment or completion.
        if h.c.borrow_mut().query_opt("select 1 from pp_process where id=$1 and status='active'", &[&id])?.is_none()
            || quick_name(h, e, s, pvs, node).is_none() { return Ok(false) }
        if s.tokens.iter().filter(|t| t.node == node && t.quick_by.as_deref() == Some(h.user.username.as_str())).count() >= QUICK_OPEN {
            return crate::http::deny(409, format!("You have {QUICK_OPEN} of these open. Finish some of them first"))
        }
        token.set(e.start_quick(s, node, &h.user.username)?);
        Ok(true)
    })?;
    if !started { return crate::http::deny(404, "Quick task unavailable") }
    // A failed launch rolls back without pausing the main flow.
    let row = h.c.borrow_mut().query_opt("select id from pp_task where process=$1 and token=$2 and status='assigned'", &[&id, &token.get()])?
        .context("Could not start the quick task")?;
    Ok(row.get(0))
}

pub struct Task { pub held: bool, pub can_go_back: bool, pub restored: bool, pub process_name: String, pub started: chrono::NaiveDateTime, pub priority: i32, pub instance: Option<J>, pub types: J, pub version: i32, pub shared: bool, pub can_return: bool, pub people: bool, pub id: i64, pub process: i64, pub token: i64, pub node: i64, pub name: String, pub inputs: Fields, pub model: std::sync::Arc<papillon_process::Model>, pub pvs: Fields, pub initiator: String }
impl Task {
    fn allows_back(&self) -> bool { self.instance.is_none() && self.model.nodes.iter().any(|n| n.id == self.node && n.allows_back) }
    /// Who can get this task from its owner: "any", "pool", "return" for only the group it came from, or "none".
    /// Administrators keep to it too. They can finish the task or cancel the process instead.
    pub fn handoff(&self) -> &str {
        match self.model.nodes.iter().find(|n| n.id == self.node) {
            Some(n) if !n.disable_reassignment => "any",
            Some(n) if n.handoff == "pool" => "pool",
            Some(n) if n.handoff.is_empty() => "return",
            _ => "none",
        }
    }
    pub fn can_reassign(&self, user: &User) -> bool { (!self.shared || user.admin()) && matches!(self.handoff(), "any" | "pool") }
    pub fn can_give_back(&self) -> bool { self.can_return && self.handoff() != "none" }
}
/// Opens a task if it is this person's to do.
pub fn task(h: &PHost, id: i64) -> Result<Task> { task_with(h, id, true) }
/// Opens a task to show it, without locks: showing a form and its events mustn't wait on, or hold up, the rest of
/// the process tree. Completing it takes the locks and checks the task again
pub fn view_task(h: &PHost, id: i64) -> Result<Task> { task_with(h, id, false) }
fn task_with(h: &PHost, id: i64, lock: bool) -> Result<Task> {
    if lock {
        let process = h.c.borrow_mut().query_opt("select process from pp_task where id=$1", &[&id])?;
        if let Some(row) = process { lock_tree(h, row.get(0))? }
        // Read assignees only after taking the same lock used by handoffs and completion.
        h.c.borrow_mut().query_opt("select id from pp_task where id=$1 for update", &[&id])?;
    }
    let groups: Vec<String> = h.user.groups.iter().cloned().collect();
    let r = h.c.borrow_mut().query_opt("select t.process,t.token,t.node,t.name,t.inputs,t.status,p.model,p.model_version,p.pvs,p.initiator,
        (select count(*)>1 or coalesce(bool_or(kind='group'),false) from pp_task_assignee where task=t.id),
        cardinality(t.return_groups)>0 or t.status='accepted' and coalesce(cardinality(t.pool),0)>1 and (select count(*)=1 and coalesce(bool_and(kind='user'),false) from pp_task_assignee where task=t.id),p.type_versions,
        (select tok from jsonb_array_elements(p.state->'tokens') tok where tok->>'id'=t.token::text and tok->'instance' <> 'null'::jsonb),t.priority,p.name,p.started_at,t.status in ('assigned','accepted') and jsonb_array_length(p.state->'tokens')=1
            and exists(select 1 from pp_task b where b.id=t.previous and b.status='completed' and lower(b.owner)=lower($2))
            and (select count(*)=1 and bool_and(kind='user' and lower(id)=lower($2)) from pp_task_assignee where task=t.id),t.restored,
        coalesce(exists(select 1 from unnest(t.pool) p where p like 'user:%'),false),p.held_by<>'{}'
        from pp_task t join pp_process p on p.id=t.process where t.id=$1 and (exists(select 1 from pp_task_assignee a where a.task=t.id and ((a.kind='user' and lower(a.id)=lower($2)) or (a.kind='group' and a.id=any($3)))) or $4)", &[&id, &h.user.username, &groups, &h.user.admin()])?;
    let Some(r) = r else { bail!("This task doesn't exist or isn't assigned to you") };
    match r.get::<_, String>(5).as_str() {
        "assigned" | "accepted" => {}
        "cancelled" => return crate::http::deny(409, "This task was cancelled or its process went on without it"),
        _ => return crate::http::deny(409, "This task is already finished"),
    }
    if lock && r.get::<_,bool>(20) { return pause::stopped() }
    Ok(Task { held: r.get(20), can_go_back: r.get(17), restored: r.get(18), process_name: r.get(15), started: r.get::<_, chrono::DateTime<chrono::Utc>>(16).naive_utc(), priority: r.get(14), instance: r.get(13), types: r.get(12), version: r.get(7), shared: r.get(10), can_return: r.get(11), people: r.get(19), id, process: r.get(0), token: r.get(1), node: r.get(2), name: r.get(3), inputs: fields(&r.get(4)), model: model(h, r.get(6), r.get(7))?, pvs: fields(&r.get(8)), initiator: r.get(9) })
}
// A handoff or administrator access can let someone finish another person's copy,
// but only its starter, still eligible to launch it, can discard it.
pub fn cancellable_token(h: &PHost, t: &Task) -> Result<Option<usize>> {
    if t.held || !t.model.nodes.iter().any(|n| n.id == t.node && n.quick_task) { return Ok(None) }
    // A copy that was passed on belongs to whoever has it now
    if h.c.borrow_mut().query_opt("select 1 from pp_task_assignee where task=$1 and kind='user' and lower(id)=lower($2)", &[&t.id, &h.user.username])?.is_none() { return Ok(None) }
    let row = h.c.borrow_mut().query_opt("select state from pp_process where id=$1 and status='active' and held_by='{}' and model_version=$2", &[&t.process, &t.version])?;
    let Some(row) = row else { return Ok(None) };
    let s: State = serde_json::from_value(row.get(0))?;
    let Some(index) = s.tokens.iter().position(|x| x.id == t.token && x.node == t.node && x.state == "task" && x.quick_by.as_deref() == Some(&h.user.username)) else { return Ok(None) };
    let scoped = with_types(h, &t.types)?;
    scoped.pid.set(t.process);
    let e = Engine { model: &t.model, host: &scoped, pid: t.process, initiator: t.initiator.clone(), started: t.started, name: t.process_name.clone() };
    Ok(quick_name(&scoped, &e, &s, &t.pvs, t.node).map(|_| index))
}

pub fn cancel_quick(h: &PHost, id: i64) -> Result<()> {
    // Same tree and task locks as completion. Remove just this wait, without
    // evaluating outputs, following flows or running any other steps.
    let t = task(h, id)?;
    let Some(index) = cancellable_token(h, &t)? else { return crate::http::deny(403, "You cannot cancel this task") };
    let mut c = h.c.borrow_mut();
    c.execute("update pp_process set state=state #- array['tokens', $2] where id=$1", &[&t.process, &index.to_string()])?;
    c.execute("update pp_task set status='cancelled', completed_at=now() where id=$1", &[&id])?;
    crate::store::audit(&mut **c, &h.user.username, "task-cancel", &id.to_string(), &t.name)
}
pub fn handoff(h: &PHost, id: i64, action: &str, username: &str) -> Result<()> {
    use crate::http::deny;
    let t = task(h, id)?;
    if action == "accept" {
        if !t.shared { return deny(409, "This task already has an owner") }
        // An administrator can open every task, but a step that limits handoffs keeps it among its people
        if t.handoff() != "any" && h.c.borrow_mut().query_opt("select 1 from pp_task_assignee where task=$1 and (kind='user' and lower(id)=lower($2) or kind='group' and id=any($3)) limit 1",
            &[&id, &h.user.username, &h.user.groups.iter().cloned().collect::<Vec<String>>()])?.is_none() {
            return deny(403, "This step can only be accepted by the people and groups it was given to")
        }
    } else if t.shared && !h.user.admin() {
        return deny(403, "Accept the task before reassigning it")
    }
    let mut c = h.c.borrow_mut();
    // An escalation on a node from before pools gives the task to others but leaves the pool. Then the people or
    // groups it has now are the original ones
    c.execute("update pp_task t set pool=null where id=$1 and (status='assigned' and exists(select 1 from pp_task_assignee a where a.task=t.id and a.kind||':'||a.id<>all(pool))
        or exists(select 1 from unnest(return_groups) g where 'group:'||g<>all(pool)))", &[&id])?;
    if action != "accept" {
        // Serialize with an upgrade that might change this step's permissions.
        let version: i32 = c.query_one("select model_version from pp_process where id=$1 for share", &[&t.process])?.get(0);
        if version != t.version { return deny(409, "The process was upgraded. Reopen the task") }
        if action == "reassign" && !t.can_reassign(&h.user) { return deny(403, "This step doesn't allow reassignment") }
        if action == "return" && t.can_return && !t.can_give_back() { return deny(403, "This step doesn't allow returning the task") }
    }
    if action == "return" {
        if !t.can_return { return deny(409, "This task has nobody to return to") }
        c.execute("delete from pp_task_assignee where task=$1", &[&id])?;
        // Back to everyone it was first given to. Tasks accepted on an older node only remember the groups.
        let n = c.execute("insert into pp_task_assignee
            select t.id,split_part(p,':',1),substr(p,strpos(p,':')+1) from pp_task t,unnest(coalesce(t.pool,array(select 'group:'||g from unnest(t.return_groups) g))) p
            where t.id=$1 and (p like 'group:%' or exists(select 1 from pp_user where active and lower(username)=lower(substr(p,6))))
            on conflict do nothing", &[&id])?;
        if n == 0 { return deny(409, "Nobody this task was first given to is still active") }
        c.execute("update pp_task set owner=null,status='assigned',return_groups='{}' where id=$1", &[&id])?;
    } else {
        let who = if action == "accept" { &h.user.username } else { username.trim() };
        let Some(row) = c.query_opt("select username from pp_user where active and lower(username)=lower($1)", &[&who])? else {
            return deny(400, "Enter an active username")
        };
        let owner: String = row.get(0);
        // A task accepted on an older node remembers only its groups
        c.execute("update pp_task t set pool=case when cardinality(return_groups)>0 then array(select 'group:'||g from unnest(return_groups) g)
            else (select array_agg(kind||':'||id) from pp_task_assignee where task=$1) end where id=$1 and pool is null", &[&id])?;
        if action == "reassign" && t.handoff() == "pool" {
            let mut allowed = vec![format!("user:{}", owner.to_lowercase())];
            if let Some(u) = crate::auth::load(&mut c, &owner)? { allowed.extend(u.groups.iter().map(|g| format!("group:{g}"))) }
            if !c.query_one("select exists(select 1 from pp_task t,unnest(t.pool) p where t.id=$1 and (p=any($2) or p like 'user:%' and lower(p)=any($2)))", &[&id, &allowed])?.get::<_, bool>(0) {
                return deny(403, "This step can only be passed to the people and groups it was first given to")
            }
        }
        // Administrators still see the task after a handoff. Don't notify the same owner twice.
        if c.execute("update pp_task set owner=$2,status='accepted' where id=$1 and (status<>'accepted' or owner is distinct from $2)", &[&id, &owner])? == 0 {
            return deny(409, "This person already owns the task")
        }
        if t.shared {
            c.execute("update pp_task set return_groups=array(select id from pp_task_assignee where task=$1 and kind='group') where id=$1", &[&id])?;
        }
        c.execute("delete from pp_task_assignee where task=$1", &[&id])?;
        c.execute("insert into pp_task_assignee values ($1,'user',$2)", &[&id, &owner])?;
    }
    drop(c);
    if action != "accept" {
        h.assignment_mail(id, &t.name)?;
        crate::store::audit(&mut **h.c.borrow_mut(), &h.user.username, &format!("task-{action}"), &id.to_string(),
            if action == "reassign" { username.trim() } else { "" })?;
    }
    Ok(())
}
pub fn complete(h: &PHost, t: &Task, ac: Fields) -> Result<()> {
    // The tree first, then the task, in the order every other change takes them; then check it's still this person's
    task(h, t.id)?;
    let version: i32 = h.c.borrow_mut().query_one("select model_version from pp_process where id=$1 for update", &[&t.process])?.get(0);
    if version != t.version { return crate::http::deny(409, "The process was upgraded. Reopen the task") }
    let n = h.c.borrow_mut().execute("update pp_task set status='completed', completed_at=now(), owner=$2 where id=$1 and status in ('assigned','accepted')", &[&t.id, &h.user.username])?;
    if n == 0 { return crate::http::deny(409, "Someone else just finished this task") }
    // What was typed, for the form to show again if this person steps back to it
    if t.allows_back() { h.c.borrow_mut().execute("update pp_task set inputs=$2 where id=$1", &[&t.id, &Value::map(ac.clone()).to_storage()])?; }
    let k = t.token;
    resume(h, t.process, &|e, s, v| { let Some(x) = s.tokens.iter().find(|x| x.id == k && x.state == "task").cloned() else { bail!("This task is no longer open") }; e.finish(s, v, &x, ac.clone())?; Ok(true) })?;
    Ok(())
}
/// Navigate only to a newly created, private task for the submitter.
/// Shared work stays in the task list, including for administrators.
pub fn next_task(h: &PHost, process: i64, origin: i64, previous: i64) -> Result<Option<i64>> {
    let row = h.c.borrow_mut().query_opt("select t.id from pp_task t join pp_process p on p.id=t.process
        join pp_task_assignee a on a.task=t.id
        where t.process=$1 and (p.state->'tokens'->0->'chain'->>0)::bigint=$2 and t.id>$3
        and (p.state->'tokens'->0->>'id')::bigint=t.token and t.status in ('assigned','accepted') and p.status='active'
        and jsonb_array_length(p.state->'tokens')=1
        and a.kind='user' and lower(a.id)=lower($4)
        and (select count(*) from pp_task_assignee where task=t.id)=1",
        &[&process, &origin, &previous, &h.user.username])?;
    Ok(row.map(|r| r.get(0)))
}

/// The next form in a chain, which can lead back to the one that was just finished.
pub fn follow(h: &PHost, t: &Task) -> Result<Option<i64>> {
    let next = next_task(h, t.process, t.token, t.id)?;
    if let Some(id) = next.filter(|_| t.allows_back()) {
        // Not past a join that used up what other paths brought: it would wait for them again
        h.c.borrow_mut().execute("update pp_task t set previous=$2 from pp_process p where t.id=$1 and p.id=t.process
            and p.state->'tokens'->0->'merged' is distinct from 'true'::jsonb", &[&id, &t.id])?;
    }
    Ok(next)
}
/// Steps back to the task before this one in a chain, with what was typed there. Returns the reopened task.
pub fn back(h: &PHost, id: i64) -> Result<i64> {
    let no = || crate::http::deny(409, "You can't go back from this task");
    let t = task(h, id)?;
    // Only one's own, and only while nothing else has moved the process on
    let r = h.c.borrow_mut().query_opt("select p.id,p.node,p.inputs,p.previous,p.token,coalesce((select b.token from pp_task b where b.id=p.previous),0) from pp_task t join pp_task p on p.id=t.previous
        where t.id=$1 and p.process=t.process and p.status='completed' and lower(p.owner)=lower($2)", &[&id, &h.user.username])?;
    let Some(r) = r else { return no() };
    if t.instance.is_some() || next_task(h, t.process, r.get(4), r.get(0))? != Some(id) { return no() }
    let (node, origin): (i64, i64) = (r.get(1), r.get(5));
    // Skip only the initial shared assignment mail. Keep the task's notify
    // setting for later returns, reassignments and escalations.
    let mut reopening = h.scoped(h.reg.clone(), h.user.clone());
    reopening.reopening = Some((t.process, node));
    resume(&reopening, t.process, &|e, s, _| { e.back(s, t.token, node, origin)?; Ok(true) })?;
    // A task for a group is theirs again without another Accept, if they are still one of its people
    let shared = h.c.borrow_mut().query_opt("select t.id from pp_task t join pp_process p on p.id=t.process where p.id=$1 and t.id>$2 and t.status='assigned'
        and (p.state->'tokens'->0->>'id')::bigint=t.token and exists(select 1 from pp_task_assignee a where a.task=t.id and (a.kind='group' and a.id=any($3) or a.kind='user' and lower(a.id)=lower($4)))
        and (select count(*)>1 or bool_or(kind='group') from pp_task_assignee where task=t.id)", &[&t.process, &id, &h.user.groups.iter().cloned().collect::<Vec<String>>(), &h.user.username])?.map(|r| r.get::<_, i64>(0));
    if let Some(shared) = shared { handoff(h, shared, "accept", "")? }
    let Some(again) = next_task(h, t.process, origin, id)? else { return no() };
    h.c.borrow_mut().execute("update pp_task set inputs=$2,previous=$3,restored=true where id=$1", &[&again, &r.get::<_, J>(2), &r.get::<_, Option<i64>>(3)])?;
    Ok(again)
}

pub fn retry(h: &PHost, id: i64) -> Result<()> {
    if !resume(h, id, &|e, s, _| {
        // Another retry may have cleared the error while we waited for the tree lock.
        if !s.tokens.iter().any(|t| t.state == "error") { return crate::http::deny(409, "This process has no failed steps to retry") }
        e.retry(s);
        Ok(true)
    })? { bail!("This process has already ended") }
    Ok(())
}
pub fn cancel(h: &PHost, id: i64) -> Result<()> {
    cancel_tree(h, id)?;
    let r = h.c.borrow_mut().query_one("select parent,parent_token,name from pp_process where id=$1", &[&id])?;
    // A parent would wait forever for results that no longer come. Its step shows why, and can be retried or skipped
    if let (Some(parent), Some(token)) = (r.get::<_, Option<i64>>(0), r.get::<_, Option<i64>>(1)) {
        let why = format!("The subprocess {} was cancelled", r.get::<_, String>(2));
        pause::child_result(h, parent, token, Fields::new(), Some(why))?;
    }
    Ok(())
}
fn cancel_tree(h: &PHost, id: i64) -> Result<()> {
    lock_tree(h, id)?;
    let mut c = h.c.borrow_mut();
    if c.execute("update pp_process set status='cancelled', ended_at=now(), type_versions=null, held_by='{}', pending_children='[]' where id=$1 and status in ('active','paused')", &[&id])? == 0 { bail!("This process has already ended") }
    close(&mut c, vec![id])
}
/// Ends the tasks, timers and subprocesses of processes that were just cancelled.
fn close(c: &mut Conn, mut level: Vec<i64>) -> Result<()> {
    // Only synchronous children have a parent. Lock one generation at
    // a time so a child starting another step cannot escape cancellation.
    while !level.is_empty() {
        c.execute("update pp_task set status='cancelled', completed_at=now() where process=any($1) and status in ('assigned','accepted')", &[&level])?;
        // Workers hold a job lock on another connection while waiting for
        // the process. Leave those jobs to observe the cancelled status.
        let keys: Vec<_> = level.iter().map(i64::to_string).collect();
        c.execute("delete from pp_job where id in (select id from pp_job where kind in ('timer','delay','escalation','message')
            and payload->>'process'=any($1) for update skip locked)", &[&keys])?;
        level = c.query("update pp_process set status='cancelled', ended_at=now(), type_versions=null, held_by='{}', pending_children='[]'
            where parent=any($1) and status in ('active','paused') returning id", &[&level])?.iter().map(|r| r.get(0)).collect();
    }
    Ok(())
}

/// Takes one due job, if any. The row lock makes sure only one node runs it,
/// and a node that dies mid-job releases it for another.
/// Without `mail` it leaves email for another worker: a slow mail server must not hold up timers and scheduled starts.
pub fn work(app: &App, mail: bool) -> Result<bool> {
    let mut c = app.pool.get()?;
    c.batch_execute("begin")?;
    let row = c.query_opt("select id,kind,payload,attempts from pp_job_queue where run_at <= now() and not held
        and ($1 or kind not like 'email%') order by run_at,id limit 1 for update skip locked", &[&mail]);
    let row = match row { Ok(Some(r)) => r, o => { let _ = c.batch_execute("rollback"); o?; return Ok(false) } };
    let (id, kind, p, tries): (i64, String, J, i32) = (row.get(0), row.get(1), row.get(2), row.get(3));
    c.batch_execute("savepoint job")?;
    if kind == "start" {
        // Keep the original claim through the process insert and the next due date.
        let prepared = (|| -> Result<_> {
            let Some(row) = c.query_opt("select version from pp_object where uuid=$1 and not deleted", &[&p["model"].as_str()])? else { return Ok(None) };
            let user = match p["runAs"].as_str().filter(|s| !s.is_empty()) {
                Some(name) => crate::auth::load(&mut c, name)?,
                None => None,
            };
            let reg = app.store.fresh(&mut c)?;
            let uuid = p["model"].as_str().context("Missing scheduled model")?;
            if reg.get(uuid).is_none_or(|o| o.version != row.get::<_,i32>(0)) { bail!("The scheduled model was republished. Retry with its new publisher") }
            Ok(Some((user, reg)))
        })();
        match prepared {
            Ok(Some((user, reg))) => {
                // No fallback to updated_by. A disabled or legacy account
                // can only evaluate recipients with an empty, unprivileged identity.
                let active = user.is_some();
                let h = PHost::connected(app, c, user.unwrap_or_else(|| crate::auth::User { role: "user".into(), ..Default::default() }), reg, true);
                let result = if active { caught(|| schedule::scheduled_start(&h, id, &p)) }
                    else { Err(anyhow::anyhow!("Scheduled account inactive or missing. Republish the model")) };
                let failed = result.is_err();
                finish_job(app, &mut h.c.borrow_mut(), id, &kind, tries, result)?;
                if failed {
                    // The start has rolled back. Never let a notification error
                    // roll back the retry counter or the dead-job marker.
                    if let Err(err) = h.step(|| alerts::failed_start(&h, &p).map_err(|e| papillon_expr::ExprError::new(e.to_string()))) {
                        app.log.error(&format!("Scheduled start {id} alert: {err}"));
                    }
                }
                h.commit()?;
                return Ok(true)
            }
            r => {
                finish_job(app, &mut c, id, &kind, tries, r.map(|_| false))?;
            }
        }
    } else {
        let r = caught(|| run_job(app, &mut c, &kind, &p));
        if let Err(e) = finish_job(app, &mut c, id, &kind, tries, r.map(|_| false)) {
            // Never hand the pool a connection that is still inside this transaction
            let _ = c.batch_execute("rollback");
            return Err(e)
        }
    }
    c.batch_execute("commit")?;
    Ok(true)
}

/// A job that crashes fails like any other: it is counted, waits longer each time and is parked in the end.
fn caught<T>(f: impl FnOnce() -> Result<T>) -> Result<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_else(|e| {
        let what = e.downcast_ref::<String>().map(String::as_str).or_else(|| e.downcast_ref::<&str>().copied()).unwrap_or("no message");
        Err(anyhow::anyhow!("it crashed: {what}"))
    })
}
#[test]
fn a_crash_becomes_a_failed_job() {
    assert_eq!(caught(|| Ok(1)).unwrap(), 1);
    assert_eq!(caught::<()>(|| panic!("no {}", "luck")).unwrap_err().to_string(), "it crashed: no luck");
}

fn finish_job(app: &App, c: &mut Conn, id: i64, kind: &str, tries: i32, r: Result<bool>) -> Result<()> {
    match r {
        Ok(true) => (), // recurring start advanced in place
        // A pause won the tree lock after this worker claimed the job.
        Err(e) if matches!(e.downcast_ref::<crate::http::Http>(), Some(crate::http::Http(423,_))) => (),
        Ok(false) => { c.execute("delete from pp_job where id=$1", &[&id])?; }
        Err(e) => {
            app.log.error(&format!("job {id} ({kind}) failed: {e:#}"));
            c.batch_execute("rollback to savepoint job")?;
            // During a rolling upgrade an older node can claim a job a newer one added.
            // Leave it for a newer node instead of counting it as a failure.
            // Parked after a day of that: no node here knows it, for example after going back a version.
            let unknown = format!("{e:#}").starts_with("unknown job ");
            // Those tries don't count here either, or the first real failure would park it
            let tries = if !unknown && c.execute("update pp_job set attempts=0 where id=$1 and error like 'unknown job %'", &[&id])? > 0 { 0 } else { tries };
            if unknown && tries < 1440 {
                c.execute("update pp_job set attempts=attempts+1, error=$2, run_at=now() + interval '1 minute' where id=$1", &[&id, &format!("{e:#}")])?;
            } else if patient(kind, &e) && tries < 80 {
                // A mail server can be away for a weekend: hourly, for about three days
                c.execute("update pp_job set attempts=attempts+1, error=$2, run_at=now() + make_interval(secs => $3) where id=$1", &[&id, &format!("{e:#}"), &(10f64 * 3f64.powi(tries)).min(3600.0)])?;
            } else if tries >= 4 { c.execute("update pp_job set attempts=attempts+1, error=$2, run_at='infinity' where id=$1", &[&id, &format!("{e:#}")])?; }
            else { c.execute("update pp_job set attempts=attempts+1, error=$2, run_at=now() + make_interval(secs => $3) where id=$1", &[&id, &format!("{e:#}"), &(10f64 * 3f64.powi(tries))])?; }
        }
    }
    Ok(())
}
/// Sign-in and encryption answers. They are about this server's settings, not about the message.
#[cfg(not(target_arch = "wasm32"))]
fn sign_in(e: &lettre::transport::smtp::Error) -> bool { e.status().is_some_and(|c| matches!(u16::from(c), 530 | 534 | 535 | 538)) }
/// Mail the server didn't take yet, but may take later.
#[cfg(not(target_arch = "wasm32"))]
fn patient(kind: &str, e: &anyhow::Error) -> bool {
    kind.starts_with("email") && e.downcast_ref::<lettre::transport::smtp::Error>().is_some_and(|e| !e.is_permanent() || sign_in(e))
}
#[cfg(target_arch = "wasm32")]
fn patient(_: &str, _: &anyhow::Error) -> bool { false }

/// Who didn't get a message: those the server refused, with its answer, and those to try again later.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Default, Debug, PartialEq)]
struct Undelivered { refused: Vec<String>, later: Vec<String> }
/// Sends to everyone together. If the server won't have that because of an address, each person gets it on their own.
/// `send` says whether an error came from the server's answer to this message, and whether that is final.
#[cfg(not(target_arch = "wasm32"))]
fn deliver(m: &lettre::Message, only: &[String], send: &dyn Fn(&lettre::address::Envelope, &[u8]) -> std::result::Result<(), (Option<bool>, anyhow::Error)>) -> Result<Undelivered> {
    use lettre::address::Envelope;
    let mut to: Vec<lettre::Address> = vec![];
    // Someone can be in both To and Cc
    for a in m.envelope().to() { if !to.contains(a) && (only.is_empty() || only.iter().any(|o| *o == a.to_string())) { to.push(a.clone()) } }
    let (from, bytes) = (m.envelope().from().cloned(), m.formatted());
    let mut left = Undelivered::default();
    let mut last = match send(&Envelope::new(from.clone(), to.clone())?, &bytes) {
        Ok(()) => return Ok(left),
        Err((Some(_), e)) if to.len() > 1 => e,
        Err((_, e)) => return Err(e),
    };
    for (i, a) in to.iter().enumerate() {
        match send(&Envelope::new(from.clone(), vec![a.clone()])?, &bytes) {
            Ok(()) => {}
            Err((Some(true), e)) => { left.refused.push(format!("{a} ({e})")); last = e }
            Err((Some(false), e)) => { left.later.push(a.to_string()); last = e }
            // The server is gone. Whoever is left waits for it
            Err((None, e)) => { left.later.extend(to[i..].iter().map(|a| a.to_string())); last = e; break }
        }
    }
    // Nobody has it, so the whole message can simply be tried again
    if left.refused.len() + left.later.len() == to.len() { return Err(last) }
    Ok(left)
}
#[cfg(not(target_arch = "wasm32"))]
fn email_message(from: &str, recipients: [&str; 4], subject: &str, body: &str, html: bool, files: Vec<(String, Vec<u8>)>) -> Result<lettre::Message> {
    use lettre::{message::{header::ContentType, Attachment, MultiPart, SinglePart}, Message};
    anyhow::ensure!(!from.contains(['\r','\n']) && recipients.iter().all(|s| !s.contains(['\r','\n'])), "Invalid mail address");
    let content = if html { ContentType::TEXT_HTML } else { ContentType::TEXT_PLAIN };
    let mut m = Message::builder().from(from.parse()?).subject(subject);
    for (col, addresses) in recipients.iter().enumerate() {
        for address in addresses.split(", ").filter(|a| !a.is_empty()) {
            let mailbox = address.parse()?;
            m = match col { 0 => m.to(mailbox), 1 => m.cc(mailbox), 2 => m.bcc(mailbox), _ => m.reply_to(mailbox) };
        }
    }
    if files.is_empty() { return Ok(m.header(content).body(body.to_string())?) }
    let mut parts = MultiPart::mixed().singlepart(SinglePart::builder().header(content).body(body.to_string()));
    for (name,bytes) in files {
        let safe = name.replace(|c: char| c.is_control() || matches!(c, '/' | '\\' | '"'), "_");
        parts = parts.singlepart(Attachment::new(safe).body(bytes, ContentType::parse("application/octet-stream")?));
    }
    Ok(m.multipart(parts)?)
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn blind_copy_only_in_envelope() {
    let m = email_message("sender@example.org", ["one@example.org","copy@example.org","private@example.org",""], "Notice", "Hello", false, vec![]).unwrap();
    let wire = String::from_utf8(m.formatted()).unwrap();
    assert!(wire.contains("Cc: copy@example.org") && !wire.contains("private@example.org"));
    assert!(m.envelope().to().iter().any(|a| a.to_string()=="private@example.org"));
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn one_bad_address_doesnt_stop_the_others() {
    let m = email_message("me@example.org", ["one@example.org, gone@example.org, full@example.org", "one@example.org", "two@example.org", ""], "Notice", "Hello", false, vec![]).unwrap();
    let got = std::cell::RefCell::new(vec![]);
    let send = |e: &lettre::address::Envelope, _: &[u8]| {
        for a in e.to() { match a.to_string().split('@').next().unwrap() {
            "gone" => return Err((Some(true), anyhow::anyhow!("550"))), "full" => return Err((Some(false), anyhow::anyhow!("452"))), _ => {}
        } }
        got.borrow_mut().extend(e.to().iter().map(|a| a.to_string())); Ok(())
    };
    let left = deliver(&m, &[], &send).unwrap();
    assert_eq!(*got.borrow(), ["one@example.org", "two@example.org"]);
    assert_eq!(left, Undelivered { refused: vec!["gone@example.org (550)".into()], later: vec!["full@example.org".into()] });
    // Later, only the one that is left gets another try
    assert_eq!(deliver(&m, &left.later, &send).unwrap_err().to_string(), "452");
    assert_eq!(got.borrow().len(), 2);
    // A server that is away doesn't get one call for each person
    let calls = std::cell::Cell::new(0);
    assert!(deliver(&m, &[], &|_, _| { calls.set(calls.get() + 1); Err((None, anyhow::anyhow!("no route"))) }).is_err());
    assert_eq!(calls.get(), 1);
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn attachment_message() {
    let mut fields = ["one@example.org","","hidden@example.org","reply@example.org"];
    let m = email_message("me@example.org",fields,"Notice","Hello",true,vec![("a.txt".into(),vec![0,255]),("b\r\n.txt".into(),vec![42])]).unwrap();
    let wire = String::from_utf8(m.formatted()).unwrap();
    assert_eq!(m.envelope().to().len(),2);
    assert!(wire.contains("Reply-To: reply@example.org") && !wire.contains("hidden@example.org"));
    assert!(wire.contains("multipart/mixed") && wire.contains("text/html") && wire.contains("Hello"));
    assert_eq!(wire.matches("Content-Disposition: attachment").count(),2);
    use mail_parser::{MessageParser, MimeHeaders};
    let message = MessageParser::default().parse(wire.as_bytes()).unwrap();
    let files: Vec<_> = message.attachments().map(|p| (p.attachment_name().unwrap(),p.contents())).collect();
    assert_eq!(files,vec![("a.txt",&[0,255][..]),("b__.txt",&[42][..])]);
    for i in 0..4 {
        fields[i] = "bad@example.org\n";
        assert!(email_message("me@example.org",fields,"","",false,vec![]).is_err());
        fields[i] = "ok@example.org";
    }
}

/// Job kinds run_job knows. An older node may have counted them as unknown during an upgrade.
pub const JOB_KINDS: &[&str] = &["message", "message-late", "timer", "delay", "recalc", "escalation", "email", "email-full"];
/// Whoever started a process, to carry it on. An account that is gone or inactive keeps its name but has no groups or role.
fn initiator(c: &mut Conn, name: String) -> Result<User> {
    Ok(crate::auth::load(c, &name)?.unwrap_or(User { username: name.clone(), name, role: "user".into(), must_change: false, locale: String::new(), zone: "GMT".into(), zone_override: String::new(), groups: Default::default() }))
}
fn run_job(app: &App, c: &mut Conn, kind: &str, p: &J) -> Result<()> {
    match kind {
        "message" => {
            let id = p["process"].as_i64().context("Missing process")?;
            let token = p["token"].as_i64().context("Missing message listener")?;
            let Some(row) = c.query_opt("select initiator from pp_process where id=$1", &[&id])? else { return Ok(()) };
            let user = initiator(c, row.get(0))?;
            let h = PHost::new(app, app.pool.get()?, user)?;
            h.begin()?;
            // A parallel branch may have failed since the sender matched.
            // Deliver to the original live token without retrying that branch.
            resume(&h, id, &|e, s, v| {
                let Some(t) = s.tokens.iter().find(|x| x.id == token && x.state == "message").cloned() else { return Ok(false) };
                let inputs = [("Sender".into(), p["sender"].as_str().map(|u| Value::obj("user", u)).unwrap_or(Value::Null)), ("Body".into(), Value::from_json(&p["body"])), ("Correlation".into(), Value::text(&t.correlation))];
                e.arrive(s, v, &t, inputs.into_iter().collect())?;
                Ok(true)
            })?;
            h.commit()
        }
        "message-late" => {
            let Some(user) = crate::auth::load(c, p["sender"].as_str().unwrap_or(""))? else { return Ok(()) };
            let h = PHost::new(app, app.pool.get()?, user)?;
            let model = p["model"].as_str().context("Missing receiving model")?;
            if h.current.get(model).is_none() { return Ok(()) }
            h.begin()?;
            match_message(&h, model, p["key"].as_str().unwrap_or(""), &Value::from_json(&p["body"]), p["sent"].as_str())?;
            h.commit()
        }
        "timer" | "delay" => {
            let id = p["process"].as_i64().context("bad job")?;
            let Some(r) = c.query_opt("select initiator from pp_process where id=$1", &[&id])? else { return Ok(()) };
            let user = initiator(c, r.get(0))?;
            // The process runs on its own connection; this one keeps the job locked
            let h = PHost::new(app, app.pool.get()?, user)?;
            h.begin()?;
            let t = p["token"].as_i64().unwrap_or(-1);
            resume(&h, id, &|e, s, v| Ok(e.timer(s, v, t)?))?;
            h.commit()
        }
        "recalc" => {
            let name = p["by"].as_str().unwrap_or("").to_string();
            let Some(user) = crate::auth::load(c, &name)? else { return Ok(()) };
            let h = PHost::new(app, app.pool.get()?, user)?;
            let Some(o) = h.reg.get(p["recordType"].as_str().unwrap_or("")) else { return Ok(()) };
            let t = crate::records::Table::record(&h.reg, &o)?;
            // A few hundred at a time, so saves wait only briefly
            let mut last = None;
            loop {
                h.begin()?;
                last = h.recalc(&t, None, last.as_ref(), 500)?;
                h.commit()?;
                if last.is_none() { return Ok(()) }
            }
        }
        "escalation" => {
            let id = p["process"].as_i64().context("bad job")?;
            let Some(r) = c.query_opt("select initiator from pp_process where id=$1", &[&id])? else { return Ok(()) };
            let user = initiator(c, r.get(0))?;
            let h = PHost::new(app, app.pool.get()?, user)?;
            h.begin()?;
            let (t, i) = (p["token"].as_i64().unwrap_or(-1), p["index"].as_u64().unwrap_or(0) as usize);
            resume(&h, id, &|e, s, v| Ok(e.escalate(s, v, t, i)?))?;
            h.commit()
        }
        "email" | "email-full" => {
            let id = p["id"].as_i64().context("bad job")?;
            let Some(r) = c.query_opt("select recipients,subject,body,html,cc,bcc,reply_to,remaining from pp_outbox where id=$1 and status='queued'", &[&id])? else { return Ok(()) };
            if app.cfg.get("smtp.host").is_empty() { c.execute("update pp_outbox set status='held' where id=$1", &[&id])?; return Ok(()) }
            #[cfg(not(target_arch = "wasm32"))]
            {
                use lettre::{transport::smtp::authentication::Credentials, SmtpTransport, Transport};
                let files = c.query("select name,bytes from pp_mail_attachment where mail=$1 order by position", &[&id])?.iter().map(|f| (f.get(0),f.get(1))).collect();
                let message = email_message(app.cfg.get("smtp.from"), [r.get(0),r.get(4),r.get(5),r.get(6)], r.get(1), r.get(2), r.get(3),files)?;
                let mut t = SmtpTransport::starttls_relay(app.cfg.get("smtp.host"))?.port(app.cfg.int("smtp.port") as u16).timeout(Some(std::time::Duration::from_secs(30)));
                if !app.cfg.get("smtp.user").is_empty() { t = t.credentials(Credentials::new(app.cfg.get("smtp.user").into(), app.cfg.get("smtp.password").into())) }
                let server = t.build();
                let mut only: Vec<String> = r.get(7);
                // Queued by a version that kept the list with the job
                if only.is_empty() { only = p["only"].as_array().into_iter().flatten().filter_map(|a| a.as_str().map(Into::into)).collect() }
                let left = deliver(&message, &only, &|envelope, bytes| server.send_raw(envelope, bytes).map(|_| ()).map_err(|e| {
                    let answer = (e.status().is_some() && !sign_in(&e)).then(|| e.is_permanent());
                    (answer, e.into())
                }))?;
                if !left.refused.is_empty() {
                    app.log.warn(&format!("email {id}: refused for {}", left.refused.join(", ")));
                    c.execute("update pp_outbox set error=concat_ws(', ', error, $2::text) where id=$1", &[&id, &format!("Refused: {}", left.refused.join(", "))])?;
                }
                if !left.later.is_empty() {
                    c.execute("insert into pp_job(kind,payload,run_at) values('email-full',$1,now()+interval '10 minutes')", &[&serde_json::json!({"id":id,"only":left.later})])?;
                    c.execute("update pp_outbox set remaining=$2 where id=$1", &[&id, &left.later])?;
                    return Ok(())
                }
                c.execute("update pp_outbox set status='sent' where id=$1", &[&id])?;
                c.execute("delete from pp_mail_attachment where mail=$1", &[&id])?;
            }
            Ok(())
        }
        k => bail!("unknown job {k}"),
    }
}
/// Housekeeping that every engine node may do.
pub fn cleanup(c: &mut Conn, cfg: &crate::config::Config) -> Result<()> {
    // A problem with either mustn't stop the rest of the clean-up. Their errors are returned at the end
    let accounts = account_cleanup(c,cfg);
    crate::deploy::close_interrupted(c)?;
    let audit = prune_audit(c,cfg.int("audit.retention-days") as i32);
    // Copies of attached files don't outlive mail that was never sent
    c.execute("with old as (delete from pp_mail_attachment a using pp_outbox o where o.id=a.mail and o.at < now()-interval '30 days' returning a.mail)
        update pp_outbox set status='failed', error='Not sent within 30 days, so its attachments were removed' where status in ('queued','held') and id in (select mail from old)", &[])?;
    c.execute("delete from pp_portal_upload where uploaded <= now()-interval '1 hour'", &[])?;
    // Bound each pass and let concurrent engines skip rows already being cleaned.
    let processes = cfg.int("cleanup.process-days") as i32;
    c.batch_execute("delete from pp_webapi_caller where resets < now();
        delete from pp_alert_window where sent < now()-interval '15 minutes'")?;
    clean_expired(c)?;
    clean_archives(c, cfg.int("cleanup.archive-days") as i32)?;
    let processes = clean_processes(c, processes);
    let start = std::time::Instant::now();
    while clean_steps(c)? && start.elapsed().as_secs() < 10 {}
    processes?;
    c.execute("delete from pp_document d where d.portal_screen is not null and not exists(select 1 from pp_ui where id=d.portal_screen) and not exists(select 1 from pp_process where portal_screen=d.portal_screen)", &[])?;
    let versions = cfg.int("cleanup.version-days") as i32;
    if versions > 0 {
        // resume() and task() must still be able to load the exact model they started with.
        let start = std::time::Instant::now();
        while c.execute("delete from pp_object_version where (uuid,version) in (
            select v.uuid,v.version from pp_object_version v where v.at < now() - make_interval(days => $1)
            and not exists (select 1 from pp_process p where p.model=v.uuid and p.model_version=v.version
                and p.status in ('active','paused'))
            and not exists (select 1 from pp_process p where p.status in ('active','paused')
                and p.type_versions @> jsonb_build_object(v.uuid,v.version))
            order by v.at limit 1000 for update skip locked)", &[&versions])? == 1000 && start.elapsed().as_secs() < 60 {}
    }
    accounts?; audit?;
    Ok(())
}

// Each statement commits independently. Take turns so a backlog of expired
// screens cannot starve sessions. A busy row can wait for the next pass.
fn clean_expired(c: &mut Conn) -> Result<()> {
    let start = std::time::Instant::now();
    let mut jobs = Vec::new();
    for (table, column, age) in [
        ("pp_session","expires",0), ("pp_auth_state","expires",0),
        ("pp_ui","expires",0), ("pp_ui_done","expires",0),
        ("pp_login","at",90), ("pp_api_key","expires",90),
    ] {
        // ctid is valid only within this statement. ANY uses a TID scan even
        // when the planner thinks most of the table is due.
        jobs.push(format!("delete from {table} where ctid=any(array(
            select ctid from {table} where {column}<now()-interval '{age} days'
            order by {column} limit 1000 for update skip locked))"));
    }
    // Keep each key and its answers atomic. The stored request lists the
    // selected processes in slot 2, one answer per ID, at most 1000.
    jobs.push("with due as (
        select id,request from pp_bulk where expires<now() order by expires limit 100 for update skip locked
    ), sized as (
        select id,sum(coalesce(jsonb_array_length(request->2),1000)) over (rows unbounded preceding) as items from due
    ) delete from pp_bulk where id in (select id from sized where items<=1000)".into());
    while !jobs.is_empty() {
        let mut more = Vec::new();
        for sql in jobs {
            if c.execute(&sql, &[])? > 0 { more.push(sql); }
        }
        jobs = more;
        if start.elapsed().as_secs() >= 10 { break }
    }
    Ok(())
}

fn clean_steps(c: &mut Conn) -> Result<bool> {
    let mut t = c.transaction()?;
    let ids: Vec<i64> = t.query("select process from pp_step_cleanup order by process
        limit 1000 for update skip locked", &[])?.iter().map(|r| r.get(0)).collect();
    if ids.is_empty() { return Ok(false) }
    // Drive the lookup from the queue, even when just one process has a long history.
    t.execute("delete from pp_process_steps where ctid=any(array(
        select s.ctid from unnest($1::bigint[]) p cross join lateral (
            select ctid from pp_process_steps where process=p order by seq limit 1000
        ) s limit 1000))", &[&ids])?;
    // NOT EXISTS can hash the entire history once per batch for a long run.
    t.execute("delete from pp_step_cleanup q where process=any($1)
        and (select seq from pp_process_steps s where s.process=q.process order by seq limit 1) is null", &[&ids])?;
    t.commit()?;
    Ok(true)
}

fn clean_archives(c: &mut Conn, days: i32) -> Result<()> {
    if days == 0 { return Ok(()) }
    let start = std::time::Instant::now();
    loop {
        let mut t = c.transaction()?;
        let rows = t.query("delete from pp_process_archive where id in (
            select id from pp_process_archive where archived_at < now()-make_interval(days=>$1)
            order by archived_at limit 1000 for update skip locked) returning id", &[&days])?;
        for row in &rows {
            crate::store::audit(&mut t,"system","archive-delete",&row.get::<_,i64>(0).to_string(),"Retention expired")?;
        }
        t.commit()?;
        if rows.len() < 1000 || start.elapsed().as_secs() >= 60 { return Ok(()) }
    }
}

fn clean_processes(c: &mut Conn, processes: i32) -> Result<()> {
    // One constant cutoff per policy lets PostgreSQL seek on (model,ended_at)
    // for overrides and ended_at for the default. Recheck the policy in the
    // delete statement in case someone republished between batches.
    let start = std::time::Instant::now();
    let policies = c.query("select uuid,(data->'cleanup'->>'days')::int as days from pp_object
        where kind='processModel' and data->'cleanup'->>'days' is not null order by days,uuid", &[])?;
    let overrides = policies.iter().map(|r| (Some(r.get::<_,&str>(0)),r.get::<_,i32>(1)));
    for (model,days) in overrides.chain((processes > 0).then_some((None,processes))) {
        loop {
            let count: i64 = c.query_one("with due as (
                select p.id, o.data->'cleanup'->>'action' as action from pp_process p
                left join pp_object o on o.uuid=p.model and o.kind='processModel'
                where p.status in ('completed','cancelled')
                  and p.ended_at < now() - make_interval(days => $1)
                  and (($2::text is null and o.data->'cleanup'->>'days' is null)
                    or (p.model=$2 and (o.data->'cleanup'->>'days')::int=$1))
                order by p.ended_at limit 1000 for update of p skip locked
            ), removed as (
                delete from pp_process p using due where p.id=due.id
                returning p.*, due.action
            ), archived as (
                insert into pp_process_archive(id,model,model_version,initiator,ended_at,summary)
                select id,model,model_version,initiator,ended_at,jsonb_build_object(
                  'name',name,'status',status,'startedAt',started_at,'variables',pvs,
                  'done',state->'done','visits',state->'visits','visits_trimmed',state->'visits_trimmed','paths',state->'paths',
                  'history',coalesce(state->'log','[]'::jsonb))
                from removed where action='archive' returning id
            ), assignments as (
                -- The statement snapshot still sees tasks before the cascading delete.
                insert into pp_archive_assignment(process,task,kind,id)
                select t.process,t.id,coalesce(a.kind,'user'),coalesce(a.id,t.owner,'')
                from archived p join pp_task t on t.process=p.id left join pp_task_assignee a on a.task=t.id
            ) select count(*) from removed", &[&days,&model])?.get(0);
            if start.elapsed().as_secs() >= 60 { return Ok(()) }
            if count < 1000 { break }
        }
    }
    Ok(())
}

fn account_cleanup(c: &mut Conn, cfg: &crate::config::Config) -> Result<()> {
    let days = cfg.int("account.inactive-days") as i32;
    let exempt = cfg.get("account.inactive-exempt").split(',').map(str::trim).collect::<Vec<_>>().join(",");
    let mut t = c.transaction()?;
    let disabled = t.query("update pp_user set active=false where active and
        (expires_on <= (now() at time zone 'UTC')::date or
         ($1::int>0 and role<>'admin' and lower(username)<>all(string_to_array(lower($2),','))
          and coalesce(last_sign_in,created_at)<=now()-make_interval(days=>$1)))
        returning username,coalesce(expires_on <= (now() at time zone 'UTC')::date,false)", &[&days,&exempt])?;
    // Every session first: signing out locks its session, then the audit chain. The other order can deadlock
    let names: Vec<String> = disabled.iter().map(|r| r.get(0)).collect();
    t.execute("delete from pp_session where username=any($1)", &[&names])?;
    for (row, name) in disabled.iter().zip(names) {
        crate::store::audit_or_alarm(&mut t,"system","user-deactivate",&name,if row.get(1) { "expired" } else { "inactive" })?;
    }
    t.commit()?;
    Ok(())
}

fn prune_audit(c: &mut Conn, days: i32) -> Result<()> {
    if days == 0 { return Ok(()) }
    // Verify on one node when a row is at least a day past the limit.
    if !c.query_one("select exists(select from pp_audit where at < now()-make_interval(days=>$1+1))", &[&days])?.get::<_,bool>(0) { return Ok(()) }
    let mut t = c.transaction()?;
    if !t.query_one("select pg_try_advisory_xact_lock(7470617564)", &[])?.get::<_,bool>(0) { return Ok(()) }
    // Lock just the prefix we might remove. Checking the chain reads all of it, so a pass takes more rows
    // than the other cleanups: a busy server writes thousands a day. Timestamps can be out of order.
    // Other nodes can still append during verification of the snapshot.
    let end = t.query_opt("with prefix as (
        select chain_pos,digest,at from pp_audit order by chain_pos limit 20000 for update
    ) select chain_pos,digest from prefix where chain_pos <
        coalesce((select min(chain_pos) from prefix where at>=now()-make_interval(days=>$1)),9223372036854775807)
        order by chain_pos desc limit 1", &[&days])?;
    if let Some(r) = end {
        if let Some(id) = t.query_one("select pp_broken_link()", &[])?.get::<_,Option<i64>>(0) {
            anyhow::bail!("Audit chain broken at row {id}, refusing retention cleanup")
        }
        t.query_one("select pos from pp_audit_head for update", &[])?;
        let count = t.execute("delete from pp_audit where chain_pos<=$1", &[&r.get::<_,i64>(0)])?;
        t.execute("update pp_audit_head set base=$1", &[&r.get::<_,String>(1)])?;
        crate::store::audit(&mut t,"system","audit-retention","",&format!("{count} rows removed"))?;
    }
    t.commit()?;
    Ok(())
}
