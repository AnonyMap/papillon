use super::start_at;
use crate::host::PHost;
use anyhow::{bail, Context, Result};
use papillon_expr::value::Fields;
use serde_json::Value as J;

fn next_start(
    c: &mut impl postgres::GenericClient,
    s: &papillon_process::schedule::Schedule,
) -> Result<chrono::DateTime<chrono::Utc>> {
    let cal = if s.calendar.trim().is_empty() {
        None
    } else {
        Some(crate::admin::load_calendar(c, &crate::admin::calendar_key(&s.calendar)?)?)
    };
    // Use the job table's clock on every node, even when system clocks differ.
    let after = if s.repeat == "once" { None } else { Some(c.query_one("select clock_timestamp()", &[])?.get(0)) };
    s.next(after, cal.as_ref())
}

/// Publishing, restoring and importing share this path. An unrelated edit
/// must neither replay a consumed one-shot nor discard an overdue start.
pub fn publish_timers(c: &mut impl postgres::GenericClient, uuid: &str, old: Option<&str>, xml: &str, user: &str, mut import_log: Option<&mut Vec<String>>) -> Result<()> {
    let schedules = |text: &str| -> Result<std::collections::BTreeMap<_, _>> {
        let mut out = std::collections::BTreeMap::new();
        if text.contains("papillonRecurrence") {
            for n in papillon_process::parse(text)?.nodes {
                if let Some(s) = n.schedule {
                    if n.kind != "core.0" || n.message_start || out.insert(n.id, s).is_some() {
                        bail!("Invalid scheduled start")
                    }
                }
            }
        }
        Ok(out)
    };
    let previous = schedules(old.unwrap_or(""))?;
    let current = schedules(xml)?;
    for node in previous.keys().chain(current.keys().filter(|k| !previous.contains_key(k))) {
        let unchanged = current.get(node) == previous.get(node);
        if unchanged {
            // Wait for any in-flight start before deciding whether a one-off
            // was consumed. Never reset a healthy job's due time.
            let row = c.query_opt("select error is null and attempts=0 and isfinite(run_at)
                from pp_job where kind='start' and payload->>'model'=$1 and payload->>'node'=$2 for update",
                &[&uuid, &node.to_string()])?;
            if row.is_none() && current[node].repeat == "once" { continue }
            if row.is_some_and(|r| r.get::<_,bool>(0)) && !(import_log.is_some() && current[node].repeat == "once") {
                c.execute("update pp_job set payload=payload || jsonb_build_object('runAs',$3::text)
                    where kind='start' and payload->>'model'=$1 and payload->>'node'=$2", &[&uuid, &node.to_string(), &user])?;
                continue;
            }
        }
        c.execute(
            "delete from pp_job where kind='start' and payload->>'model'=$1 and payload->>'node'=$2",
            &[&uuid, &node.to_string()],
        )?;
        if let Some(s) = current.get(node) {
            if let Some(notes) = import_log.as_deref_mut().filter(|_| s.repeat == "once") {
                // An expired timer does not require the source environment's calendar.
                let due = s.next(None, None)?;
                if c.query_one("select $1::timestamptz <= clock_timestamp()", &[&due])?.get::<_,bool>(0) {
                    let note = format!("Skipped past one-time start {node} due {due}");
                    crate::store::audit(c, user, "schedule-skipped", uuid, &note)?;
                    notes.push(note);
                    continue;
                }
            }
            let due = next_start(c, s)?;
            let payload = serde_json::json!({"model":uuid,"node":node,"runAs":user});
            c.execute("insert into pp_job(kind,payload,run_at) values('start',$1,$2)", &[&payload, &due])?;
            crate::store::audit(c, user, "schedule", uuid, &format!("Start {node} due {due}"))?;
        } else {
            crate::store::audit(c, user, "unschedule", uuid, &node.to_string())?;
        }
    }
    Ok(())
}

pub(super) fn scheduled_start(h: &PHost, job: i64, p: &J) -> Result<bool> {
    let uuid = p["model"].as_str().context("Missing scheduled model")?;
    let node = p["node"].as_i64().context("Missing start node")?;
    let Some(o) = h.reg.get(uuid) else { return Ok(false) };
    if h.can(&o) < crate::auth::Level::Viewer {
        bail!("The scheduled account cannot start this model")
    }
    let m = o.model()?;
    let Some(s) = m.nodes.iter().find(|n| n.id == node).and_then(|n| n.schedule.as_ref()) else { return Ok(false) };
    let run = start_at(h, &o, &Fields::new(), None, super::Entry::Timer(node))?;
    let mut c = h.c.borrow_mut();
    crate::store::audit(&mut **c, &h.user.username, "timer-start", uuid, &format!("Node {node}, process {}", run.id))?;
    if s.repeat == "once" {
        return Ok(false);
    }
    let due = next_start(&mut **c, s)?;
    c.execute("update pp_job set run_at=$2,error=null,attempts=0 where id=$1", &[&job, &due])?;
    Ok(true)
}
