//! Both process viewers have the same privacy boundary, including task history.
use crate::host::PHost;
use anyhow::Result;
use papillon_expr::{encrypted::masked, Ctx, Host, Value};
use serde_json::{json, Value as J};
use std::collections::HashMap;

/// How many finished steps a viewer lists. Older ones stay in the database.
const SHOWN: usize = 2000;

pub fn details(h: &PHost, id: i64) -> Result<J> {
    let row = h.c.borrow_mut().query_opt("select name,status,state,pvs,model,initiator,held_by<>'{}',
        held_by<>array[id] and held_by<>'{}',model_version,(extract(epoch from ended_at)*1000)::bigint,parent
        from pp_process where id=$1", &[&id])?;
    let Some(r) = row.filter(|r| super::can_repair(h, r.get(4)) || r.get::<_, &str>(5).eq_ignore_ascii_case(&h.user.username))
        else { return crate::http::deny(404, "This process doesn't exist, or someone else started it") };
    let mut state = masked(r.get(2));
    // The original record may contain fields hidden from a model administrator.
    if let Some(o) = state.as_object_mut() { o.remove("update"); }
    let model = super::model(h, r.get(4), r.get(8)).ok();
    let variables = masked(r.get(3));
    let mut labels = Labels::default();
    let rows: Vec<_> = variables.as_object().into_iter().flatten().map(|(name, raw)| {
        let declared = model.as_ref().and_then(|m| m.pvs.iter().find(|p| &p.name == name)).map(|p| p.ty.as_str());
        let v = Value::from_storage(raw);
        let ty = variable_type(h, declared, &v);
        json!({"name":name,"type":ty,"value":display(h, &v, &mut labels)})
    }).collect();
    let mut c = h.c.borrow_mut();
    let mut steps = Vec::new();
    // Newest first, and only as many as a person can use: a process that runs for years keeps every step
    let mut before = i64::MAX;
    while steps.len() <= SHOWN {
        let batches = c.query("select seq, jsonb_path_query_array(events,'$[last-2000 to last]') from pp_process_steps
            where process=$1 and seq<$2 order by seq desc limit 40", &[&id, &before])?;
        let Some(last) = batches.last() else { break };
        before = last.get(0);
        for batch in batches {
            if let J::Array(events) = batch.get(1) { steps.extend(events.into_iter().rev()); }
        }
    }
    let trimmed = steps.len() > SHOWN;
    steps.truncate(SHOWN);
    steps.reverse();
    let oldest = if trimmed { steps.iter().filter_map(|s| s["finished"].as_i64()).min().unwrap_or(0) } else { 0 };
    let mut exits = HashMap::new();
    for (i, step) in steps.iter().enumerate() {
        if matches!(step["result"].as_str(), Some("completed" | "timed out" | "skip" | "restart" | "back" | "cancelled" | "replaced")) {
            if let Some(token) = step["token"].as_i64() { exits.insert(token, i); }
        }
    }
    // A designer may run the output mappings. The task owner is the submitter.
    let mut tasks = HashMap::new();
    for row in c.query("select token, jsonb_build_object('node',node,'token',token,'name',name,'result',status,
        'started',(extract(epoch from created_at)*1000)::bigint,'finished',(extract(epoch from completed_at)*1000)::bigint,
        'actor',case when status in ('accepted','completed') then owner end,'handoffs',a.actions,
        'people',case when status in ('assigned','accepted') then (select jsonb_agg(case when p.kind='user'
            then coalesce((select nullif(trim(first_name||' '||last_name),'') from pp_user u where lower(u.username)=lower(p.id)),p.id)
            else coalesce((select o.name from pp_object o where o.uuid=p.id and o.kind='group'),p.id) end)
            from (select kind,id from pp_task_assignee where task=t.id order by kind,id limit 10) p) end)
        from (select * from pp_task where process=$1 and (completed_at is null or completed_at>=to_timestamp($2::bigint/1000.0))
            order by completed_at is not null, id desc limit 5000) t left join lateral (
            select jsonb_agg(jsonb_build_object('action',action,'by',username,'at',at,
                'to',case when action='task-reassign' then detail end) order by at,id) actions
            from pp_audit where action in ('task-accept','task-reassign','task-return','task-cancel') and target=t.id::text
        ) a on true order by t.id", &[&id, &oldest])? {
        let token: i64 = row.get(0);
        let task: J = row.get(1);
        if let Some(&i) = exits.get(&token) {
            if task["result"] == "completed" { steps[i]["actor"] = task["actor"].clone(); }
            steps[i]["handoffs"] = task["handoffs"].clone();
        } else { tasks.insert(token, task); }
    }
    let mut timers = HashMap::new();
    for job in c.query("select (payload->>'token')::bigint,to_jsonb(run_at) from pp_job
        where kind in ('delay','timer') and payload->>'process'=$1", &[&id.to_string()])? {
        timers.insert(job.get::<_,i64>(0), job.get::<_,J>(1));
    }
    let mut children = HashMap::new();
    for child in c.query("select parent_token,id,name from pp_process where parent=$1 and parent_token is not null
        and status in ('active','paused') order by id desc limit 1000", &[&id])? {
        children.insert(child.get::<_,i64>(0), json!({"id":child.get::<_,i64>(1),"name":child.get::<_,String>(2)}));
    }
    let ended: Option<i64> = r.get(9);
    for t in state["tokens"].as_array().into_iter().flatten() {
        let Some(token) = t["id"].as_i64() else { continue };
        if t["state"] == "error" && steps.iter().rev().any(|x| x["token"] == token && x["result"] == "error") { continue }
        let node = t["node"].as_i64().unwrap_or_default();
        let name = model.as_ref().and_then(|m| m.nodes.iter().find(|n| n.id == node)).map(|n| &n.name);
        let mut step = tasks.remove(&token).unwrap_or_else(|| json!({"node":node,"token":token,"name":name,
            "result":if ended.is_some() { "cancelled" } else { t["state"].as_str().unwrap_or("") },
            "started":t["entered"],"finished":ended,"detail":t["message"]}));
        if t["state"] == "queued" { step["started"] = J::Null; }
        else if let Some(start) = t["join_started"].as_i64().filter(|a| *a>0).or(t["entered"].as_i64()) {
            step["started"] = json!(start);
        }
        step["instance"] = t["instance"].clone();
        step["batch"] = t["batch"].clone();
        step["round"] = json!(t["occurrence"].as_i64().unwrap_or_else(|| state["done"][node.to_string()].as_i64().unwrap_or(0)+1));
        step["due"] = json!(timers.get(&token));
        if t["state"] == "sub" { step["child"] = json!(children.get(&token)); }
        steps.push(step);
    }
    // A partial join has arrivals but no live token until the other path arrives.
    for (key, arrivals) in state["arrived"].as_object().into_iter().flatten() {
        let Ok(node) = key.parse::<i64>() else { continue };
        if !arrivals.as_array().is_some_and(|a| !a.is_empty())
            || state["tokens"].as_array().is_some_and(|ts| ts.iter().any(|t| t["node"] == node)) { continue }
        let name = model.as_ref().and_then(|m| m.nodes.iter().find(|n| n.id == node)).map(|n| &n.name);
        steps.push(json!({"node":node,"name":name,"result":if ended.is_some() {"cancelled"} else {"waiting for join"},
            "started":state["join_times"][key][0].as_i64().filter(|v| *v>0),"finished":ended,
            "round":state["done"][key].as_i64().unwrap_or(0)+1}));
    }
    // Includes older completed tasks and siblings cancelled by a terminating path.
    steps.extend(tasks.into_values());
    steps.sort_by_key(|x| x["finished"].as_i64().unwrap_or(i64::MAX));
    Ok(json!({"name":r.get::<_,String>(0),"status":r.get::<_,String>(1),"held":r.get::<_,bool>(6),
        "parentPaused":r.get::<_,bool>(7),"state":state,"variables":variables,"variableRows":rows,
        "model":r.get::<_,String>(4),"steps":steps,"stepsTrimmed":trimmed,"parent":r.get::<_,Option<i64>>(10)}))
}

fn variable_type(h: &PHost, declared: Option<&str>, v: &Value) -> String {
    let Some(ty) = declared.filter(|t| !t.is_empty()) else {
        return match v {
            Value::Obj(o) => o.kind.clone(),
            _ => v.type_name().into(),
        }
    };
    let short = crate::records::short(ty).trim_end_matches("[]");
    let name = if ty.starts_with("{urn:com:appian:recordtype:datatype}") {
        h.readable_record(&Value::obj("recordType", short)).map_or_else(|_| "Record".into(), |rt| rt.name.clone())
    } else {
        match short {
            "dateTime" | "DateTime" => "Date and Time".into(),
            "date" => "Date".into(), "time" => "Time".into(),
            "string" => "Text".into(), "int" => "Integer".into(), "boolean" => "Boolean".into(),
            "double" | "float" | "decimal" => "Decimal".into(), "Variant" => "Any type".into(),
            _ => short.to_string(),
        }
    };
    if ty.ends_with("?list") || ty.ends_with("[]") { format!("List of {name}") } else { name }
}

#[derive(Default)]
struct Labels {
    names: HashMap<(String,String), Option<String>>,
    types: HashMap<String, Option<(crate::store::Obj, Option<String>)>>,
}

// Resolve only typed references in the masked snapshot. Bound expensive lookups
// across the entire page, including references inside lists and maps.
fn display(h: &PHost, v: &Value, labels: &mut Labels) -> J {
    match v {
        Value::List(items) => J::Array(items.iter().map(|v| display(h,v,labels)).collect()),
        Value::Map(fields) | Value::Typed(_,fields) => {
            let values = J::Object(fields.iter().map(|(k,v)| (k.clone(),display(h,v,labels))).collect());
            if let Value::Typed(id,_) = v {
                let id = id.trim_start_matches("{urn:com:appian:recordtype:datatype}");
                // A list can hold thousands of records of one type
                let known = labels.types.entry(id.to_owned()).or_insert_with(|| {
                    let kind = Value::obj("recordType",id);
                    let rt = h.readable_record(&kind).ok()?;
                    Some((rt, h.record_table(&kind).ok().and_then(|t| t.cols.into_iter().find(|c| c.key)).map(|c| c.name)))
                }).clone();
                if let Some((rt, key)) = known {
                    let title = key.and_then(|key| v.field(&key)).filter(|k| matches!(k,Value::Int(_) | Value::Text(_)))
                        .and_then(|key| label(labels, &format!("record:{}",rt.uuid), &key.to_text(), || {
                            let reader = h.reader();
                            h.step(|| crate::pick::record_title(h,&Ctx::new(&reader),&rt,key)
                                .map_err(|e| papillon_expr::ExprError::new(e.to_string()))).ok().flatten()
                        }));
                    return json!({"$v":values,"$title":title.as_deref().unwrap_or(&rt.name)})
                }
            }
            values
        }
        Value::Obj(o) => {
            let name = label(labels, &o.kind, &o.id, || match o.kind.as_str() {
                "user" => {
                    let u = h.user_record(&o.id).ok()??;
                    let name = format!("{} {}",u.field("firstName")?.to_text(),u.field("lastName")?.to_text());
                    Some(if name.trim().is_empty() { o.id.clone() } else { name.trim().into() })
                }
                "group" => h.reg.get(&o.id).filter(|g| g.kind == "group").map(|g| g.name.clone()),
                "document" if crate::http::can_download(h,&o.id).unwrap_or(false) =>
                    h.system("document",&[v.clone(),Value::text("name")])?.ok().map(|n| n.to_text()),
                "recordType" => h.readable_record(v).ok().map(|r| r.name.clone()),
                _ => None,
            });
            json!({"$obj":o.kind,"id":o.id,"label":name})
        }
        _ => v.to_storage(),
    }
}

fn label(labels: &mut Labels, kind: &str, id: &str, lookup: impl FnOnce() -> Option<String>) -> Option<String> {
    let key = (kind.to_owned(),id.to_owned());
    if let Some(name) = labels.names.get(&key) { return name.clone() }
    if labels.names.len() >= 200 { return None }
    let name = lookup().filter(|n| !n.is_empty());
    labels.names.insert(key,name.clone());
    name
}
