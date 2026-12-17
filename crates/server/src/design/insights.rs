//! One permission check and database snapshot for totals and their drill-downs.
//! Never use instance names, task labels, log text, or an AI prompt supplied by the browser.
use super::*;
use chrono::{Duration, NaiveDate};
use std::collections::BTreeSet;

#[derive(Default)]
struct Step {
    count: i64,
    open: Count,
    ages: Vec<f64>,
    aged: Vec<usize>,
    runs: BTreeSet<usize>,
    loops: Vec<usize>,
    extra: i64,
    timed: BTreeSet<usize>,
    elapsed: Vec<f64>,
    waits: Vec<f64>,
}
impl Step {
    fn sample(&mut self, i: usize, elapsed: f64, wait: f64) {
        self.timed.insert(i);
        self.elapsed.push(elapsed);
        self.waits.push(wait);
    }
}
#[derive(Default)]
struct Count {
    n: usize,
    runs: BTreeSet<usize>,
}
impl Count {
    fn add(&mut self, i: usize, n: usize) {
        self.n += n;
        self.runs.insert(i);
    }
    fn value(&self) -> J {
        json!({"count":self.n,"runs":self.runs})
    }
}

// Linear interpolation, like PostgreSQL percentile_cont.
fn stats(values: &mut [f64]) -> J {
    if values.is_empty() {
        return J::Null;
    }
    values.sort_by(f64::total_cmp);
    let q = |p: f64| {
        let pos = (values.len() - 1) as f64 * p;
        let base = values[pos.floor() as usize];
        base + (values[pos.ceil() as usize] - base) * pos.fract()
    };
    json!({"n":values.len(),"mean":values.iter().sum::<f64>() / values.len() as f64,"median":q(0.5),"p90":q(0.9)})
}

pub(super) fn route(app: &App, u: &User, j: J) -> Result<Resp> {
    #[cfg(target_arch = "wasm32")]
    let ai = false;
    #[cfg(not(target_arch = "wasm32"))]
    let ai = crate::ai::enabled(&app.cfg);
    let explain = j["explain"] == true;
    if explain && !ai {
        return deny(409, "AI is turned off");
    }
    let mut page = tx(app, u, |h| report(h, &j))?;
    page["ai"] = json!(ai);
    #[cfg(not(target_arch = "wasm32"))]
    if explain {
        page["summary"] = explain_page(app, u, &page)?;
    }
    Ok(Resp::json(page))
}

#[cfg(not(target_arch = "wasm32"))]
fn explain_page(app: &App, u: &User, page: &J) -> Result<J> {
    // Explicit numeric projection. Keep names, IDs, dates and small-group labels local.
    let steps: Vec<_> = page["steps"].as_array().unwrap().iter().take(10).map(|s|
        json!({"duration":s["duration"],"wait":s["wait"],"visits":s["count"],"repeatVisits":s["extra"],"open":s["open"]["count"],"currentWait":s["age"]})).collect();
    let ask = crate::ai::Ask {
        system: "What is slowing these processes down? Give a brief plain-text assessment and one check to try. Refer to steps only by rank (first is #1, descending mean duration). Times are seconds. Wait is part of completed duration. Current wait is age of open work. Missing samples are unknown. Do not infer causes or sum parallel steps. Starts and completions are independent; steps describe starts.".into(),
        prompt: json!({"started":page["started"].as_array().unwrap().len(),"completed":page["completed"].as_array().unwrap().len(),
            "cycle":page["cycle"],"steps":steps,"tasks":page["taskCount"],"overdue":page["lateCount"]}).to_string(),
        fields: vec![], max_tokens: 600, docs: vec![],
    };
    match crate::ai::metered(app, &u.username, "Process insights", &ask) {
        Err((title, m)) => deny(
            if matches!(title, "Too many AI requests" | "The AI service is busy") { 429 } else { 503 },
            format!("{title}. {m}"),
        ),
        Ok(Err(e)) => deny(502, format!("The AI service couldn't answer: {e}")),
        Ok(Ok(a)) => Ok(json!(a.text.trim())),
    }
}

const MAX_GROUPS: usize = 3000;

fn narrow() -> anyhow::Error {
    anyhow!(Http(413, "Too much history. Choose fewer models or a shorter date range.".into()))
}

