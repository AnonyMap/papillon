use crate::host::PHost;
use anyhow::{Context, Result};
use papillon_expr::{value::Fields, Ctx, Value};
use papillon_process::Engine;
use serde_json::Value as J;

fn default_recipients(raw: &str) -> Vec<papillon_process::model::Assignee> {
    use papillon_process::model::Assignee;
    if let Some(expr) = raw.trim().strip_prefix('=') {
        return vec![Assignee { kind: "expression".into(), value: expr.into() }];
    }
    raw.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            let (kind, value) = s.strip_prefix("group:").map_or(("user", s), |g| ("group", g));
            Assignee { kind: kind.into(), value: value.into() }
        })
        .collect()
}

pub(super) fn notify_error(h: &PHost, e: &Engine, t: &papillon_process::Token, vars: &Fields) -> Result<()> {
    notify(h, e, Some(t), t.node, vars)
}

pub(super) fn failed_start(h: &PHost, p: &J) -> Result<()> {
    let Some(o) = p["model"].as_str().and_then(|id| h.reg.get(id)) else { return Ok(()) };
    let model = o.model()?;
    let node = p["node"].as_i64().context("Missing start node")?;
    let e = Engine { model: &model, host: h, pid: 0, initiator: p["runAs"].as_str().unwrap_or_default().into(),
        started: chrono::Utc::now().naive_utc() };
    notify(h, &e, None, node, &Engine::initial_pvs(&model, &Fields::new())?)
}

fn notify(h: &PHost, e: &Engine, token: Option<&papillon_process::Token>, node: i64, vars: &Fields) -> Result<()> {
    let defaults;
    let recipients = if e.model.alerts.is_empty() {
        defaults = default_recipients(&h.app.cfg.effective(&mut h.c.borrow_mut(), "process.alerts")?);
        &defaults
    } else {
        &e.model.alerts
    };
    // Avoid re-evaluating large groups and recipient expressions on every
    // failed run. The atomic claim below still arbitrates concurrent senders.
    if recipients.is_empty() || h.c.borrow_mut().query_opt(
        "select 1 from pp_alert_window where model=$1 and node=$2 and sent > clock_timestamp()-interval '15 minutes'",
        &[&e.model.uuid, &node])?.is_some() { return Ok(()) }
    let mut people = std::collections::BTreeSet::new();
    let mut groups = std::collections::BTreeSet::new();
    for a in recipients {
        let targets = if a.kind == "expression" {
            // A bad recipient rule must not roll back the pause.
            match h.step(|| Ctx::new(h).run(&a.value, &e.env(vars, token))) {
                Ok(v) => v.items(),
                Err(err) => {
                    h.app.log.error(&format!("Process {} alert recipients: {err}", e.pid));
                    continue;
                }
            }
        } else {
            vec![Value::obj(&a.kind, &a.value)]
        };
        for v in targets {
            let name = v.to_text();
            if matches!(&v,Value::Obj(o) if o.kind=="group") || h.reg.get(&name).is_some_and(|o| o.kind == "group") {
                groups.insert(name);
            } else if !name.is_empty() {
                people.insert(name.to_lowercase());
            }
        }
    }
    if people.is_empty() && groups.is_empty() { return Ok(()) }
    let users: Vec<_> = people.into_iter().collect();
    let groups: Vec<_> = groups.into_iter().collect();
    let rows = h.c.borrow_mut().query(
        "with recursive g(id) as (select unnest($2::text[]) union select m.member from pp_members m join g on m.grp=g.id where m.is_group)
        select username,email from pp_user where active and (lower(username)=any($1)
        or lower(username) in (select lower(m.member) from pp_members m join g on m.grp=g.id where not m.is_group))
        and (expires_on is null or expires_on>(now() at time zone 'UTC')::date) order by username limit 200",
        &[&users, &groups],
    )?;
    // Claim the window in the same transaction as the notices on every engine.
    if rows.is_empty() || h.c.borrow_mut().execute(
        "insert into pp_alert_window values ($1,$2,clock_timestamp()) on conflict(model,node)
         do update set sent=excluded.sent where pp_alert_window.sent <= excluded.sent - interval '15 minutes'",
        &[&e.model.uuid, &node])? == 0 { return Ok(()) }
    let (process, id, message) = match token {
        Some(t) => (Some(e.pid), t.id, format!("Process {} ({}) stopped on an error at step {}.", e.pid, e.model.name, node)),
        None => (None, node, format!("Scheduled start failed for {} at step {}.", e.model.name, node)),
    };
    for r in rows {
        let email: &str = r.get(1);
        let inserted = h.c.borrow_mut().execute(
            "insert into pp_process_alert(username,process,token,message) values($1,$2,$3,$4) on conflict do nothing",
            &[&r.get::<_, &str>(0), &process, &id, &message],
        )?;
        if inserted == 1 && !email.trim().is_empty() && !email.contains([',', ';', '\n', '\r']) {
            h.queue_mail(email, "", "", "Process stopped on an error", &message, false)?;
        }
    }
    Ok(())
}

pub fn alerts(h: &PHost) -> Result<Vec<J>> {
    Ok(h.c
        .borrow_mut()
        .query("select id,message from pp_process_alert where username=$1 order by id desc limit 100", &[&h.user.username])?
        .iter()
        .map(|r| serde_json::json!({"id":r.get::<_,i64>(0),"message":r.get::<_,String>(1)}))
        .collect())
}

#[test]
fn alert_targets() {
    let list = default_recipients(" alice, group:staff, ");
    assert_eq!(list[0].value, "alice");
    assert_eq!(list[1].kind, "group");
    assert_eq!(default_recipients("={pp!initiator, pv!owner}").len(), 1);
}
