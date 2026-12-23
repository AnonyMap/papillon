//! Read-only admin report. Do not include variable values, mail or error payloads.
use crate::{admin, design, host::PHost, records::Table, timings};
use anyhow::Result;
use serde_json::{json, Value as J};
use std::collections::BTreeSet;

pub fn outbox_failures(c: &mut crate::db::Conn) -> Result<i64> {
    Ok(c.query_one("select count(*) from pp_outbox o where status='failed' or (error is not null and at > now()-interval '7 days') or
          (status='queued' and exists(select from pp_job j where j.kind in ('email','email-full') and j.payload->>'id'=o.id::text and j.error is not null))", &[])?.get(0))
}

pub const URL_SETUP: &str = "Task emails omit links. Set server.url in PAPILLON_HOME/conf/custom.properties or set PAPILLON_SERVER_URL, then restart Papillon.";

pub fn report(h: &PHost) -> Result<J> {
    let mut findings = Vec::new();
    let mut add = |severity: &str, check: &str, count: i64, id: &str, page: &str, advice: &str| {
        if count == 0 { return }
        let obj = h.reg.get(id);
        let (name, href) = match obj {
            Some(o) => (o.name.clone(),format!("/suite/design/object/{}",o.uuid)),
            None => (if id.is_empty() { page.to_string() } else { id.to_string() },format!("/suite/admin/{page}")),
        };
        findings.push(json!({"severity":severity,"check":check,"count":count,"object":name,"uuid":id,"href":href,"advice":advice}));
    };
    if h.app.cfg.get("server.url").trim().is_empty() {
        add("warning","Missing server.url",1,"","outbox",URL_SETUP);
    }
    let guidance = design::health(h,None,None)?;
    for f in guidance["findings"].as_array().into_iter().flatten() {
        let text = |key: &str| f[key].as_str().unwrap_or_default();
        let action = match text("group") {
            "Tests" => "Add a normal case and a failure case.",
            "Descriptions" => "Describe the purpose and owner.",
            "Unreferenced" => "Check dynamic callers before retiring it.",
            "Missing objects" => "Restore or replace the missing references.",
            "Unused variables" => "Check callers before removing unused inputs.",
            _ => "Review this object in Design Guidance.",
        };
        add(if text("level") == "recommendation" { "info" } else { "warning" },
            text("group"),1,text("uuid"),"overview",&format!("{}. {action}",text("text").trim_end_matches('.')));
    }
    let guided = guidance["findings"].as_array().map_or(0, Vec::len);
    for o in h.reg.of("processModel") {
        let Ok(m) = papillon_process::model::parse(&o.xml) else { continue };
        if m.pvs.len() >= 50 {
            add("warning","Many process variables",m.pvs.len() as i64,&o.uuid,"processes","Remove unused variables and keep only record keys between steps.");
        }
        let lists = m.pvs.iter().filter(|p| p.ty.ends_with("?list") || p.ty.ends_with("[]")).count();
        add("info","Potentially unbounded lists",lists as i64,&o.uuid,"processes","Cap list inputs and page queries before assigning process variables.");
        for n in m.nodes {
            if let Some(mu) = n.multi.filter(|m| !m.sequential) {
                let size = mu.expr.trim().trim_start_matches('=').trim().parse::<i64>().ok();
                if size.is_none_or(|v| v >= 50) {
                    add("warning","Parallel fan-out",1,&o.uuid,"processes",&format!("Check the batch size at {}. Limit dynamic or large batches or run sequentially.",n.name));
                }
            }
        }
    }
    let objs = h.reg.all().cloned().collect::<Vec<_>>();
    let times = timings::report(&objs);
    for rule in times["rules"].as_array().into_iter().flatten() {
        let ms = rule["mean"].as_f64().unwrap_or_default();
        if ms >= 500. {
            add("warning","Slow evaluation",rule["calls"].as_i64().unwrap_or(1),rule["uuid"].as_str().unwrap_or_default(),"overview",
                &format!("Mean {ms:.1} ms on this node. Review Response Times and move repeated queries out of loops."));
        }
    }
    let mut c = h.c.borrow_mut();
    for row in c.query("select j.payload->>'model',u.username,count(*) from pp_job j
        join pp_user u on lower(u.username)=lower(j.payload->>'runAs')
        where j.kind='start' and j.payload->>'model' is not null and u.role='admin' group by 1,2", &[])? {
        let user: &str = row.get(1);
        add("warning","Schedule runs as administrator",row.get(2),row.get(0),"jobs",
            &format!("Scheduled as {user}. Review permissions and republish with a least-privileged account."));
    }
    if h.app.cfg.effective(&mut c,"cleanup.process-days")? == "0" {
        add("warning","Process cleanup disabled",1,"","settings","The default keeps finished processes indefinitely. Review model overrides and archival requirements before setting cleanup.process-days.");
    }
    for row in c.query("select model, count(*) filter(where status='active'),
        count(*) filter(where status='paused'),
        count(*) filter(where status='active' and started_at < now()-interval '30 days'),
        count(*) filter(where octet_length(pvs::text) >= 1048576),
        count(*) filter(where status='active' and state->'tokens'='[]'::jsonb)
        from pp_process where status in ('active','paused') group by model",&[])? {
        let id: String = row.get(0);
        let active: i64 = row.get(1);
        if active >= 100 { add("warning","Many active instances",active,&id,"processes","Check arrival rates, completion paths and worker capacity."); }
        add("critical","Paused on error",row.get(2),&id,"processes","Inspect the failing step in Processes. Correct its inputs before retrying.");
        add("warning","Active over 30 days",row.get(3),&id,"processes","Review overdue tasks and waits against the expected lifetime.");
        add("warning","Large process variables",row.get(4),&id,"processes","At least 1 MiB per instance. Store records separately and pass identifiers.");
        add("critical","Stuck without a runnable path",row.get(5),&id,"processes","Inspect missing join arrivals in Processes before repairing the path.");
    }
    add("warning","Server errors",h.app.log.errors.load(std::sync::atomic::Ordering::Relaxed) as i64,"","logs",
        "Review server.log for recurring errors on this node since startup.");
    let jobs = c.query_one("select (select count(*) from pp_job where run_at='infinity'),
        (select count(*) from pp_job_queue where run_at < now()-interval '1 minute' and not held)",&[])?;
    add("critical","Failed jobs",jobs.get(0),"","jobs","Inspect the job error and correct its cause before retrying.");
    add("warning","Late jobs",jobs.get(1),"","jobs","Check engine availability and queue throughput.");
    add("critical","Outbox failures",outbox_failures(&mut c)?,"","outbox","Check SMTP settings and email jobs before retrying delivery.");
    let nodes = admin::nodes(&mut c,h.app)?;
    for n in nodes.iter().filter(|n| n["up"] == false) {
        add("critical","Node unavailable",1,"","overview",&format!("Check the service and database connection on {}.",n["name"].as_str().unwrap_or_default()));
    }

    // A composite index only helps this lookup reliably with the key first.
    let mut indexed = BTreeSet::new();
    let mut tables = BTreeSet::new();
    for row in c.query("select t.relname::text,a.attname::text from pg_stat_user_tables t
        left join pg_index i on i.indrelid=t.relid and i.indisvalid and i.indpred is null
        left join pg_attribute a on a.attrelid=t.relid and a.attnum=i.indkey[0]
        where t.schemaname='appdata'",&[])? {
        let table:String = row.get(0);
        tables.insert(table.clone());
        if let Some(col) = row.get::<_,Option<String>>(1) { indexed.insert((table,col)); }
    }
    let mut seen = BTreeSet::new();
    for o in h.reg.of("recordType") {
        for r in o.data["relationships"].as_array().into_iter().flatten() {
            for (id,field) in [(o.uuid.as_str(),"from"),(r["target"].as_str().unwrap_or_default(),"to")] {
                let Some(rt) = h.reg.get(id).filter(|x| x.kind=="recordType") else { continue };
                let Ok(t) = Table::record(&h.reg,&rt) else { continue };
                let Ok(col) = t.col(r[field].as_str().unwrap_or_default()) else { continue };
                let key = (t.name.clone(),col.column.clone());
                if tables.contains(&t.name) && !indexed.contains(&key) && seen.insert(key) {
                    add("warning","Unindexed relationship key",1,id,"overview",&format!("Review the join plan for appdata.{}.{} and consider a leading index.",t.name,col.column));
                }
            }
        }
    }
    // What concerns the whole system comes before advice about single objects, which can be long
    findings.rotate_left(guided);
    findings.sort_by_key(|f| match f["severity"].as_str() { Some("critical") => 0, Some("warning") => 1, _ => 2 });
    Ok(json!({"findings":findings,"nodes":nodes,"generated":chrono::Utc::now()}))
}
