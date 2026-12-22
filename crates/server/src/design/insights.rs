//! One permission check and database snapshot for totals and their drill-downs.
//! Never use instance names, task labels, log text, or an AI prompt supplied by the browser.
use super::*;
use chrono::{Duration, NaiveDate};
use std::collections::BTreeSet;
use std::sync::Mutex;
use std::time::Instant;

// Reject duplicate work before taking a connection. Drop releases the slot on errors too.
static ACTIVE: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
struct Place(String);

impl Place {
    fn take(who: &str) -> Result<Self> {
        let key = who.to_lowercase();
        if !ACTIVE.lock().unwrap().insert(key.clone()) {
            return deny(429, "You already have a process report running. Try again when it finishes.");
        }
        Ok(Self(key))
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        ACTIVE.lock().unwrap().remove(&self.0);
    }
}

fn timeout() -> anyhow::Error {
    anyhow!(Http(503, "Process report took too long. Please narrow the range.".into()))
}

struct Deadline(Instant);
impl Deadline {
    fn remaining_ms(&self) -> Result<i32> {
        let ms = 12_000u128.saturating_sub(self.0.elapsed().as_millis());
        if ms == 0 {
            return Err(timeout());
        }
        Ok(ms as i32)
    }

    // The initial statement cap is eight seconds. Tighten it for the final
    // chunks, respecting any shorter timeout already set by the operator.
    fn before_query(&self, _h: &PHost) -> Result<()> {
        let _remaining = self.remaining_ms()?;
        #[cfg(not(target_arch = "wasm32"))]
        if _remaining < 8000 {
            _h.c.borrow_mut().query_one(
                "select set_config('statement_timeout',least(nullif(setting::int,0),$1::int)::text,true)
                from pg_settings where name='statement_timeout'",
                &[&_remaining],
            )?;
        }
        Ok(())
    }
}

// Internal offsets also distinguish inaccessible processes for deduplication.
// Only the compact offsets of processes the caller may open leave this module.
#[derive(Default)]
struct Drill(Vec<Option<usize>>);
impl Drill {
    fn refs<'a>(&self, indices: impl IntoIterator<Item = &'a usize>) -> Vec<usize> {
        indices.into_iter().filter_map(|&i| self.0[i]).collect()
    }
}