fn report(h: &PHost, j: &J) -> Result<J> {
    let date = |k: &str| {
        j[k].as_str()
            .filter(|x| x.len() == 10)
            .and_then(|s| s.parse::<NaiveDate>().ok())
            .filter(|d| (1..=9998).contains(&chrono::Datelike::year(d)))
            .ok_or_else(|| anyhow!(Http(400, "Choose both dates".into())))
    };
    let (first, last) = (date("from")?, date("to")?);
    if !(0..92).contains(&(last - first).num_days()) {
        return deny(400, "Choose between 1 and 92 days");
    }
    let midnight = |d: NaiveDate| d.and_hms_opt(0, 0, 0).unwrap().and_utc();
    let (lo, hi) = (midnight(first), midnight(last) + Duration::days(1));
    #[cfg(not(target_arch = "wasm32"))]
    {
        let mut c = h.c.borrow_mut();
        c.batch_execute("set transaction isolation level repeatable read, read only")?;
        c.query_one(
            "select set_config('statement_timeout',least(nullif(setting::int,0),8000)::text,true)
            from pg_settings where name='statement_timeout'",
            &[],
        )?;
    }
    let app = j["app"].as_str().filter(|s| !s.is_empty());
    if let Some(a) = app {
        if need(h, a, Level::Viewer)?.kind != "application" {
            return deny(400, "Choose an application");
        }
    }
    let ids: Vec<String> =
        serde_json::from_value(j["models"].clone()).map_err(|_| anyhow!(Http(400, "Choose process models".into())))?;
    if ids.is_empty() || ids.len() > 100 {
        return deny(400, "Choose 1 to 100 models");
    }
    let members = app.map(|a| members(h, a)).transpose()?;
    let mut models = HashMap::new();
    for id in &ids {
        let o = need(h, id, Level::Viewer)?;
        if o.kind != "processModel" || members.as_ref().is_some_and(|m| !m.contains(id)) {
            return deny(400, "Choose process models in this application");
        }
        models.insert(id.clone(), o);
    }

    // Separate index scans: completions include runs that started before the window.
    let rows = h.c.borrow_mut().query("
        select id,model,model_version,status,started_at,ended_at,false from pp_process
            where model=any($1) and started_at >= $2 and started_at < $3
        union all select id,model,model_version,status,started_at,ended_at,false from pp_process
            where model=any($1) and status='completed' and ended_at >= $2 and ended_at < $3 and started_at < $2
        union all select id,model,model_version,summary->>'status',(summary->>'startedAt')::timestamptz,ended_at,true from pp_process_archive
            where model=any($1) and left(summary->>'startedAt',10) between $4 and $5
            and (summary->>'startedAt')::timestamptz >= $2 and (summary->>'startedAt')::timestamptz < $3
        union all select id,model,model_version,summary->>'status',(summary->>'startedAt')::timestamptz,ended_at,true from pp_process_archive
            where model=any($1) and ended_at >= $2 and ended_at < $3 and summary->>'status'='completed'
            and coalesce((summary->>'startedAt')::timestamptz < $2,true)
        limit 5001", &[&ids,&lo,&hi,&(first-Duration::days(1)).to_string(),&(last+Duration::days(1)).to_string()])?;
    if rows.len() > 5000 {
        return Err(narrow());
    }
    let mut days = BTreeMap::<_, (Vec<usize>, Vec<usize>)>::new();
    for n in 0..=(last - first).num_days() {
        days.insert(first + Duration::days(n), Default::default());
    }
    let (mut runs, mut started, mut completed, mut cycles, mut measured) = (vec![], vec![], vec![], vec![], vec![]);
    let mut live = vec![];
    let mut archived = vec![];
    let mut index = HashMap::new();
    for (i, r) in rows.iter().enumerate() {
        let (id, m, v): (i64, String, i32) = (r.get(0), r.get(1), r.get(2));
        let status: Option<&str> = r.get(3);
        let (start, end, old): (Option<Time>, Option<Time>, bool) = (r.get(4), r.get(5), r.get(6));
        let cycle = start.zip(end).filter(|(s, e)| status == Some("completed") && s <= e).map(|(s, e)| (e - s).as_seconds_f64());
        runs.push(json!({"id":id.to_string(),"model":m,"version":v,"status":status,"start":start,"end":end,"archive":old,"cycle":cycle}));
        if let Some(s) = start.filter(|s| (lo..hi).contains(s)) {
            days.get_mut(&s.date_naive()).unwrap().0.push(i);
            started.push(i);
            if old {
                archived.push(id)
            } else {
                live.push(id)
            }
            index.insert(id, (i, m));
        }
        if let Some(e) = end.filter(|e| status == Some("completed") && (lo..hi).contains(e)) {
            days.get_mut(&e.date_naive()).unwrap().1.push(i);
            completed.push(i);
            if let Some(seconds) = cycle {
                measured.push(i);
                cycles.push(seconds);
            }
        }
    }
    let (mut steps, paths) = history(h, &ids, &index, &live, &archived)?;
    let (owners, task_count, late) = assignments(h, &live, &index, &mut steps)?;
    if steps.len() + paths.len() + owners.len() > MAX_GROUPS {
        return Err(narrow());
    }
    let (ranked, routes) = rank(&models, steps, paths);
    let daily: Vec<_> = days.into_iter().map(|(day, (a, b))| json!({"day":day,"started":a,"completed":b})).collect();
    Ok(json!({"runs":runs,"started":started,"completed":completed,"cycle":stats(&mut cycles),"measured":measured,
        "days":daily,"steps":ranked,"paths":routes,"people":owners,"taskCount":task_count,"lateCount":late}))
}

// The browser gets one safe row per process. Metrics reference offsets into that same snapshot.
type Index = HashMap<i64, (usize, String)>;
type Steps = BTreeMap<(String, i64), Step>;
type Paths = BTreeMap<(String, i64, i64), Count>;

fn history(h: &PHost, ids: &[String], index: &Index, live: &[i64], archived: &[i64]) -> Result<(Steps, Paths)> {
    let mut steps = Steps::new();
    let mut paths = Paths::new();
    let mut samples = 0;
    // Count each outstanding multi-instance batch once. Its oldest blocked token sets its age.
    let pending = "coalesce((select jsonb_agg(jsonb_build_array(node,n,age)) from (
        select (t->>'node')::bigint node,count(distinct coalesce(t->>'batch',t->>'id')) n,
            extract(epoch from now())-min((t->>'waiting')::bigint)/1000.0 age
        from jsonb_array_elements(state->'tokens') t
        where t->>'state' in ('task','message','timer','rule','sub','error') group by 1
    ) batches),'[]')";
    // Only fetch numeric telemetry. For pre-instrumentation archives count completed log entries.
    for (table, col, log, keys) in
        [("pp_process", "state", "log", &live), ("pp_process_archive", "summary", "history", &archived)]
    {
        let open = if col == "state" { pending } else { "'[]'::jsonb" };
        let query = format!("select id, coalesce(nullif({col}->'done','null'),(select jsonb_object_agg(node,n) from
                (select e->>0 node,count(*) n from jsonb_array_elements({col}->'{log}') e where e->>1='completed' group by 1) d),'{{}}'),
                coalesce(nullif({col}->'visits','null'),'[]'),coalesce(nullif({col}->'paths','null'),'{{}}'),{open}
                from {table} where id=any($1) and model=any($2)");
        for chunk in keys.chunks(100) {
            for r in h.c.borrow_mut().query(&query, &[&chunk, &ids])? {
                let (i, m) = &index[&r.get::<_, i64>(0)];
                let mut done: BTreeMap<i64, i64> = serde_json::from_value(r.get(1))?;
                let visits: Vec<(i64, i64, i64)> = serde_json::from_value(r.get(2))?;
                let edges: BTreeMap<i64, BTreeMap<i64, usize>> = serde_json::from_value(r.get(3))?;
                let open: Vec<(i64, usize, Option<f64>)> = serde_json::from_value(r.get(4))?;
                samples += open.len() + done.len() + visits.len() + edges.values().map(BTreeMap::len).sum::<usize>();
                if samples > 250_000 {
                    return Err(narrow());
                }
                for (node, n, age) in open {
                    let step = steps.entry((m.clone(), node)).or_default();
                    step.open.add(*i, n);
                    *done.entry(node).or_default() += n as i64;
                    if let Some(age) = age {
                        step.ages.push(age.max(0.));
                        step.aged.push(*i);
                    }
                }
                for (node, n) in done {
                    let step = steps.entry((m.clone(), node)).or_default();
                    step.runs.insert(*i);
                    step.count += n;
                    if n > 1 {
                        step.loops.push(*i);
                        step.extra += n - 1;
                    }
                }
                for (node, ms, wait) in visits {
                    steps.entry((m.clone(), node)).or_default().sample(*i, ms as f64 / 1000., wait as f64 / 1000.);
                }
                for (from, targets) in edges {
                    for (to, n) in targets {
                        paths.entry((m.clone(), from, to)).or_default().add(*i, n);
                    }
                }
                if steps.len() + paths.len() > MAX_GROUPS {
                    return Err(narrow());
                }
            }
        }
    }
    Ok((steps, paths))
}

