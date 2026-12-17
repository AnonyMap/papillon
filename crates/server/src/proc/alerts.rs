use crate::host::PHost;
use anyhow::Result;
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
    let defaults;
    let recipients = if e.model.alerts.is_empty() {
        defaults = default_recipients(&h.app.cfg.effective(&mut h.c.borrow_mut(), "process.alerts")?);
        &defaults
    } else {
        &e.model.alerts
    };
    let mut people = std::collections::BTreeSet::new();
    for a in recipients {
        let targets = if a.kind == "expression" {
            // A bad recipient rule must not roll back the pause.
            match h.step(|| Ctx::new(h).run(&a.value, &e.env(vars, Some(t)))) {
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
                people.extend(h.members(&name)?.into_iter().map(|u| u.to_lowercase()));
            } else if !name.is_empty() {
                people.insert(name.to_lowercase());
            }
        }
    }
    if people.is_empty() {
        return Ok(());
    }
    // Don't expose variable values or the raw exception to recipients.
    let message = format!("Process {} ({}) stopped on an error at step {}.", e.pid, e.model.name, t.node);
    let users: Vec<_> = people.into_iter().collect();
    let rows = h.c.borrow_mut().query(
        "select username,email from pp_user where active and lower(username)=any($1)
        and (expires_on is null or expires_on>=(now() at time zone 'UTC')::date)",
        &[&users],
    )?;
    for r in rows {
        let email: &str = r.get(1);
        let inserted = h.c.borrow_mut().execute(
            "insert into pp_process_alert(username,process,token,message) values($1,$2,$3,$4) on conflict do nothing",
            &[&r.get::<_, &str>(0), &e.pid, &t.id, &message],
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