#[derive(Default)]
struct Step {
    count: i64,
    open: Count,
    ages: Vec<f64>,
    aged: Vec<usize>,
    runs: BTreeSet<usize>,
    loops: Count,
    extra: i64,
    timed: BTreeSet<usize>,
    elapsed: Vec<f64>,
    waits: Vec<f64>,
}
impl Step {
    fn sample(&mut self, i: usize, elapsed: f64, wait: f64, visible: bool) {
        if visible { self.timed.insert(i); }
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
    fn add(&mut self, i: usize, n: usize, visible: bool) {
        self.n += n;
        if visible { self.runs.insert(i); }
    }
    fn value(&self, drill: &Drill) -> J {
        json!({"count":self.n,"runs":drill.refs(&self.runs)})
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
    let _place = Place::take(&u.username)?;
    let deadline = Deadline(Instant::now());
    let mut page = tx(app, u, |h| {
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
        #[cfg(not(target_arch = "wasm32"))]
        if explain {
            let limit = app.cfg.int("ai.calls-per-user-hour") as i64;
            if crate::ai::at_limit(&mut **h.c.borrow_mut(), &u.username, limit)? {
                return deny(429, "Too many AI requests. Hourly limit reached.");
            }
        }
        report(h, &j, &deadline)
    }).map_err(|e| {
        #[cfg(not(target_arch = "wasm32"))]
        if e.downcast_ref::<postgres::Error>().and_then(|pg| pg.code()) == Some(&postgres::error::SqlState::QUERY_CANCELED) {
            return timeout();
        }
        e
    })?;
    deadline.remaining_ms()?;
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
        prompt: json!({"started":page["startedCount"],"completed":page["completedCount"],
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
const MAX_DETAILS: usize = 5000;

fn narrow() -> anyhow::Error {
    anyhow!(Http(413, "Too much history. Choose fewer models or a shorter date range.".into()))
}

fn report(h: &PHost, j: &J, deadline: &Deadline) -> Result<J> {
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

    let managed: Vec<_> = ids.iter().filter(|id| crate::proc::can_repair(h, id)).map(String::as_str).collect();
    deadline.before_query(h)?;
    // Separate index scans: completions include runs that started before the window.
    h.c.borrow_mut().execute("declare insight_runs no scroll cursor for
        select matches.*,count(*) over () from (
        select id,model,model_version,status,started_at,ended_at,false,initiator from pp_process
            where model=any($1) and started_at >= $2 and started_at < $3
        union all select id,model,model_version,status,started_at,ended_at,false,initiator from pp_process
            where model=any($1) and status='completed' and ended_at >= $2 and ended_at < $3 and started_at < $2
        union all select id,model,model_version,summary->>'status',(summary->>'startedAt')::timestamptz,ended_at,true,initiator from pp_process_archive
            where model=any($1) and (model=any($6) or lower(initiator)=lower($7)) and left(summary->>'startedAt',10) between $4 and $5
            and (summary->>'startedAt')::timestamptz >= $2 and (summary->>'startedAt')::timestamptz < $3
        union all select id,model,model_version,summary->>'status',(summary->>'startedAt')::timestamptz,ended_at,true,initiator from pp_process_archive
            where model=any($1) and (model=any($6) or lower(initiator)=lower($7)) and ended_at >= $2 and ended_at < $3 and summary->>'status'='completed'
            and coalesce((summary->>'startedAt')::timestamptz < $2,true)
        limit 50001) matches order by started_at desc nulls last, id desc", &[&ids,&lo,&hi,&(first-Duration::days(1)).to_string(),&(last+Duration::days(1)).to_string(),&managed,&h.user.username])?;
    let mut days = BTreeMap::<_, (Count, Count)>::new();
    for n in 0..=(last - first).num_days() {
        days.insert(first + Duration::days(n), Default::default());
    }
    let (mut runs, mut cycles, mut measured) = (vec![], vec![], vec![]);
    let (mut started, mut completed) = (Count::default(), Count::default());
    let mut drill = Drill::default();
    let mut details_limited = false;
    let mut totals = Totals::default();
    let now = chrono::Utc::now().timestamp_millis();
    // Keep the run index and task deduplication local to one fetch. Only numeric
    // samples, offsets and a bounded set of visible details survive each batch.
    loop {
        deadline.before_query(h)?;
        let rows = h.c.borrow_mut().query("fetch 500 from insight_runs", &[])?;
        if rows.is_empty() { break }
        if rows[0].get::<_, i64>(8) > 50_000 {
            return deny(413, "More than 50,000 matching processes. Choose fewer models or a shorter date range.");
        }
        let mut batch = Batch::default();
        for r in rows {
            let i = drill.0.len();
            let (id, m, v): (i64, String, i32) = (r.get(0), r.get(1), r.get(2));
            let status: Option<&str> = r.get(3);
            let (start, end, old): (Option<Time>, Option<Time>, bool) = (r.get(4), r.get(5), r.get(6));
            let cycle = start.zip(end).filter(|(s, e)| status == Some("completed") && s <= e).map(|(s, e)| (e - s).as_seconds_f64());
            let accessible = managed.contains(&m.as_str()) || r.get::<_, &str>(7).eq_ignore_ascii_case(&h.user.username);
            details_limited |= accessible && runs.len() == MAX_DETAILS;
            let open = accessible && runs.len() < MAX_DETAILS;
            drill.0.push(open.then_some(runs.len()));
            if open {
                runs.push(json!({"id":id.to_string(),"model":m,"version":v,"status":status,"start":start,"end":end,"archive":old,"cycle":cycle}));
            }
            if let Some(s) = start.filter(|s| (lo..hi).contains(s)) {
                days.get_mut(&s.date_naive()).unwrap().0.add(i, 1, open);
                started.add(i, 1, open);
                if old {
                    batch.archived.push(id)
                } else {
                    batch.live.push(id)
                }
                batch.index.insert(id, (i, (m, v)));
            }
            if let Some(e) = end.filter(|e| status == Some("completed") && (lo..hi).contains(e)) {
                days.get_mut(&e.date_naive()).unwrap().1.add(i, 1, open);
                completed.add(i, 1, open);
                if let Some(seconds) = cycle {
                    if open { measured.push(i) }
                    cycles.push(seconds);
                }
            }
        }
        history(h, &ids, &mut batch, deadline, &mut totals, &drill, now)?;
        deadline.before_query(h)?;
        assignments(h, &batch, &managed, &mut totals, &drill)?;
    }
    h.c.borrow_mut().batch_execute("close insight_runs")?;
    let Totals { steps, paths, trimmed, people, tasks: TaskTotals { all: tasks, late, .. }, .. } = totals;
    let owners = owners(h, people, &drill);
    let names = step_names(h, &models, &steps, &paths, deadline)?;
    let (ranked, routes) = rank(&names, steps, paths, &drill);
    let daily: Vec<_> = days.into_iter().map(|(day, (a, b))| {
        json!({"day":day,"startedCount":a.n,"completedCount":b.n,"started":drill.refs(&a.runs),"completed":drill.refs(&b.runs)})
    }).collect();
    Ok(json!({"detailsLimited":details_limited,"trimmedHistories":trimmed,"runs":runs,"startedCount":started.n,"completedCount":completed.n,
        "started":drill.refs(&started.runs),"completed":drill.refs(&completed.runs),"cycle":stats(&mut cycles),"measured":drill.refs(&measured),
        "days":daily,"steps":ranked,"paths":routes,"people":owners,"taskCount":tasks.n,"lateCount":late.n,
        "taskRuns":drill.refs(&tasks.runs),"lateRuns":drill.refs(&late.runs)}))
}

// All contributing processes, including those available only in aggregates.
type Version = (String, i32);
type Index = HashMap<i64, (usize, Version)>;
type Steps = BTreeMap<(Version, i64), Step>;
type Paths = BTreeMap<(Version, i64, i64), Count>;

type People = BTreeMap<(String, String), (Count, Count, Count)>;

#[derive(Default)]
struct Totals {
    steps: Steps,
    paths: Paths,
    trimmed: usize,
    samples: usize,
    references: usize,
    tasks: TaskTotals,
    people: People,
    assignments: usize,
}

// A completed task supplies fallback timing only for a step with no samples.
// Keep that distinction for aggregate-only runs without putting them in drill-downs.
#[derive(Default)]
struct Batch {
    index: Index,
    live: Vec<i64>,
    archived: Vec<i64>,
    done: HashSet<(usize, i64)>,
    timed: HashSet<(usize, i64)>,
}

fn history(h: &PHost, ids: &[String], batch: &mut Batch, deadline: &Deadline, totals: &mut Totals, drill: &Drill, now: i64) -> Result<()> {
    let Totals { steps, paths, trimmed, samples, references, .. } = totals;
    // Count each outstanding multi-instance batch once. Its oldest blocked token sets its age.
    let pending = "coalesce((select jsonb_agg(jsonb_build_array(node,n,age)) from (
        select (t->>'node')::bigint node,count(distinct coalesce(t->>'batch',t->>'id')) n,
            min((t->>'waiting')::bigint) age
        from jsonb_array_elements(state->'tokens') t
        where t->>'state' in ('task','message','timer','rule','sub','error') group by 1
    ) batches),'[]')";
    // Only fetch numeric telemetry. For pre-instrumentation archives count completed log entries.
    for (table, col, log, keys) in
        [("pp_process", "state", "log", &batch.live), ("pp_process_archive", "summary", "history", &batch.archived)]
    {
        let open = if col == "state" { pending } else { "'[]'::jsonb" };
        let query = format!("select id, coalesce(nullif({col}->'done','null'),(select jsonb_object_agg(node,n) from
                (select e->>0 node,count(*) n from jsonb_array_elements({col}->'{log}') e where e->>1='completed' group by 1) d),'{{}}'),
                coalesce(nullif({col}->'visits','null'),'[]'),coalesce(nullif({col}->'paths','null'),'{{}}'),{open},
                ({col}->>'visits_trimmed')::boolean from {table} where id=any($1) and model=any($2)");
        for chunk in keys.chunks(100) {
            deadline.before_query(h)?;
            for r in h.c.borrow_mut().query(&query, &[&chunk, &ids])? {
                let (i, m) = &batch.index[&r.get::<_, i64>(0)];
                let visible = drill.0[*i].is_some();
                let mut done: BTreeMap<i64, i64> = serde_json::from_value(r.get(1))?;
                let visits: Vec<(i64, i64, i64)> = serde_json::from_value(r.get(2))?;
                // Older processes have no flag. Only infer rollover for a full history
                // with more completed visits than samples, before adding open tokens.
                if r.get::<_, Option<bool>>(5).unwrap_or_else(|| {
                    visits.len() == papillon_process::engine::VISIT_LIMIT && done.values().sum::<i64>() > visits.len() as i64
                }) {
                    *trimmed += 1;
                }
                let edges: BTreeMap<i64, BTreeMap<i64, usize>> = serde_json::from_value(r.get(3))?;
                let open: Vec<(i64, usize, Option<i64>)> = serde_json::from_value(r.get(4))?;
                // Bound retained data, not counters discarded after this batch.
                *samples += open.len() + visits.len();
                if visible {
                    *references += open.len() + done.len() + visits.len() + edges.values().map(BTreeMap::len).sum::<usize>();
                }
                if *samples > 500_000 || *references > 250_000 {
                    return Err(narrow());
                }
                for (node, n, since) in open {
                    let step = steps.entry((m.clone(), node)).or_default();
                    step.open.add(*i, n, visible);
                    *done.entry(node).or_default() += n as i64;
                    if let Some(ms) = since {
                        step.ages.push(now.saturating_sub(ms).max(0) as f64 / 1000.);
                        if visible { step.aged.push(*i) }
                    }
                }
                for (node, n) in done {
                    let step = steps.entry((m.clone(), node)).or_default();
                    batch.done.insert((*i, node));
                    if visible { step.runs.insert(*i); }
                    step.count += n;
                    if n > 1 {
                        step.loops.add(*i, 1, visible);
                        step.extra += n - 1;
                    }
                }
                for (node, ms, wait) in visits {
                    batch.timed.insert((*i, node));
                    steps.entry((m.clone(), node)).or_default().sample(*i, ms as f64 / 1000., wait as f64 / 1000., visible);
                }
                for (from, targets) in edges {
                    for (to, n) in targets {
                        paths.entry((m.clone(), from, to)).or_default().add(*i, n, visible);
                    }
                }
                if steps.len() + paths.len() > MAX_GROUPS {
                    return Err(narrow());
                }
            }
        }
    }
    Ok(())
}

#[derive(Default)]
struct TaskTotals {
    seen: HashSet<(usize, i64)>,
    all: Count,
    late: Count,
}

impl TaskTotals {
    // A task may contribute several assignment rows. Its ID can recur in a different archive.
    fn first(&mut self, run: usize, task: i64, overdue: bool, visible: bool) -> bool {
        if !self.seen.insert((run, task)) {
            return false;
        }
        self.all.add(run, 1, visible);
        if overdue {
            self.late.add(run, 1, visible);
        }
        true
    }
}

fn assignments(h: &PHost, batch: &Batch, managed: &[&str], totals: &mut Totals, drill: &Drill) -> Result<()> {
    let index = &batch.index;
    let Totals { tasks, people, steps, .. } = totals;
    tasks.seen.clear();
    let mut fallback = BTreeMap::<(i64, i64), Vec<f64>>::new();
    let assignments = h.c.borrow_mut().query(
        "select t.id,t.process,t.node,t.status,
        t.status in ('assigned','accepted') and coalesce(t.deadline < now(),false),
        coalesce(a.kind,'user'),coalesce(a.id,t.owner,''),extract(epoch from t.completed_at-t.created_at)::float8
        from pp_task t left join pp_task_assignee a on a.task=t.id where t.process=any($1)
        union all select task,process,null,'closed',false,kind,id,null from pp_archive_assignment
        where process=any($2) limit 50001",
        &[&batch.live, &batch.archived],
    )?;
    totals.assignments += assignments.len();
    if totals.assignments > 50000 {
        return Err(narrow());
    }
    for r in assignments {
        let (i, m) = &index[&r.get::<_, i64>(1)];
        let visible = drill.0[*i].is_some();
        let status: &str = r.get(3);
        let overdue: bool = r.get(4);
        let kind: &str = r.get(5);
        if kind == "group" || managed.contains(&m.0.as_str()) {
            let (all, open, due) = people.entry((kind.to_owned(), r.get(6))).or_default();
            all.add(*i, 1, visible);
            if matches!(status, "assigned" | "accepted") {
                open.add(*i, 1, visible);
            }
            if overdue {
                due.add(*i, 1, visible);
            }
            if people.len() > MAX_GROUPS {
                return Err(narrow());
            }
        }
        if tasks.first(*i, r.get(0), overdue, visible) {
            if let Some(sec) = r.get::<_, Option<f64>>(7).filter(|_| status == "completed") {
                let node = r.get::<_, i64>(2);
                if !batch.timed.contains(&(*i, node)) {
                    fallback.entry((r.get(1), node)).or_default().push(sec.max(0.));
                }
            }
        }
    }
    // Task creation and completion bracket the wait even in pre-instrumentation histories.
    for ((pid, node), seconds) in fallback {
        let (i, model) = index[&pid].clone();
        let step = steps.entry((model, node)).or_default();
        let visible = drill.0[i].is_some();
        if !batch.done.contains(&(i, node)) {
            if visible { step.runs.insert(i); }
            step.count += seconds.len() as i64;
            if seconds.len() > 1 {
                step.loops.add(i, 1, visible);
                step.extra += seconds.len() as i64 - 1;
            }
        }
        for sec in seconds {
            step.sample(i, sec, sec, visible);
        }
    }
    if steps.len() + totals.paths.len() + people.len() > MAX_GROUPS {
        return Err(narrow());
    }
    Ok(())
}

fn owners(h: &PHost, people: People, drill: &Drill) -> Vec<J> {
    people
        .into_iter()
        .map(|((kind, id), (a, b, c))| {
            let name = if kind == "group" { h.reg.get(&id).filter(|g| g.kind == "group").map(|g| g.name.clone()) } else { None };
            json!({"kind":kind,"id":id,"name":name.unwrap_or(id),"all":a.value(drill),"open":b.value(drill),"overdue":c.value(drill)})
        })
        .collect()
}

type Names = BTreeMap<Version, HashMap<i64, String>>;

fn step_names(h: &PHost, models: &HashMap<String, Obj>, steps: &Steps, paths: &Paths, deadline: &Deadline) -> Result<Names> {
    // Retain only the names used by this report. A pruned version must never borrow today's labels.
    let mut names = Names::new();
    for (m, node) in steps.keys() {
        names.entry(m.clone()).or_default().insert(*node, format!("Step {node}"));
    }
    for (m, a, b) in paths.keys() {
        for node in [a, b] {
            names.entry(m.clone()).or_default().insert(*node, format!("Step {node}"));
        }
    }
    let fill = |labels: &mut HashMap<i64, String>, model: &papillon_process::Model| {
        for node in &model.nodes {
            if let Some(name) = labels.get_mut(&node.id) {
                if !node.name.trim().is_empty() {
                    name.clone_from(&node.name);
                }
            }
        }
    };
    let mut old = vec![];
    for (key, labels) in &mut names {
        let o = &models[&key.0];
        if o.version != key.1 {
            old.push(key.clone());
        } else if let Ok(model) = o.model() {
            fill(labels, &model);
        }
    }
    for chunk in old.chunks(25) {
        deadline.before_query(h)?;
        let (ids, versions): (Vec<_>, Vec<_>) = chunk.iter().cloned().unzip();
        for row in h.c.borrow_mut().query(
            "select uuid,version,xml from pp_object_version join unnest($1::text[],$2::int[]) k(uuid,version) using(uuid,version)",
            &[&ids, &versions],
        )? {
            deadline.remaining_ms()?;
            if let Ok(model) = papillon_process::parse(row.get(2)) {
                fill(names.get_mut(&(row.get(0), row.get(1))).unwrap(), &model);
            }
        }
    }
    Ok(names)
}

fn rank(names: &Names, steps: Steps, paths: Paths, drill: &Drill) -> (Vec<J>, Vec<J>) {
    let mut ranked: Vec<_> = steps.into_iter().map(|((m,node),mut s)| json!({
        "model":m.0,"version":m.1,"node":node,"name":names[&m][&node],"runs":drill.refs(&s.runs),"count":s.count,"loopCount":s.loops.n,"loops":drill.refs(&s.loops.runs),"extra":s.extra,
        "open":s.open.value(drill),"age":stats(&mut s.ages),"aged":drill.refs(&s.aged),"timed":drill.refs(&s.timed),"duration":stats(&mut s.elapsed),"wait":stats(&mut s.waits)
    })).collect();
    let mean = |s: &J| s["duration"]["mean"].as_f64().unwrap_or(-1.);
    ranked.sort_by(|a, b| mean(b).total_cmp(&mean(a)));
    let routes: Vec<_> = paths
        .into_iter()
        .map(|((m, a, b), c)| json!({"model":m.0,"version":m.1,"from":names[&m][&a],"to":names[&m][&b],"edge":[a,b],"taken":c.value(drill)}))
        .collect();
    (ranked, routes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reused_node_ids_keep_separate_names_and_drills() {
        let mut names = Names::new();
        let mut steps = Steps::new();
        let mut paths = Paths::new();
        for (i, label) in ["Review", "Approve"].into_iter().enumerate() {
            let key = ("model".to_owned(), i as i32 + 1);
            names.insert(key.clone(), HashMap::from([(1, label.into()), (2, "Done".into())]));
            steps.entry((key.clone(), 1)).or_default().runs.insert(i);
            paths.entry((key, 1, 2)).or_default().add(i, 1, true);
        }
        let (rows, edges) = rank(&names, steps, paths, &Drill(vec![Some(0), Some(1)]));
        assert_eq!(rows[0]["name"], "Review");
        assert_eq!(rows[1]["name"], "Approve");
        assert_eq!(rows[1]["runs"], json!([1]));
        assert_eq!(edges[0]["from"], "Review");
        assert_eq!(edges[1]["version"], 2);
    }

    #[test]
    fn shared_tasks_count_once_per_process_across_live_and_archived_history() {
        let mut tasks = TaskTotals::default();
        assert!(tasks.first(0, 7, true, false));
        assert!(!tasks.first(0, 7, true, false));
        assert!(tasks.first(1, 7, false, true));
        assert!(tasks.first(1, 8, false, true));
        let drill = Drill(vec![None, Some(0)]);
        assert_eq!(tasks.all.value(&drill), json!({"count":3,"runs":[0]}));
        assert_eq!(tasks.late.value(&drill), json!({"count":1,"runs":[]}));
    }

    #[test]
    fn report_slots_are_per_user_and_released_on_drop() {
        let first = Place::take("Reporter").unwrap();
        assert!(Place::take("reporter").is_err());
        let _other = Place::take("someone else").unwrap();
        drop(first);
        assert!(Place::take("reporter").is_ok());
    }

    #[test]
    fn expired_report_stops_before_another_chunk() {
        let elapsed = std::time::Duration::from_secs(12);
        let err = Deadline(Instant::now() - elapsed).remaining_ms().unwrap_err();
        let Http(status, message) = err.downcast_ref::<Http>().unwrap();
        assert_eq!(*status, 503);
        assert!(message.contains("narrow the range"));
    }
}