fn assignments(h: &PHost, live: &[i64], index: &Index, steps: &mut Steps) -> Result<(Vec<J>, usize, usize)> {
    let mut people = BTreeMap::<(String, String), (Count, Count, Count)>::new();
    let mut tasks = HashSet::new();
    let mut late = 0;
    let mut fallback = BTreeMap::<(i64, i64), Vec<f64>>::new();
    let assignments = h.c.borrow_mut().query(
        "select t.id,t.process,t.node,t.status,
        t.status in ('assigned','accepted') and coalesce(t.deadline < now(),false),
        coalesce(a.kind,'user'),coalesce(a.id,t.owner,''),extract(epoch from t.completed_at-t.created_at)::float8
        from pp_task t left join pp_task_assignee a on a.task=t.id where t.process=any($1) limit 50001",
        &[&live],
    )?;
    if assignments.len() > 50000 {
        return Err(narrow());
    }
    for r in assignments {
        let (i, m) = &index[&r.get::<_, i64>(1)];
        let status: &str = r.get(3);
        let overdue: bool = r.get(4);
        let (all, open, due) = people.entry((r.get(5), r.get(6))).or_default();
        all.add(*i, 1);
        if matches!(status, "assigned" | "accepted") {
            open.add(*i, 1);
        }
        if overdue {
            due.add(*i, 1);
        }
        if people.len() > MAX_GROUPS {
            return Err(narrow());
        }
        if tasks.insert(r.get::<_, i64>(0)) {
            late += usize::from(overdue);
            if let Some(sec) = r.get::<_, Option<f64>>(7).filter(|_| status == "completed") {
                let node = r.get::<_, i64>(2);
                if !steps.get(&(m.clone(), node)).is_some_and(|s| s.timed.contains(i)) {
                    fallback.entry((r.get(1), node)).or_default().push(sec.max(0.));
                }
            }
        }
    }
    // Task creation and completion bracket the wait even in pre-instrumentation histories.
    for ((pid, node), seconds) in fallback {
        let (i, model) = index[&pid].clone();
        let step = steps.entry((model, node)).or_default();
        if step.runs.insert(i) {
            step.count += seconds.len() as i64;
            if seconds.len() > 1 {
                step.loops.push(i);
                step.extra += seconds.len() as i64 - 1;
            }
        }
        for sec in seconds {
            step.sample(i, sec, sec);
        }
    }
    let owners: Vec<_> = people
        .into_iter()
        .map(|((kind, id), (a, b, c))| {
            let name = if kind == "group" { h.reg.get(&id).filter(|g| g.kind == "group").map(|g| g.name.clone()) } else { None };
            json!({"kind":kind,"id":id,"name":name.unwrap_or(id),"all":a.value(),"open":b.value(),"overdue":c.value()})
        })
        .collect();
    Ok((owners, tasks.len(), late))
}

