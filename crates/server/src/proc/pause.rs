use super::{can_repair, fields, lock_tree, resume};
use crate::{host::PHost, http::deny};
use anyhow::Result;
use papillon_expr::{value::Fields, Value};
use serde_json::{json, Value as J};

pub(crate) fn stopped<T>() -> Result<T> {
    deny(423, "This process is paused. Try again after it resumes.")
}

pub fn control(h: &PHost, id: i64, action: &str) -> Result<()> {
    let model = h.c.borrow_mut().query_opt("select model from pp_process where id=$1", &[&id])?;
    if !model.is_some_and(|r| can_repair(h, r.get(0))) {
        return deny(403, "You don't have permission to manage this process");
    }
    lock_tree(h, id)?;
    // Bulk actions only wait a moment for that lock. Steps that run from here on wait as long as ever
    h.c.borrow_mut().batch_execute("set local lock_timeout to default")?;
    let rows = h.c.borrow_mut().query("with recursive tree as (
        select id,model,status,held_by from pp_process where id=$1
        union select p.id,p.model,p.status,p.held_by from pp_process p join tree t on p.parent=t.id
            where p.status in ('active','paused')
        ) select * from tree order by id", &[&id])?;
    let Some(root) = rows.iter().find(|r| r.get::<_,i64>(0) == id && matches!(r.get::<_, &str>(2), "active" | "paused")) else {
        return deny(409, "This process has already ended");
    };
    if !rows.iter().all(|r| can_repair(h, r.get(1))) {
        return deny(403, "Ask an administrator of its subprocesses to manage this process");
    }
    let ids: Vec<i64> = rows.iter().map(|r| r.get(0)).collect();
    let holds: Vec<i64> = root.get(3);
    match action {
        "cancel" => super::cancel(h, id)?,
        "retry" => {
            if !h.user.admin() { return deny(403, "Only system administrators can retry all failed steps") }
            super::retry(h, id)?;
        }
        "pause" => {
            if !holds.is_empty() { return deny(409, "This process is already paused") }
            let mut c = h.c.borrow_mut();
            // Serialize the capability check with the first heartbeat of a joining node.
            c.batch_execute("lock table pp_node in share mode")?;
            if c.query_opt("select 1 from pp_node where pause_beat is distinct from seen_at and seen_at > now()-interval '30 seconds' limit 1", &[])?.is_some() {
                return deny(409, "Finish upgrading all running nodes before pausing a process");
            }
            c.execute("update pp_process set held_by=array_append(held_by,$1) where id=any($2)", &[&id,&ids])?;
        }
        "resume" => {
            if holds.is_empty() { return deny(409, "This process isn't paused") }
            if holds != [id] { return deny(409, "Resume the parent process first") }
            h.c.borrow_mut().execute("update pp_process set held_by=array_remove(held_by,$1) where id=any($2)", &[&id,&ids])?;
            // A node from before the update gives up on jobs it isn't allowed to run
            let keys: Vec<String> = ids.iter().map(i64::to_string).collect();
            h.c.borrow_mut().execute("update pp_job set run_at=now(), attempts=0, error=null where run_at='infinity' and error like '%is paused%'
                and kind in ('timer','delay','escalation') and payload->>'process'=any($1)", &[&keys])?;
            // A step takes one message at a time: the first parked one goes, unless another is on its way.
            // One that arrives this very moment wins, and the parked one stays under Background jobs
            let _ = h.step(|| h.c.borrow_mut().execute("update pp_job j set run_at=now(), attempts=0, error=null where kind='message' and run_at='infinity' and error like '%is paused%'
                and payload->>'process'=any($1) and not exists(select 1 from pp_job o where o.kind='message' and o.id<>j.id
                    and o.payload->>'process'=j.payload->>'process' and o.payload->>'token'=j.payload->>'token' and (o.run_at<>'infinity' or o.id<j.id))", &[&keys]).map_err(crate::records::db));
            let pending = h.c.borrow_mut().query("select id,pending_children from pp_process
                where id=any($1) and held_by='{}' and pending_children<>'[]' order by id desc", &[&ids])?;
            for row in pending {
                let parent: i64 = row.get(0);
                h.c.borrow_mut().execute("update pp_process set pending_children='[]' where id=$1", &[&parent])?;
                for (token, values, failure) in serde_json::from_value::<Vec<(i64,J,Option<String>)>>(row.get(1))? {
                    child_result(h, parent, token, fields(&values), failure)?;
                }
            }
        }
        _ => return deny(404, "Unknown process action"),
    }
    crate::store::audit(&mut **h.c.borrow_mut(), &h.user.username, &format!("process-{action}"), &id.to_string(),
        &format!("{} processes in tree", ids.len()))?;
    Ok(())
}

// The tree is locked. In particular a child can be cancelled separately
// while the parent is paused. Never run the parent's step in that case.
pub(super) fn child_result(h: &PHost, parent: i64, token: i64, values: Fields, failure: Option<String>) -> Result<()> {
    if h.c.borrow_mut().query_opt("select 1 from pp_process where id=$1 and held_by<>'{}'", &[&parent])?.is_some() {
        let result = json!([[token,Value::map(values).to_storage(),failure]]);
        h.c.borrow_mut().execute("update pp_process set pending_children=pending_children || $2 where id=$1", &[&parent,&result])?;
        return Ok(())
    }
    resume(h, parent, &|e,s,v| {
        if let Some(why) = &failure { return Ok(e.fail(s, token, "sub", why)) }
        let Some(t) = s.tokens.iter().find(|x| x.id == token && x.state == "sub").cloned() else { return Ok(false) };
        e.arrive(s, v, &t, values.clone())?;
        Ok(true)
    })?;
    Ok(())
}