fn rank(models: &HashMap<String, Obj>, steps: Steps, paths: Paths) -> (Vec<J>, Vec<J>) {
    let label = |m: &String, node: i64| {
        models[m]
            .model()
            .ok()
            .and_then(|model| model.nodes.iter().find(|n| n.id == node).map(|n| n.name.clone()))
            .unwrap_or_else(|| format!("Step {node}"))
    };
    let mut ranked: Vec<_> = steps.into_iter().map(|((m,node),mut s)| json!({
        "model":m,"node":node,"name":label(&m,node),"runs":s.runs,"count":s.count,"loops":s.loops,"extra":s.extra,
        "open":s.open.value(),"age":stats(&mut s.ages),"aged":s.aged,"timed":s.timed,"duration":stats(&mut s.elapsed),"wait":stats(&mut s.waits)
    })).collect();
    let mean = |s: &J| s["duration"]["mean"].as_f64().unwrap_or(-1.);
    ranked.sort_by(|a, b| mean(b).total_cmp(&mean(a)));
    let routes: Vec<_> = paths
        .into_iter()
        .map(|((m, a, b), c)| json!({"model":m,"from":label(&m,a),"to":label(&m,b),"edge":[a,b],"taken":c.value()}))
        .collect();
    (ranked, routes)
}
