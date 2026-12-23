//! Connects the expression and process engines to the platform.
use crate::auth::{self, level, Level, User};
use crate::db::Conn;
use crate::records::{self, Table};
use crate::store::{Obj, Registry};
use crate::App;
use anyhow::Result as Any;
use papillon_expr::functions::url_encode;
use papillon_expr::calendar::Calendar;
use papillon_expr::value::Fields;
use papillon_expr::{Ctx, Env, ExprError, Host, QueryResult, RuleDef, Value};
use papillon_process::{ProcHost, Started, TaskSpec};
use serde_json::{json, Value as J};
use std::cell::{Cell, RefCell};
use std::sync::Arc;
use std::rc::Rc;

mod events;

type R<T> = Result<T, ExprError>;
fn err<T>(m: impl Into<String>) -> R<T> { Err(ExprError::new(m)) }
/// Attachment bytes all unsent mail may hold.
const MAIL_WAITING: i64 = 2 << 30;
fn x(e: impl std::fmt::Display) -> ExprError { ExprError::new(e.to_string()) }


/// Names the host answers itself, which an uploaded component must not take. host_system_names_are_listed checks it.
pub const SYSTEM_NAMES: &[&str] = &[
    "a!latesthealthcheck", "torecord", "a!doesuserhaveaccess", "a!groupsbytype", "numprocessesforprocessmodelforstatus", "numtasksforprocessmodelforstatus",
    "numontimeprocessesforprocessmodel", "numoverdueprocessesforprocessmodel", "averagetasklagtimeforprocessmodel", "averagetaskworktimeforprocessmodel",
    "numontimetasksforprocessmodel", "numoverduetasksforprocessmodel", "averagetaskcompletiontimeforprocessmodel",
    "userlocale", "getprocessmodelemail", "getgroupattribute", "a!doesdocumentexist", "a!doesuserexist", "a!isuseractive", "a!documentfolderforrecordtype", "a!doesgroupexist", "a!groupmembers", "a!groupsbyname", "a!groupsforuser", "a!isusermemberofgroup", "a!urlforportal", "a!urlforrecord", "a!urlforsite", "a!urlfortask", "a!userrecordidentifier", "document", "doesgroupexist", "finddocumentsbyname", "findfoldersbyname", "folder", "documenttobase64", "encodebase64document", "getexcelsheetcount", "getexcelsheetnames", "hashdocument", "readtextfromfile", "getactiveusersby", "getdeactivatedusersby", "getdistinctusers", "getdocumentinternalidsfromfolder", "getdocumentsfromfolder", "getgroupbyname", "getgroupmembers", "getgroupnames", "getgroupsformemberuser", "getgroupsforuser", "getmembergroups", "getparentsofgroups", "getsubfoldersfromfolder", "getuserbyemail", "getusersby", "getusersingroup", "group", "isuseractive", "isusermemberofgroup", "isusernameavailablefornewaccount", "isusernametaken", "isusersystemadministrator", "readexcelcellbyname", "readexcelsheet", "readexcelsheetpaging", "supervisor", "topeople", "user", "usersearch", "xpathdocument", "xpathsnippet"];

type RenderUsers = std::collections::HashMap<String, Option<Rc<postgres::Row>>>;

pub struct PHost<'a> { pub app: &'a App, pub c: Rc<RefCell<Conn>>, pub reg: Arc<Registry>, pub current: Arc<Registry>, pub user: User, pub pid: Cell<i64>, pub portal_screen: RefCell<Option<String>>,
    /// Serving a portal visitor, including while their page first opens, before it has a screen
    pub in_portal: Cell<bool>, tx: Cell<bool>, depth: Cell<u32>, guards: RefCell<Option<Arc<records::Guards>>>, guarding: Cell<bool>, in_source: Cell<bool>, render_users: RefCell<Option<RenderUsers>>, calendar: RefCell<std::collections::HashMap<String, Arc<Calendar>>>, /// Set when this request changed data through a smart service or a record write
    pub wrote: Cell<bool>,
    /// Process and step being reopened by Back. Shared work is immediately accepted.
    pub reopening: Option<(i64, i64)>,
    /// Processes further up that wait, unsaved, for what runs now
    completing: Rc<RefCell<Vec<i64>>>,
    /// Who moves the process on, while a step runs as its designer
    pub runner: Option<User>,
    /// The upload fields on the screen whose saves are running, by target, for a!submitUploadedFiles()
    pub uploads: RefCell<Option<Vec<(Value, Vec<Value>)>>> }
pub struct Nested(Option<Rc<RefCell<Vec<i64>>>>);
impl Drop for Nested { fn drop(&mut self) { if let Some(l) = &self.0 { l.borrow_mut().pop(); } } }
impl<'a> PHost<'a> {
    pub fn new(app: &'a App, mut c: Conn, user: User) -> Any<Self> { let reg = app.store.fresh(&mut c)?; Ok(Self::connected(app, c, user, reg, false)) }
    pub fn connected(app: &'a App, c: Conn, user: User, reg: Arc<Registry>, in_transaction: bool) -> Self { Self { app, c: Rc::new(RefCell::new(c)), current: reg.clone(), reg, user, reopening: None, completing: Default::default(), runner: None, pid: Cell::new(0), portal_screen: RefCell::new(None), in_portal: Cell::new(false), tx: Cell::new(in_transaction), depth: Cell::new(0), guards: RefCell::new(None), guarding: Cell::new(false), in_source: Cell::new(false), render_users: Default::default(), calendar: Default::default(), wrote: Cell::new(false), uploads: Default::default() } }
    // Share the transaction, never cached permissions. A nested process starts
    // against the current registry even when its caller uses old data types.
    pub fn scoped(&self, reg: Arc<Registry>, user: User) -> Self {
        Self { app: self.app, c: self.c.clone(), reg, current: self.current.clone(), user,
            pid: self.pid.clone(), reopening: self.reopening, completing: self.completing.clone(), runner: None, portal_screen: self.portal_screen.clone(), in_portal: self.in_portal.clone(), tx: self.tx.clone(), depth: self.depth.clone(),
            guards: Default::default(), guarding: Cell::new(false), in_source: Cell::new(false), render_users: Default::default(), calendar: Default::default(), wrote: Cell::new(false), uploads: Default::default() }
    }
    /// What record-level security lets this person see. Administrators see every record.
    pub fn guards(&self) -> R<Arc<records::Guards>> {
        if let Some(g) = self.guards.borrow().as_ref() {
            g.process.store(self.pid.get(), std::sync::atomic::Ordering::Relaxed);
            return Ok(g.clone())
        }
        if self.guarding.get() { return err("A record-level security rule can't query records") }
        self.guarding.set(true);
        let r = self.work_out_guards();
        self.guarding.set(false);
        let g = Arc::new(r?);
        g.process.store(self.pid.get(), std::sync::atomic::Ordering::Relaxed);
        *self.guards.borrow_mut() = Some(g.clone());
        Ok(g)
    }
    fn work_out_guards(&self) -> R<records::Guards> {
        let mut out = records::Guards::new();
        if self.user.admin() { return Ok(out) }
        for o in self.reg.of("recordType") {
            let Some(m) = o.data["fieldSecurity"].as_object().filter(|m| !m.is_empty()) else { continue };
            let fields = o.data["fields"].as_array().cloned().unwrap_or_default();
            let mut hidden: std::collections::HashSet<String> = m.iter()
                .filter(|(_, g)| !g.as_array().into_iter().flatten().filter_map(|g| g.as_str()).any(|g| self.user.groups.contains(g)))
                .filter_map(|(f, _)| fields.iter().find(|x| x["uuid"].as_str() == Some(f.as_str())).and_then(|x| x["name"].as_str()).map(str::to_string)).collect();
            if hidden.is_empty() { continue }
            if Table::source_rule(&o).is_some() {
                // Source rows are looked up by column with a field-name fallback.
                // Both spellings of a hidden value are private, including aliases.
                let cols = Table::shape(&self.reg, &o)?.cols;
                let keys = |c: &records::Col| [c.column.to_lowercase(), c.name.to_lowercase()];
                let blocked: std::collections::HashSet<_> = cols.iter().filter(|c| hidden.contains(&c.name))
                    .flat_map(keys).filter(|s| !s.is_empty()).collect();
                hidden.extend(cols.iter().filter(|c| keys(c).iter().any(|k| blocked.contains(k))).map(|c| c.name.clone()));
            } else if let Ok(t) = Table::record(&self.reg, &o) { for c in t.cols.iter().filter(|c| hidden.contains(&c.name) && c.calc.is_none()) { out.hidden_columns.insert((t.name.clone(), c.column.to_lowercase())); } }
            out.hidden.insert(o.uuid.clone(), hidden);
        }
        let ctx = papillon_expr::Ctx::new(self);
        for o in self.reg.of("recordType") {
            // A relationship can reach a table without a direct query of its record type.
            // Apply object access to joined values, filters and sorts as well as row rules.
            if self.can(&o) < Level::Viewer { out.insert(o.uuid.clone(), records::Guard::Nothing); continue }
            let rules = o.data["rowSecurity"].as_array().cloned().unwrap_or_default();
            // Unknown or inactive imported policy.
            if rules.is_empty() { if o.data["recordSecurity"] == true { out.insert(o.uuid.clone(), records::Guard::Nothing); } continue }
            let mut matching = vec![];
            let mut all = false;
            for r in &rules {
                let applies = r["everyone"] == true || r["groups"].as_array().into_iter().flatten().filter_map(|g| g.as_str()).any(|g| self.user.groups.contains(g));
                if !applies { continue }
                let e = r["expr"].as_str().unwrap_or("").trim();
                if e.is_empty() { all = true; break }
                let v = ctx.run(e, &papillon_expr::Env::root()).map_err(|x| ExprError::new(format!("A record-level security rule of {} couldn't be worked out: {x}", o.name)))?;
                if v.is_empty() { return err(format!("A record-level security rule of {} gives no filter", o.name)) }
                matching.push(v);
            }
            if !all { out.insert(o.uuid.clone(), if matching.is_empty() { records::Guard::Nothing } else { records::Guard::Matching(matching) }); }
        }
        Ok(out)
    }
    pub fn begin(&self) -> Any<()> { self.c.borrow_mut().batch_execute("begin")?; self.tx.set(true); Ok(()) }
    pub fn commit(&self) -> Any<()> { self.c.borrow_mut().batch_execute("commit")?; self.tx.set(false); Ok(()) }
    /// Runs one step so that a database error undoes only that step.
    pub fn step<T>(&self, f: impl FnOnce() -> R<T>) -> R<T> {
        if !self.tx.get() { return f() }
        let n = self.depth.get() + 1;
        self.depth.set(n);
        self.c.borrow_mut().batch_execute(&format!("savepoint s{n}")).map_err(records::db)?;
        let r = f();
        self.c.borrow_mut().batch_execute(&format!("{} s{n}", if r.is_ok() { "release savepoint" } else { "rollback to savepoint" })).map_err(records::db)?;
        self.depth.set(n - 1);
        r
    }
    pub fn secret(&self, uuid: &str, key: &str) -> Option<String> {
        let r = self.c.borrow_mut().query_opt("select value, secret from pp_override where uuid=$1 and key=$2", &[&uuid, &key]).ok()??;
        match r.get::<_, Option<Vec<u8>>>(1) { Some(b) => auth::decrypt(self.app.cfg.get("secret.key"), &b).ok(), None => r.get(0) }
    }
    /// The table behind a record type, after checking this person may use it.
    pub fn record_table(&self, v: &Value) -> R<Table> {
        Ok(self.guards()?.strip(Table::record(&self.reg, &self.readable_record(v)?)?))
    }
    pub(crate) fn user_record(&self, username: &str) -> R<Option<Value>> {
        let row = self.c.borrow_mut().query_opt("select username,first_name,last_name from pp_user where active and lower(username)=lower($1)", &[&username]).map_err(records::db)?;
        Ok(row.map(|r| Value::map(["username","firstName","lastName"].iter().enumerate()
            .map(|(i,k)| (k.to_string(), Value::text(r.get::<_,String>(i)))).collect())))
    }
    pub fn readable_record(&self, v: &Value) -> R<Obj> {
        let id = if let Value::Obj(o) = v { o.id.clone() } else { v.to_text() };
        let o = self.reg.get(id.split('/').next().unwrap_or("")).filter(|o| o.kind == "recordType").ok_or_else(|| ExprError::new("Choose a record type"))?;
        if level(&self.reg, &self.user, &o) < Level::Viewer { return err(format!("You don't have permission to see {}", o.name)) }
        if o.data["recordSecurity"] == true && o.data["rowSecurity"].as_array().is_none_or(|a| a.is_empty()) && !self.user.admin() && !self.app.cfg.on("records.allow-unenforced-row-security") { return err(format!("{} has record-level security rules that Papillon can't apply yet, so only administrators can see its records", o.name)) }
        Ok(o)
    }
    // Let the source page the result. Keep field references usable by rules
    // forwarding filters and sorts to a different type or to todatasubset.
    fn rule_page(&self, t: &Table, id: &str, q: &Fields, full: Option<&Table>) -> R<QueryResult> {
        fn names(t: &Table, v: &Value) -> R<Value> {
            Ok(match v {
                Value::Obj(f) if f.kind == "recordField" => {
                    let Some((root, field)) = f.id.split_once('/') else { return err("Invalid source field") };
                    if root != t.id { return err("Choose a field on this record type") }
                    Value::text(&t.col(field)?.name)
                }
                Value::List(v) => Value::list(v.iter().map(|x| names(t, x)).collect::<R<_>>()?),
                Value::Map(m) => Value::map(m.iter().map(|(k, x)| Ok((k.clone(), names(t, x)?))).collect::<R<_>>()?),
                _ => v.clone(),
            })
        }
        // The source applies these before paging, so conditions on hidden fields leave before it runs, with the same
        // outcome as in SQL (records.rs, filter_at): they hold for every row, and a search with nothing to look in finds none
        enum Kept { Skip, All, Nothing, Some(Value) }
        struct Seen<'a> { t: &'a Table, full: &'a Table }
        impl Seen<'_> {
            /// The visible field's name, None for a hidden one. A field that isn't there at all is an error
            fn field(&self, v: &Value) -> R<Option<Value>> {
                let name = match v {
                    Value::Obj(f) if f.kind == "recordField" => f.id.split_once('/').filter(|(root, _)| *root == self.t.id).map(|(_, field)| field),
                    Value::Text(s) => Some(s.as_ref()),
                    _ => None,
                }.ok_or_else(|| ExprError::new("Choose a field on this record type"))?;
                let col = self.full.col(name)?;
                Ok(self.t.cols.iter().any(|c| c.name == col.name).then(|| Value::text(&col.name)))
            }
            fn all(items: Vec<Kept>) -> Kept {
                let (mut kept, mut some) = (vec![], false);
                for x in items { match x { Kept::Skip => (), Kept::All => some = true, Kept::Nothing => return Kept::Nothing, Kept::Some(v) => kept.push(v) } }
                if !kept.is_empty() { Kept::Some(Value::list(kept)) } else if some { Kept::All } else { Kept::Skip }
            }
            fn filter(&self, v: &Value, skip_empty: bool) -> R<Kept> {
                if v.is_null() { return Ok(Kept::Skip) }
                if let Value::List(items) = v { return Ok(Self::all(items.iter().map(|x| self.filter(x, skip_empty)).collect::<R<_>>()?)) }
                let Some(map) = v.fields() else { return err("Use a filter or sort descriptor for this source") };
                let with = |changes: Vec<(&str, Value)>| {
                    let mut out: Fields = map.iter().filter(|(k, _)| !changes.iter().any(|(c, _)| k.eq_ignore_ascii_case(c))).map(|(k, v)| (k.clone(), v.clone())).collect();
                    out.extend(changes.into_iter().filter(|(_, v)| !v.is_null()).map(|(k, v)| (k.to_string(), v)));
                    Value::map(out)
                };
                if arg(map, "#t").to_text() == "queryLogicalExpression" {
                    let search = arg(map, "#search").truthy();
                    let skip = skip_empty || arg(map, "ignoreFiltersWithEmptyValues").truthy();
                    let mut parts = vec![];
                    for key in ["filters", "logicalExpressions"] {
                        for x in arg(map, key).items() {
                            if search && x.field("field").is_some_and(|f| matches!(self.field(f), Ok(None))) { continue }
                            parts.push((key, self.filter(&x, skip)?));
                        }
                    }
                    if parts.is_empty() && search { return Ok(Kept::Nothing) }
                    let op = arg(map, "operator").to_text().to_uppercase();
                    let or = op == "OR";
                    if !matches!(op.as_str(), "OR" | "AND" | "NAND" | "") { return err(format!("Unknown logical operator {op}")) }
                    if parts.iter().all(|(_, x)| matches!(x, Kept::Skip)) { return Ok(Kept::Skip) }
                    // One of these settles the group: a condition that always holds in OR, one that never does in AND
                    let settled = parts.iter().any(|(_, x)| if or { matches!(x, Kept::All) } else { matches!(x, Kept::Nothing) });
                    let (mut filters, mut groups) = (vec![], vec![]);
                    for (key, x) in parts { if let Kept::Some(v) = x { if key == "filters" { filters.push(v) } else { groups.push(v) } } }
                    if settled || filters.is_empty() && groups.is_empty() {
                        return Ok(if (or == settled) != (op == "NAND") { Kept::All } else { Kept::Nothing })
                    }
                    let list = |v: Vec<Value>| if v.is_empty() { Value::Null } else { Value::list(v) };
                    return Ok(Kept::Some(with(vec![("filters", list(filters)), ("logicalExpressions", list(groups))])))
                }
                if map.iter().any(|(k, w)| k.eq_ignore_ascii_case("applyWhen") && !w.truthy()) { return Ok(Kept::Skip) }
                let op = arg(map, "operator").to_text().to_lowercase();
                let value = arg(map, "value");
                let blank = value.is_empty() && !matches!(op.as_str(), "is null" | "not null");
                if blank && skip_empty { return Ok(Kept::Skip) }
                let Some(name) = self.field(arg(map, "field"))? else {
                    return match op.as_str() {
                        "in" if blank && matches!(value, Value::List(_)) => Ok(Kept::Nothing),
                        "not in" if blank && matches!(value, Value::List(_)) => Ok(Kept::All),
                        _ if blank => err("The filter on this record field has no value. Use applyWhen, or “is null”"),
                        _ => Ok(Kept::All),
                    }
                };
                Ok(Kept::Some(with(vec![("field", name)])))
            }
            fn sort(&self, v: &Value) -> R<Value> {
                let mut out = vec![];
                for x in v.items().iter().filter(|x| !x.is_null()) {
                    let Some(map) = x.fields() else { return err("Use a filter or sort descriptor for this source") };
                    let Some(name) = self.field(arg(map, "field"))? else { continue };
                    out.push(Value::map(map.iter().map(|(k, v)| (k.clone(), if k.eq_ignore_ascii_case("field") { name.clone() } else { v.clone() })).collect()));
                }
                Ok(if out.is_empty() { Value::Null } else { Value::list(out) })
            }
        }
        let seen = full.map(|full| Seen { t, full });
        if self.in_source.replace(true) { return err("A record source cannot query another rule-backed source") }
        let result = (|| {
            let rule = self.reg.get(id).filter(|r| r.kind == "rule" && self.can(r) >= Level::Viewer)
                .and_then(|r| r.rule()).ok_or_else(|| ExprError::new("The expression source rule is unavailable"))?;
            let key = t.cols.iter().find(|c| c.key).ok_or_else(|| ExprError::new("The source needs a primary key"))?;
            if arg(q, "fields").field("#t").is_some_and(|v| v.to_text() == "aggregationFields") || t.cols.iter().any(|c| c.calc.is_some()) {
                return err("Rule-backed records don't support aggregations or calculated fields")
            }
            let identifier = arg(q, "identifier");
            if q.contains_key("identifier") && identifier.is_empty() { return err("Choose a record identifier") }
            let p = arg(q, "pagingInfo");
            let start = p.field("startIndex").and_then(Value::int).unwrap_or(1);
            let batch = if !identifier.is_null() { 1 } else { p.field("batchSize").and_then(Value::int).unwrap_or(50) };
            if start < 1 || batch < -1 { return err("Use a positive startIndex and a nonnegative batchSize, or -1 for all rows") }
            let limit = if batch < 0 { 10000 } else { batch.min(10000) };
            let sort = p.field("sort").cloned().unwrap_or(Value::Null);
            let sort = match &seen { Some(s) => s.sort(&sort)?, None => sort };
            let paging = Value::map([("startIndex".into(), Value::Int(start)), ("batchSize".into(), Value::Int(limit)), ("sort".into(), names(t, &sort)?)].into());
            let raw = arg(q, "filters");
            let filters = match &seen {
                None => names(t, raw)?,
                Some(s) => match s.filter(raw, false)? {
                    Kept::Some(v) => names(t, &v)?,
                    Kept::Skip | Kept::All => Value::Null,
                    Kept::Nothing => {
                        let total = if matches!(arg(q, "fetchTotalCount"), Value::Bool(false)) { -1 } else { 0 };
                        return Ok(QueryResult { columns: vec![], rows: vec![], ids: vec![], total, start, batch, sort })
                    }
                },
            };
            let accepts = |k: &str| rule.params.iter().any(|(name, _)| name.eq_ignore_ascii_case(k));
            if !filters.is_empty() && !accepts("filters") && (identifier.is_null() || !accepts("identifier")) {
                return err("The source rule needs a filters input")
            }
            if full.is_none() && !arg(q, "searchText").is_empty() && !accepts("searchText") { return err("The source rule needs a searchText input") }
            let args = rule.params.iter().map(|(k, _)| match k.to_lowercase().as_str() {
                "paginginfo" => paging.clone(), "filters" => filters.clone(),
                // A free-text search implemented by the rule may use any source column.
                "searchtext" if full.is_some() => Value::Null,
                "identifier" | "searchtext" | "fetchtotalcount" => arg(q, k).clone(),
                _ => Value::Null,
            }).collect();
            let func = Value::Func(Arc::new(papillon_expr::eval::Closure::Rule(rule.uuid.clone())));
            let result = Ctx::new(self).apply(&func, args, &Env::root())?;
            let data = result.field("data").ok_or_else(|| ExprError::new("Return a data subset with data and totalCount"))?.items();
            let skip_count = matches!(arg(q, "fetchTotalCount"), Value::Bool(false));
            let total = result.field("totalCount").and_then(Value::int).filter(|n| *n >= 0 || (skip_count && *n == -1))
                .ok_or_else(|| ExprError::new("The source needs a nonnegative totalCount"))?;
            if data.len() as i64 > limit || (total >= 0 && !data.is_empty() && total.saturating_sub(start - 1) < data.len() as i64)
                || result.field("startIndex").and_then(Value::int).is_some_and(|n| n != start) {
                return err("The source returned the wrong page size, start or count")
            }
            let (mut rows, mut ids) = (vec![], vec![]);
            let mut seen = std::collections::HashSet::new();
            for item in data {
                let mut fields = Fields::new();
                for col in &t.cols {
                    let v = (!col.column.is_empty()).then(|| item.field(&col.column)).flatten().or_else(|| item.field(&col.name)).unwrap_or(&Value::Null);
                    fields.insert(col.name.clone(), v.cast(&col.ty)?);
                }
                let k = &fields[&key.name];
                if k.is_empty() || !seen.insert(k.to_text()) { return err("Each source row needs a distinct key") }
                if !identifier.is_null() && k.to_text() != identifier.to_text() { return err("The source returned a different record") }
                ids.push(k.clone());
                rows.push(Value::Typed(Arc::from(t.id.as_str()), Arc::new(fields)));
            }
            let total = if skip_count { -1 } else { total };
            Ok(QueryResult { columns: vec![], rows, ids, total, start, batch, sort })
        })();
        self.in_source.set(false);
        result
    }
    fn entity(&self, v: &Value) -> R<Table> { let Value::Obj(o) = v else { return err("Choose a data store entity") };
        let ds = self.reg.get(o.id.split_once('@').map_or("", |x| x.1)).ok_or_else(|| ExprError::new("This data store isn't here"))?;
        if self.can(&ds) < Level::Viewer { return err(format!("You don't have permission to use {}", ds.name)) }
        // Columns that field-level security hides on a record type over the same table stay hidden here
        Ok(self.guards()?.strip(Table::entity(&self.reg, &o.id)?)) }
    pub fn can(&self, o: &Obj) -> Level { level(&self.reg, &self.user, o) }
    /// Whether the code running may use `o`: whoever runs it can see it, or, in a process, whoever last
    /// saved the model can. A designer's model can't reach another application's integrations or processes.
    pub fn may_use(&self, o: &Obj) -> R<()> {
        if self.can(o) >= Level::Viewer { return Ok(()) }
        let by = self.model_designer()?;
        let ok = match by.as_deref() { None => false, Some("system") => true, Some(b) => crate::auth::load(&mut self.c.borrow_mut(), b).map_err(|e| ExprError::new(e.to_string()))?.is_some_and(|u| level(&self.reg, &u, o) >= Level::Viewer) };
        if ok { Ok(()) } else { err(format!("You don't have permission to use {}", o.name)) }
    }
    fn model_designer(&self) -> R<Option<String>> {
        let pid = self.pid.get();
        let by: Option<String> = if pid == 0 { None } else { self.c.borrow_mut().query_opt("select w.by from pp_process p cross join lateral (select o.updated_by as by from pp_object o where o.uuid=p.model and o.version=p.model_version union all select v.by from pp_object_version v where v.uuid=p.model and v.version=p.model_version limit 1) w where p.id=$1", &[&pid]).map_err(records::db)?.map(|r| r.get(0)) };
        Ok(by)
    }

    #[cfg(target_arch = "wasm32")]
    pub fn integration(&self, o: &Obj, _: &Fields) -> R<Value> {
        self.may_use(o)?;
        // A failure the design can handle in onError, as an installed Papillon reports a system it can't reach
        let title = if o.data["type"] == "papillon.ai" { "AI is turned off" } else { "Couldn't reach the other system" };
        let map = |v: Vec<(&str, Value)>| Value::map(v.into_iter().map(|(k, v)| (k.to_string(), v)).collect());
        Ok(map(vec![("success", Value::Bool(false)), ("result", Value::Null), ("error", map(vec![("title", Value::text(title)),
            ("message", Value::text("This sample runs in your browser, so it can’t call other systems. An installed Papillon can")), ("detail", Value::Null)]))]))
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub fn integration(&self, o: &Obj, args: &Fields) -> R<Value> {
        self.may_use(o)?;
        let ctx = Ctx::new(self);
        let env = Env::root();
        for (k, v) in args { env.set("ri", k, v.clone()) }
        let ev = |j: &J| -> R<Value> { if let Some(e) = j["$expr"].as_str() { ctx.run(e, &env) } else { Ok(Value::from_json(j)) } };
        let d = &o.data;
        if d["type"] == "papillon.ai" { return self.ai_skill(o, &ctx, &env) }
        let cs = d["connectedSystem"].as_str().unwrap_or("");
        let cs_obj = self.reg.get(cs);
        let shared = cs_obj.as_ref().map(|c| c.data["shared"].clone()).unwrap_or(J::Null);
        if d["type"].as_str().is_some_and(|t| !t.is_empty() && t != "system.http") { return err(format!("Papillon only runs HTTP integrations for now; {} uses {}", o.name, d["type"])) }
        let base = self.secret(cs, "baseUrl").unwrap_or_else(|| shared["baseUrl"].as_str().unwrap_or("").into());
        let rel = ev(&d["shared"]["relativePath"])?.to_text();
        let own = ev(&d["shared"]["url"])?.to_text();
        let inherited = own.is_empty() || d["shared"]["isInheritedUrlOptionSelected"] == true;
        let url = if inherited { if rel.is_empty() { base.clone() } else { format!("{}/{}", base.trim_end_matches('/'), rel.trim_start_matches('/')) } } else { own };
        let map = |v: Vec<(&str, Value)>| Value::map(v.into_iter().map(|(k, v)| (k.to_string(), v)).collect());
        let fail = |title: &str, e: anyhow::Error| Ok(map(vec![
            ("success", Value::Bool(false)), ("result", Value::Null),
            ("connectedSystem", Value::obj("connectedSystem", if inherited { cs } else { "" })),
            ("error", map(vec![("title", Value::text(title)), ("message", Value::text(e.to_string())), ("detail", Value::Null)]))
        ]));
        if let Err(e) = crate::net::check(&url, self.app.cfg.on("integrations.allow-local")) { return fail("Invalid integration address", e) }
        let method = d["config"]["method"].as_str().unwrap_or("GET").to_string();
        let oauth = inherited && matches!(shared["authType"].as_str(), Some("OAuthClientCredentials" | "OAuthAuthorizationCode"));
        let allow = self.app.cfg.on("integrations.allow-local");
        let api_key = if inherited && !oauth { self.secret(cs, "apiKeyValue") } else { None };
        let no_redirects = oauth || api_key.is_some();
        let agent = if no_redirects { crate::net::agent_no_redirects(allow) } else { crate::net::agent(allow) };
        let mut r = agent.request(&method, &url).timeout(std::time::Duration::from_secs(d["config"]["timeout"].as_u64().unwrap_or(10).clamp(1, 60)));
        let pairs = |k: &str| d["config"][k].as_array().cloned().unwrap_or_default();
        for p in pairs("parameters") { let v = ev(&p["value"])?; if !v.is_empty() { r = r.query(p["name"].as_str().unwrap_or(""), &v.to_text()) } }
        for h in pairs("headers") { let v = ev(&h["value"])?; if !v.is_empty() { r = r.set(h["name"].as_str().unwrap_or(""), &v.to_text()) } }
        // The connected system's sign-in only ever goes to the connected system's own address
        let cs = if inherited { cs } else { "" };
        if oauth {
            if method == "TRACE" { return err("TRACE cannot carry OAuth credentials") }
            let system = cs_obj.as_ref().ok_or_else(|| ExprError::new("Missing connected system"))?;
            let token = match crate::oauth::bearer(self, system, &base, &url) {
                Ok(token) => token,
                // A database failure has aborted the transaction: the save can't go on, so don't pretend it can
                Err(e) if e.downcast_ref::<postgres::Error>().is_some() => return Err(x(e)),
                Err(e) => return fail("Couldn't get an OAuth token", e),
            };
            r = r.set("Authorization", &format!("Bearer {token}"));
        } else if let (Some(u), Some(p)) = (self.secret(cs, "username").or_else(|| shared["authDetails"]["username"].as_str().map(Into::into)), self.secret(cs, "password")) { use base64::Engine; r = r.set("Authorization", &format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(format!("{u}:{p}")))) }
        if let Some(k) = api_key {
            if method.eq_ignore_ascii_case("TRACE") { return err("TRACE cannot carry API keys") }
            let details = &shared["authDetails"];
            let name = self.secret(cs, "apiKeyName");
            let name = name.as_deref().or_else(|| details["apiKeyName"].as_str()).filter(|n| !n.is_empty()).unwrap_or("Authorization");
            if details["sendAsHeader"] == false {
                return fail("API key configuration", anyhow::anyhow!("Configure the API key as a header to keep it out of URLs"))
            }
            r = r.set(name, &k);
        }
        let multipart = d["config"]["contentType"] == "multipart/form-data";
        let body = if multipart { Value::Null } else { ev(&d["config"]["body"])? };
        if let Some(t) = d["config"]["contentType"].as_str().filter(|t| !t.is_empty()) { if r.header("Content-Type").is_none() && method != "GET" { r = r.set("Content-Type", t) } }
        let res = if matches!(method.as_str(), "GET" | "HEAD") { r.call() }
        else if multipart {
            let (content_type, data) = match crate::multipart::encode(self, &pairs("parts"), &d["config"]["body"], ev) {
                Ok(data) => data,
                Err(e) if e.is::<ExprError>() || e.downcast_ref::<postgres::Error>().is_some() => return Err(x(e)),
                Err(e) => return fail("Couldn't build the multipart request", e),
            };
            r.set("Content-Type", &content_type).send_bytes(&data)
        } else if body.is_empty() { r.call() } else { r.send_string(&if let Value::Text(t) = &body { t.to_string() } else { body.to_plain_json().to_string() }) };
        let (ok, result, error) = match res {
            Ok(r) | Err(ureq::Error::Status(_, r)) => {
                let code = r.status();
                let headers: Fields = r.headers_names().iter().map(|n| (n.clone(), Value::text(r.header(n).unwrap_or("")))).collect();
                use std::io::Read;
                let (mime, charset) = (r.content_type().to_owned(), r.charset().to_ascii_lowercase());
                let declared = r.header("content-type").is_some_and(|h| h.to_ascii_lowercase().contains("charset"));
                let mut b = vec![];
                if let Err(e) = r.into_reader().take((20 << 20) + 1).read_to_end(&mut b) {
                    return fail("Couldn't read the response", anyhow::anyhow!(without_urls(&e.to_string())))
                }
                if b.len() > 20 << 20 { return fail("Response too large", anyhow::anyhow!("Response exceeds 20 MiB")) }
                let ok = code < 400 && (!no_redirects || code < 300);
                let convert = d["config"]["automaticallyConvert"] != false;
                let parsed = if convert { serde_json::from_slice::<J>(b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&b)).ok().map(|j| Value::from_json(&j)) } else { None };
                let expects_json = |s: &str| {
                    let mime = s.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
                    mime == "application/json" || mime.ends_with("+json")
                };
                if ok && convert && parsed.is_none() && method != "HEAD" && !matches!(code, 204 | 205)
                    && !b.is_empty() && expects_json(&mime) {
                    return fail("Invalid response", anyhow::anyhow!("HTTP {code}: expected JSON"))
                }
                let t = response_text(&b, if declared { &charset } else { "" });
                (ok, map(vec![("statusCode", Value::Int(code as i64)), ("headers", Value::map(headers)), ("body", parsed.unwrap_or_else(|| Value::text(t)))]), if ok { Value::Null } else { map(vec![("title", Value::text("The other system returned an error")), ("message", Value::text(format!("HTTP {code}"))), ("detail", Value::Null)]) })
            }
            Err(e) => (false, Value::Null, map(vec![("title", Value::text("Couldn't reach the other system")), ("message", Value::text(without_urls(&e.to_string()))), ("detail", Value::Null)])),
        };
        Ok(map(vec![("success", Value::Bool(ok)), ("result", result), ("error", error), ("connectedSystem", Value::obj("connectedSystem", cs))]))
    }

    /// An AI skill: its instructions and prompt, with the rule inputs filled in, go to the AI service an
    /// administrator set up. The answer is only ever data: nothing in it is run as an expression.
    #[cfg(not(target_arch = "wasm32"))]
    fn ai_skill(&self, o: &Obj, ctx: &Ctx, env: &Env) -> R<Value> {
        let d = &o.data;
        let ev = |j: &J| -> R<String> { Ok(if let Some(e) = j["$expr"].as_str() { ctx.run(e, env)?.to_text() } else { Value::from_json(j).to_text() }) };
        let cfg = &self.app.cfg;
        let map = |v: Vec<(&str, Value)>| Value::map(v.into_iter().map(|(k, v)| (k.to_string(), v)).collect());
        let fail = |title: &str, m: String| Ok(map(vec![("success", Value::Bool(false)), ("result", Value::Null), ("error", map(vec![("title", Value::text(title)), ("message", Value::text(m)), ("detail", Value::Null)]))]));
        if !crate::ai::enabled(cfg) { return fail("AI is turned off", "An administrator can set it up with the ai.* settings".into()) }
        let fields = d["config"]["fields"].as_array().into_iter().flatten().filter(|f| !f["name"].as_str().unwrap_or("").trim().is_empty()).map(|f| Ok((f["name"].as_str().unwrap_or("").trim().to_string(), ev(&f["value"])?))).collect::<R<Vec<_>>>()?;
        // Documents the person (or the process's account) may download, read as the model can take them
        let given = &d["config"]["documents"];
        let wanted = match given["$expr"].as_str() { Some(e) if !e.trim().is_empty() => ctx.run(e, env)?, Some(_) => Value::Null, None => Value::from_json(given) };
        // Each document once, and the limits checked on stored sizes before anything is read
        let mut ids: Vec<String> = vec![];
        for v in wanted.items() { let id = v.to_text(); if !v.is_null() && !id.is_empty() && !ids.contains(&id) { ids.push(id) } if ids.len() > 20 { return fail("Too many documents", "An AI request can send at most 20 documents at once".into()) } }
        let (mut docs, mut total, allowed) = (vec![], 0i64, (cfg.int("ai.max-document-mb") as i64) << 20);
        for id in ids {
            if !crate::http::can_download(self, &id).unwrap_or(false) { return fail("Can't read a document", format!("{} can't open document {id}", self.user.username)) }
            let size: Option<i64> = self.c.borrow_mut().query_opt("select size::int8 from pp_document where id=$1", &[&id]).map_err(records::db)?.map(|r| r.get(0));
            total += size.unwrap_or(0);
            if total > allowed { return fail("The documents are too large", format!("The documents add up to more than ai.max-document-mb allows ({} MiB)", allowed >> 20)) }
            let row = self.c.borrow_mut().query_opt("select name,ext,bytes,object_key,size from pp_document where id=$1 and size <= 16777216", &[&id]).map_err(records::db)?;
            let Some(row) = row else { return fail("Can't read a document", format!("Document {id} is over 16 MiB")) };
            let bytes = crate::documents::read(&cfg, &row, 2).map_err(x)?;
            match crate::ai::Doc::new(&row.get::<_, String>(0), &row.get::<_, String>(1).to_ascii_lowercase(), bytes) { Ok(doc) => docs.push(doc), Err(e) => return fail("Can't read a document", e.to_string()) }
        }
        let ask = crate::ai::Ask { system: ev(&d["config"]["instructions"])?, prompt: ev(&d["config"]["prompt"])?, fields, max_tokens: d["config"]["maxTokens"].as_u64().unwrap_or(4096).clamp(1, 128_000) as u32, docs };
        let r = match crate::ai::metered(self.app, &self.user.username, &o.name, &ask) { Ok(r) => r, Err((title, detail)) => return fail(title, detail) };
        match r {
            Ok(a) => Ok(map(vec![("success", Value::Bool(true)), ("result", map(vec![
                ("text", Value::text(a.text)),
                ("data", a.data.map_or(Value::Null, |m| Value::from_json(&J::Object(m)))),
                ("model", Value::text(a.model)), ("inputTokens", Value::Int(a.input_tokens as i64)), ("outputTokens", Value::Int(a.output_tokens as i64))])), ("error", Value::Null)])),
            Err(e) => fail("The AI service couldn't answer", e.to_string()),
        }
    }

    /// Imported Write Records nodes bind event values by field UUID. Insert
    /// through the normal writer inside the node's savepoint, after key allocation.
    fn capture_events(&self, a: &Fields, updated: &Value) -> R<()> {
        for row in updated.items() {
            let Value::Typed(id, _) = &row else { return err("Event capture needs a typed record") };
            let parent = self.reg.get(id).ok_or_else(|| x("Missing event source"))?;
            let link = parent.data["eventRelationship"].as_str().unwrap_or("");
            let rel = crate::store::list(&parent.data["relationships"], "uuid", link)
                .ok_or_else(|| x("Configure the event relationship before capturing events"))?;
            let key = crate::store::list(&parent.data["fields"], "uuid", rel["from"].as_str().unwrap_or(""))
                .filter(|f| f["key"] == true).ok_or_else(|| x("Connect events to the primary key"))?;
            let value = row.field(key["name"].as_str().unwrap_or("")).filter(|v| !v.is_null()).ok_or_else(|| x("Missing key after write"))?;
            let table = self.record_table(&Value::obj("recordType", rel["target"].as_str().unwrap_or("")))?;
            let foreign = table.cols.iter().find(|c| !c.key && rel["to"] == c.uuid).ok_or_else(|| x("Choose an event foreign key"))?;
            let mut inputs = Fields::new();
            for (name, input) in a {
                let name = name.to_ascii_lowercase();
                let Some((role, suffix)) = name.split_once("_uuid_") else { continue };
                let uuid = suffix.replace('_', "-");
                if !matches!(role, "eventtype" | "timestamp" | "automationtype" | "user" | "comment") { continue }
                let col = table.cols.iter().find(|c| !c.key && c.calc.is_none() && c.uuid == uuid && c.uuid != foreign.uuid)
                    .ok_or_else(|| x("An event field no longer matches the event record type"))?;
                inputs.insert(col.name.clone(), input.clone());
            }
            for mut event in events::rows(inputs)? {
                event.insert(foreign.name.clone(), value.clone());
                self.insert_rows(&table, &Value::Typed(table.id.clone().into(), Arc::new(event)))?;
            }
        }
        Ok(())
    }
    fn write(&self, records: &Value, rt: Option<&Value>) -> R<Value> { self.wrote.set(true);
        let mut out = vec![];
        for r in records.flattened()? {
            let t = match (&r, rt) { (_, Some(t)) if !t.is_null() => self.record_table(t)?, (Value::Typed(id, _), _) => self.record_table(&Value::obj("recordType", &**id))?, _ => return err("Papillon can't tell which record type to write to. Build records with recordType!Name(...)") };
            out.extend(self.store_rows(&t, &r)?);
        }
        Ok(Value::list(out))
    }
    fn delete(&self, records: &Value) -> R<i64> { self.wrote.set(true); let mut n = 0; for r in records.flattened()? { let Value::Typed(id, _) = &r else { return err("Pass the records to delete, not only their ids") }; let t = self.record_table(&Value::obj("recordType", &**id))?; n += records::delete(&mut **self.c.borrow_mut(), &self.reg, &t, &r, &self.user.username)? } Ok(n) }
    /// Someone's address from the directory. One that can't be used is skipped, so it doesn't stop mail to everyone else.
    fn mailbox_of(&self, user: &str) -> Option<String> {
        let kept = self.email_of(user)?;
        // Directories also hold Name <address>
        let bare = kept.trim().strip_suffix('>').and_then(|s| s.rsplit_once('<')).map_or(kept.as_str(), |(_, a)| a);
        match mailbox(bare) {
            Ok(a) => Some(a.to_string()),
            Err(_) => { self.app.log.warn(&format!("{user} has an email address that can't be used, so mail to them is skipped")); None }
        }
    }
    fn addresses(&self, to: &Value) -> R<Vec<String>> {
        let mut a = vec![];
        for p in to.flattened()? {
            match &p {
                Value::Obj(o) if o.kind == "group" => for u in self.members(&o.id)? { a.extend(self.mailbox_of(&u)) },
                Value::Obj(o) => a.extend(self.mailbox_of(&o.id)),
                v => {
                    let t = v.to_text();
                    if t.contains(['\r','\n']) { return err("An email address can't contain a line break") }
                    if t.contains('@') { a.push(mailbox(&t)?.to_string()) } else { a.extend(self.mailbox_of(&t)) }
                }
            }
        }
        a.sort(); a.dedup();
        Ok(a)
    }
    fn email(&self, to: &Value, subject: &Value, body: &Value, html: bool, options: &Fields) -> R<()> {
        let mut seen = std::collections::HashSet::new();
        let mut resolve = |v: &Value| -> R<String> {
            let mut addresses = self.addresses(v)?;
            addresses.retain(|a| seen.insert(a.to_lowercase()));
            Ok(addresses.join(", "))
        };
        let recipients = resolve(to)?;
        let cc = resolve(arg(options, "Cc"))?;
        let bcc = resolve(arg(options, "Bcc"))?;
        if seen.is_empty() { return err("This email has no recipients with an email address") }
        if seen.len() > 500 { return err(format!("This email has {} recipients; send to at most 500 at once", seen.len())) }
        let reply = arg(options, "ReplyTo");
        let replies = self.addresses(reply)?;
        if !reply.is_empty() && replies.is_empty() { return err("Reply-To needs an email address") }

        // Capture the authorized version now. A retry must never pick up a later upload.
        let mut attachments = vec![];
        let mut remaining = 16_i64 << 20;
        for doc in arg(options, "Attachments").items() {
            let id = oid(&doc);
            if !crate::http::can_download(self, &id).map_err(x)? { return err("You can't open this attachment") }
            let row = self.c.borrow_mut().query_opt("select name,ext,bytes,object_key,size from pp_document where id=$1 and size <= $2", &[&id,&remaining]).map_err(records::db)?
                .ok_or_else(|| x("Choose existing attachments totaling at most 16 MiB"))?;
            let mut name: String = row.get(0);
            let ext: &str = row.get(1);
            if !ext.is_empty() { name.push('.'); name.push_str(ext); }
            let bytes = crate::documents::read(&self.app.cfg, &row, 2).map_err(x)?;
            remaining -= bytes.len() as i64;
            attachments.push((name,bytes));
        }
        if !attachments.is_empty() {
            // Copies wait in the database until sent. A process sending in a loop while mail is down mustn't fill it
            let waiting: i64 = self.c.borrow_mut().query_one("select coalesce(sum(octet_length(a.bytes)),0)::bigint from pp_mail_attachment a join pp_outbox o on o.id=a.mail where o.status in ('queued','held')", &[]).map_err(records::db)?.get(0);
            if waiting + (16 << 20) - remaining > MAIL_WAITING { return err("Too many attachments are waiting to be sent. Try again once mail goes out") }
        }
        let id = self.enqueue(&recipients, &cc, &bcc, &subject.to_text(), &body.to_text(), html, &replies.join(", "), !attachments.is_empty())?;
        for (i,(name,bytes)) in attachments.iter().enumerate() {
            self.c.borrow_mut().execute("insert into pp_mail_attachment(mail,position,name,bytes) values ($1,$2,$3,$4)", &[&id,&(i as i32),name,bytes]).map_err(records::db)?;
        }
        Ok(())
    }
    pub(crate) fn queue_mail(&self, recipients: &str, cc: &str, bcc: &str, subject: &str, body: &str, html: bool) -> R<()> {
        self.enqueue(recipients,cc,bcc,subject,body,html,"",false).map(|_| ())
    }
    fn enqueue(&self, recipients: &str, cc: &str, bcc: &str, subject: &str, body: &str, html: bool, reply: &str, files: bool) -> R<i64> {
        if [recipients,cc,bcc,reply].iter().any(|a| a.contains(['\r','\n'])) { return err("An email address can't contain a line break") }
        // A node from before attachments and Reply-To would send the mail without them, so it must not know this kind
        let kind = if files || !reply.is_empty() { "email-full" } else { "email" };
        let mut c = self.c.borrow_mut();
        let id: i64 = c.query_one("insert into pp_outbox(recipients,subject,body,html,cc,bcc,reply_to) values ($1,$2,$3,$4,$5,$6,$7) returning id", &[&recipients, &subject.replace(['\r', '\n'], " "), &body, &html, &cc, &bcc, &reply]).map_err(records::db)?.get(0);
        c.execute("insert into pp_job(kind,payload,run_at) values ($2,$1,now())", &[&json!({ "id": id }), &kind]).map_err(records::db)?;
        Ok(id)
    }
    /// Writes rows, then works out the custom record fields of every record type kept in that table.
    fn store_rows(&self, t: &Table, v: &Value) -> R<Vec<Value>> {
        let g = self.guards()?;
        let w = records::write(&mut **self.c.borrow_mut(), &self.reg, t, v, &self.user.username, 0, &g)?;
        self.refresh_related(t, &w, 0)?;
        self.refresh_rows(t, w)
    }
    /// The related rows a save wrote along with `rows`, the furthest first.
    fn refresh_related(&self, t: &Table, rows: &[Value], depth: usize) -> R<()> {
        let Some(rt) = t.rt.as_ref().filter(|_| depth < 5) else { return Ok(()) };
        for name in rt.data["relationships"].as_array().into_iter().flatten().filter(|r| r["type"].as_str().unwrap_or("").starts_with("ONE")).filter_map(|r| r["name"].as_str()) {
            let kids: Vec<Value> = rows.iter().filter_map(|r| r.fields()?.get(name)).flat_map(Value::items).filter(|k| matches!(k, Value::Typed(..))).collect();
            let Some(Value::Typed(id, _)) = kids.first() else { continue };
            // Saving doesn't ask whether the person may see the related records, so neither does this
            let Some(to) = self.reg.get(id).and_then(|o| Table::record(&self.reg, &o).ok()) else { continue };
            self.refresh_related(&to, &kids, depth + 1)?;
            self.refresh_rows(&to, kids)?;
        }
        Ok(())
    }
    pub(crate) fn insert_rows(&self, t: &Table, v: &Value) -> R<Vec<Value>> {
        self.insert_sheet(t, v, None)
    }
    pub(crate) fn insert_sheet(&self, t: &Table, v: &Value, sheet: Option<&records::Sheet>) -> R<Vec<Value>> {
        self.wrote.set(true);
        let g = self.guards()?;
        let w = records::insert_sheet(&mut **self.c.borrow_mut(), &self.reg, t, v, &self.user.username, &g, sheet)?;
        self.refresh_rows(t, w)
    }
    fn refresh_rows(&self, t: &Table, w: Vec<Value>) -> R<Vec<Value>> {
        let Some(key) = t.cols.iter().find(|c| c.key) else { return Ok(w) };
        for rt in self.calculated(&t.name) {
            for row in &w { if let Some(id) = row.fields().and_then(|f| f.iter().find(|(k, _)| k.eq_ignore_ascii_case(&key.name)).map(|x| x.1.clone())) { self.recalc(&rt, Some(&id), None, 1)?; } }
        }
        Ok(w)
    }
    /// Record types with custom fields whose records are kept in `table`.
    pub fn calculated(&self, table: &str) -> Vec<Table> {
        self.reg.of("recordType").iter().filter_map(|o| Table::record(&self.reg, o).ok()).filter(|r| r.name == table && r.cols.iter().any(|c| c.calc.is_some() && !c.measured())).collect()
    }
    /// Works out custom fields for one record, or for up to `limit` records when `id` is None.
    /// Works out and stores the custom fields of one row, or of the next `limit` after a key. Returns the last key seen.
    pub fn recalc(&self, rt: &Table, id: Option<&Value>, after: Option<&Value>, limit: i64) -> R<Option<Value>> {
        let rows = records::calc_rows(&mut **self.c.borrow_mut(), rt, id, after, limit)?;
        let ctx = papillon_expr::Ctx::new(self);
        let key = rt.cols.iter().find(|c| c.key).map(|c| c.name.clone()).unwrap_or_default();
        for mut f in rows.iter().cloned() {
            let Some(k) = f.get(&key).cloned() else { continue };
            let mut vals = vec![];
            // In field order, so a custom field can use one before it
            for c in rt.cols.iter().filter(|c| c.calc.is_some() && !c.measured()) {
                let env = papillon_expr::Env::root();
                let rec = Value::Typed(std::sync::Arc::from(rt.id.as_str()), std::sync::Arc::new(f.clone()));
                env.set("rv", "record", rec);
                let v = ctx.run(c.calc.as_deref().unwrap_or(""), &env).map_err(|e| ExprError::new(format!("The custom field {} couldn't be worked out: {e}", c.name)))?;
                let v = v.cast(&c.ty).unwrap_or(v);
                f.insert(c.name.clone(), v.clone());
                vals.push((c, v));
            }
            records::set_calc(&mut **self.c.borrow_mut(), rt, &k, &vals)?;
        }
        Ok(rows.last().and_then(|f| f.get(&key).cloned()))
    }
    fn page_url(&self, domain: &str, page: &Value) -> R<String> {
        let key = oid(page);
        let (id, stub) = key.split_once('/').ok_or_else(|| ExprError::new("Choose a page reference"))?;
        let o = self.reg.get(id).filter(|o| o.kind == domain && self.can(o) >= Level::Viewer && (domain != "portal" || o.data["published"] == true))
            .ok_or_else(|| ExprError::new("Page unavailable"))?;
        fn contains(pages: &J, stub: &str) -> bool {
            pages.as_array().into_iter().flatten().any(|p| if p["group"] == true { contains(&p["children"], stub) } else { p["url"] == stub })
        }
        if !contains(&o.data["pages"], stub) { return err("Page unavailable") }
        let route = if domain == "site" { "sites" } else { "portal" };
        let sep = if domain == "site" { "/page/" } else { "/" };
        let base = self.app.cfg.get("server.url");
        Ok(format!("{}/suite/{route}/{}{sep}{}", base.trim_end_matches('/'), url_encode(o.data["urlStub"].as_str().unwrap_or("")), url_encode(stub)))
    }

    /// A user context includes shared assignments the selected people could see.
    /// A group context selects assignments to the group, never its members' private work.
    fn task_context(&self, a: &Fields, processes: bool) -> R<(Vec<String>, Vec<String>)> {
        let ids = |key: &str| arg(a, key).items().iter().map(oid).collect::<Vec<_>>();
        let users = ids("contextUsers");
        let groups = ids("contextGroups");
        if users.is_empty() && groups.is_empty() {
            return Ok((vec![self.user.username.clone()], self.user.groups.iter().cloned().collect()))
        }
        if processes { return err("contextUsers and contextGroups require a task report") }

        // A group's queue is shared work: a supervisor sees it only when they're in the group themselves
        let mine: Vec<String> = self.user.groups.iter().cloned().collect();
        // Resolve every requested person and group before reading any tasks.
        // Use the current supervisor, nested groups and profile rules. A mixed
        // request fails as a whole if even one target is outside the team.
        let row = self.c.borrow_mut().query_one("with recursive
            requested(name) as (select distinct lower(n) from unnest($1::text[]) n),
            people(name,selected) as (
                select lower(username), lower(username) in (select name from requested)
                from pp_user where active and (case when $3 then lower(username) in (select name from requested)
                    else supervisor=$4 and username<>$4 end)),
            membership(grp,selected) as (
                select m.grp,p.selected from pp_members m join people p on not m.is_group and lower(m.member)=p.name
                union select m.grp,g.selected from pp_group_member m join membership g on m.is_group and m.member=g.grp)
            select not exists (select name from requested except select name from people),
                not exists (select unnest($2::text[]) except select uuid from pp_object where kind='group'
                    and not deleted and ($3 or (uuid in (select grp from membership) and uuid = any($5)))),
                array(select unnest($2::text[]) union select grp from membership where selected)",
            &[&users, &groups, &self.user.admin(), &self.user.username, &mine]).map_err(records::db)?;
        if !row.get::<_, bool>(0) || !row.get::<_, bool>(1) {
            return err("Choose active direct reports, or groups you and they both belong to. Only administrators can report on other teams")
        }
        Ok((users, row.get(2)))
    }

    /// One row per visible task or process, with the report columns as c0, c1 and so on.
    fn process_report(&self, a: &Fields, export: bool) -> R<QueryResult> {
        let rid = match arg(a, "report") { Value::Obj(o) => o.id.clone(), v => v.to_text() };
        let mine = matches!(rid.as_str(), "My Tasks" | "SYSTEM_REPORT_ACTIVE_TASKS");
        let saved;
        let report = if mine {
            // Virtual report, available even in a new database. Never expand
            // the audience via admin or supervisor context overrides.
            static TASKS: std::sync::OnceLock<J> = std::sync::OnceLock::new();
            TASKS.get_or_init(|| json!({"sortColumn":"2","ascending":false,"columns":[
                {"id":0,"expr":"tp!name","label":"Name","field":"c0","drilldownField":"dp0","configuredFormatting":"NORMAL_TEXT","configuredDrilldown":"TASK_DETAILS"},
                {"id":3,"expr":"pp!name","label":"Process","field":"c3","drilldownField":"dp3","configuredFormatting":"NORMAL_TEXT","configuredDrilldown":"PROCESS_DASHBOARD"},
                {"id":5,"expr":"tp!status","label":"Status","field":"c5","drilldownField":"dp5","configuredFormatting":"TASK_STATUS","configuredDrilldown":"PROCESS_DETAILS"},
                {"id":8,"expr":"tp!assignees","label":"Assigned To","field":"c8","configuredFormatting":"NORMAL_TEXT"},
                {"id":2,"expr":"tp!starttime","label":"Received On","field":"c2","configuredFormatting":"DATE_TIME"},
                {"id":4,"expr":"tp!priority"}, {"id":7,"expr":"tp!deadline"}
            ]}))
        } else {
            saved = self.reg.get(&rid).filter(|o| o.kind == "processReport").ok_or_else(|| ExprError::new("Choose a process report"))?;
            if level(&self.reg, &self.user, &saved) < Level::Viewer { return err(format!("You don't have permission to see {}", saved.name)) }
            &saved.data
        };
        let open = report["openOnly"] != false;
        let models: Vec<String> = arg(a, "contextProcessModels").items().iter().map(|m| match m { Value::Obj(x) => x.id.clone(), v => v.to_text() }).filter(|m| !m.is_empty()).collect();
        let ids = arg(a, "contextProcessIds").items().iter().map(|v| {
            v.to_text().parse::<i64>().ok().filter(|id| *id > 0)
                .ok_or_else(|| ExprError::new("Choose positive integer process IDs"))
        }).collect::<R<Vec<_>>>()?;
        let processes = report["processes"] == true;
        let (users, groups) = if mine { self.task_context(&Fields::new(), false)? } else { self.task_context(a, processes)? };
        let cols: Vec<(i64, String)> = report["columns"].as_array().into_iter().flatten().map(|c| (c["id"].as_i64().unwrap_or(0), c["expr"].as_str().unwrap_or("").to_string())).collect();
        // Parse once for the page, even when sorting a large queue.
        let expressions: Vec<_> = cols.iter().map(|(id,e)| {
            (format!("c{id}"), papillon_expr::parse(&e.replace("task_status()", "tp!status")).ok())
        }).collect();
        let ctx = papillon_expr::Ctx::new(self);
        let at = |t: chrono::DateTime<chrono::Utc>| Value::DateTime(t.naive_utc());
        let q = arg(a, "query").clone();
        let aggregates = q.field("aggregation").filter(|v| !v.is_empty())
            .map(|v| report_columns(v,"aggregationColumns",&cols)).transpose()?;
        let selection = q.field("selection").filter(|v| !v.is_empty())
            .map(|v| report_columns(v,"columns",&cols)).transpose()?;
        if aggregates.is_some() && selection.is_some() { return err("Choose either report selection or aggregation") }
        let p = q.field("pagingInfo").cloned().unwrap_or(Value::Null);
        let sort = p.field("sort").map(|s| s.items()).unwrap_or_default();
        let sort = if sort.is_empty() && aggregates.is_none() { report["sortColumn"].as_str().filter(|c| !c.is_empty()).map(|c| vec![Value::map([("field".to_string(), Value::text(format!("c{c}"))), ("ascending".to_string(), Value::Bool(report["ascending"] != false))].into_iter().collect())]).unwrap_or_default() } else { sort };
        let start = p.field("startIndex").and_then(|v| v.int()).unwrap_or(1).max(1);
        let batch = p.field("batchSize").and_then(|v| v.int()).unwrap_or(25);
        let bound = |key: &str, end: bool| -> R<Option<chrono::DateTime<chrono::Utc>>> {
            let Some(s) = report["dates"][key].as_str().filter(|s| !s.is_empty()) else { return Ok(None) };
            let day = s.parse::<chrono::NaiveDate>().map_err(x)?;
            let day = if end { day.succ_opt().ok_or_else(|| ExprError::new("Invalid end date"))? } else { day };
            Ok(Some(day.and_hms_opt(0, 0, 0).unwrap().and_utc()))
        };
        let (sf, st) = (bound("startedFrom", false)?, bound("startedTo", true)?);
        let (cf, ct) = (bound("completedFrom", false)?, bound("completedTo", true)?);
        // Walk by descending ID. Keep just the requested prefix of the global
        // sort between chunks, but count every row passing both sets of filters.
        let prefix = if batch < 0 { usize::MAX } else { (start - 1).saturating_add(batch) as usize };
        let mut before: Option<i64> = None;
        let mut total = 0;
        let mut data = vec![];
        // A report reads at most this many rows, so one request can't walk a whole history
        let mut scanned = 0usize;
        loop {
            let rows = if processes {
                self.c.borrow_mut().query("select p.id,p.name,p.initiator,p.started_at,p.model,p.pvs,p.status,p.ended_at
                    from pp_process p where ($1 or lower(initiator)=lower($2))
                    and ($3 or status in ('active','paused')) and (cardinality($4::text[]) = 0 or model = any($4))
                    and (cardinality($10::bigint[]) = 0 or p.id = any($10))
                    and ($5::bigint is null or p.id < $5)
                    and ($6::timestamptz is null or p.started_at >= $6) and ($7::timestamptz is null or p.started_at < $7)
                    and ($8::timestamptz is null or p.ended_at >= $8) and ($9::timestamptz is null or p.ended_at < $9)
                    order by p.id desc limit 512", &[&self.user.admin(), &self.user.username, &!open, &models, &before, &sf, &st, &cf, &ct, &ids])
            } else {
                self.c.borrow_mut().query("with targets as (select lower(n) as name from unnest($1::text[]) n)
                select p.id,p.name,p.initiator,p.started_at,p.model,case when $11 then '{}'::jsonb else p.pvs end,p.status,p.ended_at,
                t.id,t.name,t.status,t.created_at,t.deadline,t.owner,t.completed_at,
                (select coalesce(array_agg(x.kind||':'||x.id), '{}') from pp_task_assignee x where x.task=t.id),t.priority
                from pp_task t join pp_process p on p.id=t.process
                where ($3 or t.status in ('assigned','accepted')) and (cardinality($4::text[]) = 0 or p.model = any($4))
                and ((not $11 and lower(t.owner) in (select name from targets)) or exists (select 1 from pp_task_assignee x where x.task=t.id
                    and ((x.kind='user' and lower(x.id) in (select name from targets)) or (x.kind='group' and x.id=any($2)))))
                    and (cardinality($10::bigint[]) = 0 or p.id = any($10))
                    and ($5::bigint is null or t.id < $5)
                    and ($6::timestamptz is null or t.created_at >= $6) and ($7::timestamptz is null or t.created_at < $7)
                    and ($8::timestamptz is null or t.completed_at >= $8) and ($9::timestamptz is null or t.completed_at < $9)
                    order by t.id desc limit 512", &[&users, &groups, &!open, &models, &before, &sf, &st, &cf, &ct, &ids, &mine])
            }.map_err(records::db)?;
            scanned += rows.len();
            let more = report_more(scanned, rows.len())?;
            before = rows.last().map(|last| last.get(if processes { 0 } else { 8 }));
            let mut chunk = Vec::with_capacity(rows.len());
            for r in &rows {
                let env = papillon_expr::Env::root();
                if !processes {
                    let status = match r.get::<_, String>(10).as_str() { "accepted" => 1, "completed" => 2, "cancelled" => 3, _ => 0 };
                    let people: Vec<Value> = r.get::<_, Vec<String>>(15).iter().filter_map(|x| x.split_once(':')).map(|(k, i)| Value::obj(k, i)).collect();
                    let owner = r.get::<_, Option<String>>(13).map_or(Value::Null, |u| Value::obj("user", u));
                    for (k, v) in [("id", Value::Int(r.get(8))), ("name", Value::text(r.get::<_, String>(9))), ("status", Value::Int(status)), ("starttime", at(r.get(11))), ("deadline", r.get::<_, Option<chrono::DateTime<chrono::Utc>>>(12).map_or(Value::Null, at)), ("owner", owner), ("assignees", Value::list(people)), ("completedtime", r.get::<_, Option<chrono::DateTime<chrono::Utc>>>(14).map_or(Value::Null, at)), ("priority", Value::Int(r.get::<_, i32>(16).into()))] { env.set("tp", k, v); }
                }
                for (k, v) in [("id", Value::Int(r.get(0))), ("name", Value::text(r.get::<_, String>(1))), ("initiator", Value::obj("user", r.get::<_, String>(2))), ("starttime", at(r.get(3))), ("pm", Value::obj("processModel", r.get::<_, String>(4))), ("status", Value::text(r.get::<_, String>(6))), ("endtime", r.get::<_, Option<chrono::DateTime<chrono::Utc>>>(7).map_or(Value::Null, at))] { env.set("pp", k, v); }
                if let Some(m) = r.get::<_, serde_json::Value>(5).as_object() { for (k, v) in m { env.set("pv", k, Value::from_json(v)); } }
                let mut f = Fields::new();
                for (key, expr) in &expressions {
                    let value = expr.as_ref().and_then(|e| ctx.eval(e, &env).ok()).unwrap_or(Value::Null);
                    f.insert(key.clone(),value);
                }
                if mine {
                    f.insert("dp0".into(), Value::Int(r.get(8)));
                    for key in ["dp3", "dp5"] { f.insert(key.into(), Value::Int(r.get(0))); }
                }
                chunk.push((r.get::<_, i64>(if processes { 0 } else { 8 }), f));
            }
            // Saved filters are literal values. Compare numeric columns numerically.
            for filter in report["filters"].as_array().into_iter().flatten() {
                let col = filter["field"].as_str().unwrap_or("");
                let v = filter["value"].as_str().unwrap_or("");
                let test = Value::from_json(filter);
                chunk.retain(|(_, f)| match f.get(col) {
                    Some(Value::Int(_) | Value::Dec(_) | Value::Interval(_)) if !matches!(filter["operator"].as_str(), Some("is null" | "not null" | "includes" | "starts with")) => {
                        let Ok(n) = serde_json::from_str::<J>(v) else { return false };
                        if !n.is_number() { return false }
                        let mut typed = filter.clone();
                        typed["value"] = n;
                        report_filter(f, &Value::from_json(&typed))
                    }
                    _ => report_filter(f, &test),
                });
            }
            // Filters, sorting and paging from the query, on the columns
            for k in ["logicalExpression", "filter", "filters"] { if let Some(x) = q.field(k).filter(|x| !x.is_empty()) { chunk.retain(|(_, f)| report_filter(f, x)); } }
            total += chunk.len() as i64;
            data.extend(chunk);
            // Avoid repeatedly sorting a large page or an unpaged result.
            if let Some(columns) = &aggregates {
                if more { continue }
                data = report_groups(data, columns)?;
                total = data.len() as i64;
            }
            if more && data.len() < prefix.saturating_mul(2) { continue }
            for s_ in sort.iter().rev() {
                let (fld, up) = (s_.field("field").map(|v| v.to_text()).unwrap_or_default(), s_.field("ascending").is_some_and(|v| v.truthy()));
                let fld = if let Some(columns) = &aggregates {
                    columns.iter().find(|c| c.alias.eq_ignore_ascii_case(&fld)).or_else(|| columns.iter().find(|c| c.field.eq_ignore_ascii_case(&fld)))
                        .ok_or_else(|| x("Sort by a selected report column"))?.alias.clone()
                } else if let Some(column) = selection.iter().flatten().find(|c| c.alias.eq_ignore_ascii_case(&fld)) {
                    column.field.clone()
                } else { fld };
                data.sort_by(|x, y| { let o = papillon_expr::value::order(x.1.get(&fld).unwrap_or(&Value::Null), y.1.get(&fld).unwrap_or(&Value::Null)); if up { o } else { o.reverse() } });
            }
            data.truncate(prefix);
            if !more { break }
        }
        let page: Vec<(i64, Fields)> = data.into_iter().skip((start - 1) as usize).take(if batch < 0 { usize::MAX } else { batch as usize }).collect();
        let ids = if aggregates.is_some() { vec![] } else { page.iter().map(|x| Value::Int(x.0)).collect() };
        let rows = page.into_iter().map(|(_,row)| match &selection {
            Some(columns) => Value::map(columns.iter().map(|c| (c.alias.clone(),row[&c.field].clone())).collect()),
            None => Value::map(row),
        }).collect();
        let columns = if export && !mine {
            report["columns"].as_array().into_iter().flatten().filter(|c| c["show"] != false).map(|c| {
                let field = format!("c{}", c["id"]);
                let label = c["name"].as_str().filter(|s| !s.is_empty()).unwrap_or(&field);
                Value::from_json(&json!({"field":field,"label":label}))
            }).collect()
        } else if mine && selection.is_none() && aggregates.is_none() {
            report["columns"].as_array().unwrap().iter().filter(|c| c["field"].is_string()).map(|c| {
                let mut config = c.clone();
                let fields = config.as_object_mut().unwrap();
                fields.entry("configuredDrilldown").or_insert(J::Null);
                fields.entry("drilldownField").or_insert(J::Null);
                fields.remove("expr");
                fields.remove("id");
                Value::from_json(&config)
            }).collect()
        } else { vec![] };
        Ok(QueryResult { columns, ids, rows, total, start, batch, sort: Value::list(sort) })
    }
    fn export_report(&self, name: &str, a: &Fields) -> R<Value> {
        check_inputs(name, a, &["report", "filters", "context", "documentName", "saveInFolder", "includeHeader"])?;
        let folder = oid(arg(a, "saveInFolder"));
        self.can_add_to(&folder, true)?;
        let mut args = Fields::new();
        args.insert("report".into(), arg(a, "report").clone());
        let context = arg(a, "context");
        for item in context.items() {
            let key = match &item {
                Value::Int(_) => "contextProcessIds",
                Value::Obj(o) if o.kind == "processModel" => "contextProcessModels",
                Value::Obj(o) if o.kind == "user" => "contextUsers",
                Value::Obj(o) if o.kind == "group" => "contextGroups",
                _ => return err("Use process IDs, process models, users or groups for context"),
            };
            if args.len() > 1 && !args.contains_key(key) { return err("Choose one kind of report context") }
            if matches!(key, "contextUsers" | "contextGroups") && matches!(oid(arg(a,"report")).as_str(), "My Tasks" | "SYSTEM_REPORT_ACTIVE_TASKS") {
                return err("My Tasks only shows your own assignments")
            }
            args.entry(key.into()).or_insert_with(|| context.clone());
        }
        let max: i64 = self.app.cfg.effective(&mut self.c.borrow_mut(), "export.max-rows").map_err(x)?.parse().map_err(x)?;
        args.insert("query".into(), Value::map([
            ("filters".into(), arg(a,"filters").clone()),
            ("pagingInfo".into(), one("batchSize", Value::Int(max))),
        ].into()));
        let result = self.process_report(&args, true)?;
        if result.total > max { return err(format!("This export exceeds export.max-rows ({max}). Filter it first")) }
        let xlsx = name.ends_with("excel");
        let header = arg(a, "includeHeader");
        let body = report_sheet(&result.columns, &result.rows, header.is_null() || header.truthy(), xlsx).map_err(x)?;
        let bytes = if xlsx { crate::excel::grid(body, &crate::ui::marking(self).map_err(x)?).map_err(x)? } else { body.into_bytes() };
        let doc = crate::office::save(self, if xlsx { "xlsx" } else { "csv" }, &arg(a,"documentName").to_text(), Some(&folder), &bytes).map_err(x)?;
        Ok(one("newDocument", doc))
    }
    pub(crate) fn task_assignee(&self, a: &Value) -> (String, String) {
        match a { Value::Obj(o) => (o.kind.clone(), o.id.clone()), v => { let s = v.to_text(); (if self.reg.get(&s).is_some_and(|o| o.kind == "group") { "group" } else { "user" }.into(), s) } }
    }
    /// Resolve the actual assignment, including nested groups. A person may be
    /// listed several ways. Keep other recipients' addresses out of each email.
    pub fn assignment_mail(&self, task: i64, name: &str) -> R<()> {
        if self.app.cfg.effective(&mut self.c.borrow_mut(), "tasks.email").map_err(x)? != "true" { return Ok(()) }
        let people = self.c.borrow_mut().query("with recursive assignees(is_group,id) as (
            select a.kind='group',a.id from pp_task_assignee a join pp_task t on t.id=a.task where t.id=$1 and t.notify
            union select m.is_group,m.member from pp_members m join assignees a on a.is_group and a.id=m.grp)
            select email from pp_user u where active and task_email and trim(email)<>'' and exists
            (select 1 from assignees a where not a.is_group and lower(a.id)=lower(u.username))", &[&task]).map_err(records::db)?;
        let body = task_body(self.app.cfg.get("server.url"), task, "You have a new task.");
        for person in people { self.queue_mail(person.get(0), "", "", &format!("New task: {name}"), &body, false)?; }
        Ok(())
    }
    /// Emails people about a task, with a link when a public address is set. Nobody with an address is not an error: there's no one to tell.
    fn task_mail(&self, task: i64, to: &[Value], subject: &str, text: &str) -> R<()> {
        let body = task_body(self.app.cfg.get("server.url"), task, text);
        match self.email(&Value::list(to.to_vec()), &Value::text(subject), &Value::text(body), false, &Fields::new()) { Err(e) if e.to_string().contains("no recipients") => Ok(()), r => r }
    }
    fn email_of(&self, u: &str) -> Option<String> { self.c.borrow_mut().query_opt("select email from pp_user where lower(username)=lower($1) and active and email <> ''", &[&u]).ok()?.map(|r| r.get(0)) }
    // Cache profile reads only while drawing a single tree. A save or
    // second render in this request must see new profile values.
    pub fn rendering<T>(&self, f: impl FnOnce() -> T) -> T {
        let previous = self.render_users.replace(Some(Default::default()));
        let result = f();
        self.render_users.replace(previous);
        result
    }
    fn model_statistic(&self, name: &str, model: &str, option: Value, children: Value) -> R<Value> {
        // Being allowed to start a process or see one's own instance isn't model-wide access.
        if !self.reg.get(model).is_some_and(|o| o.kind == "processModel") || !crate::proc::can_repair(self, model) {
            return err("Choose a process model whose instances you can administer")
        }
        let by_status = name.ends_with("forstatus");
        let include = if by_status { children.truthy() } else { option.truthy() };
        let allowed: Vec<String> = if include {
            self.reg.all().filter(|o| o.kind == "processModel" && crate::proc::can_repair(self, &o.uuid)).map(|o| o.uuid.clone()).collect()
        } else { vec![] };
        let instances = "with recursive instances(id,status) as (
            select id,status from pp_process where model=$1
            union select p.id,p.status from pp_process p join instances i on p.parent=i.id where p.model=any($2)
        )";
        if matches!(name, "numontimeprocessesforprocessmodel" | "numoverdueprocessesforprocessmodel") {
            // Each instance pins a model version. Read its own deadline, never today's replacement.
            let sql = format!("{instances}
                select v.model,v.model_version,coalesce(o.xml,h.xml) from
                (select distinct model,model_version from pp_process join instances using(id)) v
                left join pp_object o on o.uuid=v.model and o.version=v.model_version
                left join pp_object_version h on h.uuid=v.model and h.version=v.model_version");
            let mut deadlines = vec![];
            for row in self.c.borrow_mut().query(&sql, &[&model,&allowed]).map_err(records::db)? {
                let Some(xml) = row.get::<_,Option<&str>>(2) else { continue };
                if let Some(mut deadline) = fixed_deadline(xml).map_err(x)? {
                    deadline["model"] = json!(row.get::<_,String>(0));
                    deadline["version"] = json!(row.get::<_,i32>(1));
                    deadlines.push(deadline);
                }
            }
            if deadlines.is_empty() { return Ok(Value::Int(0)) }
            let sql = format!("{instances}
                select count(*) from pp_process p join instances i on p.id=i.id
                join jsonb_to_recordset($3::jsonb) d(model text,version int,seconds float8,at timestamptz)
                on d.model=p.model and d.version=p.model_version
                where i.status in ('active','paused','completed')
                and (coalesce(p.ended_at,now()) > coalesce(d.at,p.started_at + d.seconds * interval '1 second')) = $4");
            let late = name.starts_with("numoverdue");
            let count = self.c.borrow_mut().query_one(&sql, &[&model,&allowed,&J::Array(deadlines),&late]).map_err(records::db)?;
            return Ok(Value::Int(count.get(0)))
        }
        let mut status = option.to_text();
        let query = match name {
            "numprocessesforprocessmodelforstatus" => {
                if status == "problem" { status = "paused".into() }
                if !matches!(status.as_str(), "active" | "paused" | "completed" | "cancelled") { return err("Unknown process status") }
                "select count(*) from instances where status=$3"
            }
            "numtasksforprocessmodelforstatus" => {
                if !matches!(status.as_str(), "assigned" | "accepted" | "cancelled" | "completed" | "paused" | "problem") { return err("Unknown task status") }
                "select count(*) from pp_task where process in (select id from instances) and status=$3"
            }
            "numontimetasksforprocessmodel" => "select count(*) from pp_task where process in (select id from instances)
                and status in ('assigned','accepted','completed') and (deadline is null or coalesce(completed_at,now()) <= deadline)",
            "numoverduetasksforprocessmodel" => "select count(*) from pp_task where process in (select id from instances)
                and status in ('assigned','accepted','completed') and coalesce(completed_at,now()) > deadline",
            "averagetasklagtimeforprocessmodel" | "averagetaskworktimeforprocessmodel" => {
                let span = if name.starts_with("averagetasklag") { "accepted - created_at" } else { "coalesce(completed_at,now()) - accepted" };
                let sql = format!("{instances}, first_accept as (
                    select target,min(at) accepted from pp_audit where action='task-accept' group by target
                ) select avg(extract(epoch from {span})/86400)::float8 from pp_task t
                    join first_accept a on a.target=t.id::text where t.process in (select id from instances)
                    and t.status in ('accepted','completed') and accepted between created_at and coalesce(completed_at,now())");
                let row = self.c.borrow_mut().query_one(&sql, &[&model,&allowed]).map_err(records::db)?;
                return Ok(row.get::<_, Option<f64>>(0).map_or(Value::Null, Value::Dec))
            }
            _ => "select avg(extract(epoch from coalesce(completed_at,now()) - created_at)/86400)::float8 from pp_task
                where process in (select id from instances) and status in ('assigned','accepted','completed')",
        };
        let sql = format!("{instances} {query}");
        let mut params: Vec<&(dyn postgres::types::ToSql + Sync)> = vec![&model, &allowed];
        if by_status { params.push(&status) }
        let row = self.c.borrow_mut().query_one(&sql, &params).map_err(records::db)?;
        Ok(if name.starts_with("average") { row.get::<_, Option<f64>>(0).map_or(Value::Null, Value::Dec) } else { Value::Int(row.get(0)) })
    }

    fn group_members(&self, grp: &str, direct: bool, kind: &str, page: Value) -> R<Value> {
        let start = page.field("startIndex").and_then(Value::int).unwrap_or(1);
        let batch = page.field("batchSize").and_then(Value::int).unwrap_or(-1);
        if start < 1 || batch < -1 || batch == 0 { return err("Use a positive start index and batch size, or -1 for all members") }
        let sort = page.field("sort").cloned().unwrap_or(Value::Null);
        let mut keys = vec![];
        for item in sort.items() {
            let field = item.field("field").map(Value::to_text).unwrap_or_default().to_lowercase();
            if !matches!(field.as_str(), "username" | "name" | "type") {
                return err("Sort group members by username, name or type")
            }
            if !keys.iter().any(|(k, _)| k == &field) {
                keys.push((field, item.field("ascending").is_none_or(Value::truthy)));
            }
        }
        let members = if direct {
            "select member, is_group from pp_members where grp=$1"
        } else {
            "with recursive s(id, is_group) as (select $1::text, true union select m.member, m.is_group from pp_members m join s on m.grp=s.id and s.is_group) select id as member, is_group from s where id <> $1"
        };
        // Only the display-name sort needs profiles. Missing or blank
        // names fall back to the identifier without dropping members.
        let names = keys.iter().any(|(k, _)| k == "name");
        let sql = if names {
            format!("select m.member, m.is_group, coalesce(nullif(trim(u.first_name || ' ' || u.last_name),''), m.member)
                from ({members}) m left join pp_user u on not m.is_group and lower(u.username)=lower(m.member)")
        } else { members.to_owned() };
        let rows = self.c.borrow_mut().query(&sql, &[&grp]).map_err(records::db)?;
        struct Member { group: bool, id: String, lower: String, name: String }
        let mut out = vec![];
        for row in rows {
            let group: bool = row.get(1);
            let include = match kind { "GROUP" => group, "ALL" => true, _ => !group };
            if !include { continue }
            let member: String = row.get(0);
            let label = if !names { String::new() } else if group {
                self.reg.get(&member).map(|o| o.name.to_lowercase()).unwrap_or_else(|| member.to_lowercase())
            } else { row.get::<_,String>(2).to_lowercase() };
            out.push(Member { group, lower: member.to_lowercase(), id: member, name: label });
        }
        // Default order breaks ties after all requested fields.
        out.sort_by(|a,b| (a.group,&a.lower,&a.id).cmp(&(b.group,&b.lower,&b.id)));
        out.dedup_by(|a,b| a.group == b.group && a.id.eq_ignore_ascii_case(&b.id));
        for (field, asc) in keys.iter().rev() {
            out.sort_by(|a,b| {
                let order = match field.as_str() {
                    "type" => b.group.cmp(&a.group), // GROUP before USER
                    "name" => a.name.cmp(&b.name),
                    // Groups have no username and tie after the users.
                    _ if a.group || b.group => a.group.cmp(&b.group),
                    _ => a.lower.cmp(&b.lower),
                };
                if *asc { order } else { order.reverse() }
            });
        }
        let total = out.len() as i64;
        let rows = out.into_iter().skip((start-1) as usize).take(if batch == -1 { usize::MAX } else { batch as usize })
            .map(|m| Value::obj(if m.group { "group" } else { "user" }, &m.id)).collect();
        if page.is_null() { return Ok(Value::list(rows)) }
        Ok(papillon_expr::eval::subset(QueryResult { columns: vec![], rows, start, batch, total, ids: vec![], sort }))
    }

    fn groups_by_type(&self, ty: &str, page: Value) -> R<Value> {
        let Some(kind) = self.reg.get(ty).filter(|o| o.kind == "groupType") else { return err("Choose a group type") };
        let start = page.field("startIndex").and_then(Value::int).unwrap_or(1);
        let batch = page.field("batchSize").and_then(Value::int).unwrap_or(1000);
        if start < 1 || !(0..=10000).contains(&batch) { return err("Choose a positive start and a batch size from 0 to 10000") }
        let mut groups: Vec<_> = self.reg.all().filter(|o| o.kind == "group" && o.data["groupType"] == kind.uuid).collect();
        let sort = page.field("sort").cloned().unwrap_or(Value::Null);
        let mut keys = vec![];
        for key in sort.items() {
            let field = key.field("field").map(Value::to_text).unwrap_or_default().to_lowercase();
            if !matches!(field.as_str(), "groupname" | "id" | "description") { return err("Sort groups by groupName, id or description") }
            if !keys.iter().any(|(name, _)| name == &field) {
                keys.push((field, key.field("ascending").is_none_or(Value::truthy)));
            }
        }
        groups.sort_by_cached_key(|o| (o.name.to_lowercase(), &o.uuid));
        for (field, asc) in keys.iter().rev() {
            let key = |o: &&Obj| match field.as_str() {
                "groupname" => o.name.to_lowercase(), "id" => o.uuid.clone(), _ => o.description.to_lowercase(),
            };
            if *asc { groups.sort_by_cached_key(key) }
            else { groups.sort_by_cached_key(|o| std::cmp::Reverse(key(o))) }
        }
        let total = groups.len() as i64;
        let rows = groups.into_iter().skip((start-1) as usize).take(batch as usize).map(|o| Value::obj("group",&o.uuid)).collect();
        Ok(papillon_expr::eval::subset(QueryResult { columns: vec![], rows, start, batch, total, ids: vec![], sort }))
    }

    fn profile(&self, username: &str) -> R<Option<Rc<postgres::Row>>> {
        if let Some(row) = self.render_users.borrow().as_ref().and_then(|cache| cache.get(username)) {
            return Ok(row.clone())
        }
        let row = self.c.borrow_mut().query_opt("select username,first_name,last_name,email,active,department,coalesce(nullif(zone,''), (select value #>> '{}' from pp_setting where key='time.zone'), 'GMT'),locale from pp_user where lower(username)=lower($1)", &[&username]).map_err(records::db)?.map(Rc::new);
        if let Some(cache) = self.render_users.borrow_mut().as_mut() {
            if cache.len() < 1024 { cache.insert(username.into(), row.clone()); }
        }
        Ok(row)
    }
    // Walk upward once, including dynamic profile groups. Read current
    // membership so a save following a group edit sees the change.
    fn groups_for(&self, user: &str) -> R<std::collections::HashSet<String>> {
        Ok(self.c.borrow_mut().query("with recursive g(id) as (
            select grp from pp_group_member where not is_group and lower(member)=lower($1)
            union select pp_rule_groups(username,department,supervisor) from pp_user where active and lower(username)=lower($1)
            union select m.grp from pp_group_member m join g on m.member=g.id where m.is_group
        ) select id from g", &[&user]).map_err(records::db)?.iter().map(|r| r.get(0)).collect())
    }
    pub fn members(&self, g: &str) -> R<Vec<String>> { Ok(self.c.borrow_mut().query("with recursive s(id) as (select $1::text union select m.member from pp_members m join s on m.grp=s.id where m.is_group) select distinct m.member from pp_members m join s on m.grp=s.id where not m.is_group order by 1", &[&g]).map_err(records::db)?.iter().map(|r| r.get(0)).collect()) }
    // Rules supplying the target stay live even for administrator-saved models.
    // Check the actual account at execution and hold its role through the write.
    fn editable_account_if_present(&self, name: &str) -> R<Option<(String,String)>> {
        let Some(row) = self.c.borrow_mut().query_opt("select username,role from pp_user where lower(username)=lower($1) for update", &[&name])
            .map_err(records::db)? else { return Ok(None) };
        let role: String = row.get(1);
        if role == "admin" { return err("Processes can't change administrator accounts") }
        Ok(Some((row.get(0),role)))
    }
    fn editable_account(&self, name: &str) -> R<(String,String)> {
        self.editable_account_if_present(name)?.ok_or_else(|| ExprError::new("Choose an existing user"))
    }
    /// Account and group changes made by a process step go to the audit chain, as an administrator's do.
    fn audit_account(&self, action: &str, target: &str, detail: &str) -> R<()> {
        crate::store::audit(&mut **self.c.borrow_mut(), &self.user.username, action, target, &format!("{detail}{}by a process", if detail.is_empty() { "" } else { ", " })).map_err(x)?;
        self.app.log.audit(&self.user.username, "", action, &if detail.is_empty() { target.to_string() } else { format!("{target} {detail}") });
        Ok(())
    }
    fn set_group_attributes(&self, id: &str, changes: &Fields) -> Any<()> {
        let mut c = self.c.borrow_mut();
        // Use the current XML under the object writer lock, including earlier steps in this transaction.
        c.execute("select pg_advisory_xact_lock(7271002)", &[])?;
        let row = c.query_opt("select g.path,g.xml,g.version,t.data->'attributes'
            from pp_object g join pp_object t on t.uuid=g.data->>'groupType'
            where g.uuid=$1 and g.kind='group' and not g.deleted and t.kind='groupType' and not t.deleted", &[&id])?
            .ok_or_else(|| x("Choose a group with a group type"))?;
        // JSONB reorders keys. Take the original attribute order from the group XML.
        let mut group = papillon_package::parse_object(row.get(0),row.get(1))?;
        let definitions: J = row.get(3);
        let defined = definitions.as_array().ok_or_else(|| x("This group type has no attributes"))?;
        merge_attributes(&mut group.data["attributes"], defined, changes)?;
        // Values left from attributes the group type no longer has would be refused
        if let Some(kept) = group.data["attributes"].as_object_mut() {
            kept.retain(|k, _| defined.iter().any(|a| a["name"].as_str().is_some_and(|n| n.eq_ignore_ascii_case(k))));
        }
        let xml = papillon_package::edit::group(row.get(1), &json!({"attributes":group.data["attributes"]}), defined)?;
        crate::store::save_xml(&mut **c, row.get(0), &xml, &self.user.username, Some(row.get(2)))?;
        Ok(())
    }
    /// Remembers that `outer` waits while another process runs, until the result is dropped.
    pub fn nested(&self, outer: i64) -> Nested {
        if outer != 0 { self.completing.borrow_mut().push(outer) }
        Nested((outer != 0).then(|| self.completing.clone()))
    }
    // Resuming or cancelling a synchronous relative can overwrite the running
    // engine's unsaved tokens. Also protect callers suspended in Complete Task.
    fn other_process(&self, target: i64) -> R<()> {
        let mut running = self.completing.borrow().clone();
        if self.pid.get() != 0 { running.push(self.pid.get()) }
        if running.is_empty() { return Ok(()) }
        if running.contains(&target) { return err("Choose a different process") }
        if self.c.borrow_mut().query_opt("with recursive ancestors as (
            select id,parent,id=$1 as destination from pp_process where id=$1 or id=any($2)
            union select p.id,p.parent,a.destination from pp_process p join ancestors a on p.id=a.parent
        ) select 1 from ancestors where parent is null
            group by id having count(*)>1 limit 1", &[&target,&running]).map_err(records::db)?.is_some() {
            return err("Choose a different process outside the running process tree")
        }
        Ok(())
    }
    fn update_constant(&self, a: &Fields) -> R<()> {
        self.admin_only("update constants")?;
        check_inputs("updateConstant", a, &["constant", "newValue"])?;
        let id = oid(arg(a, "constant"));
        let mut c = self.c.borrow_mut();
        c.execute("select pg_advisory_xact_lock(7271002)", &[]).map_err(records::db)?;
        let row = c.query_opt("select path,xml,version from pp_object where uuid=$1 and kind='constant' and not deleted", &[&id])
            .map_err(records::db)?.ok_or_else(|| x("Choose an existing constant by UUID"))?;
        let o = papillon_package::parse_object(row.get(0), row.get(1)).map_err(x)?;
        if o.data["environmentSpecific"] != true { return err("Choose an environment-specific constant") }
        let ty = papillon_package::object::split_type(o.data["type"].as_str().unwrap_or(""));
        let value = arg(a, "newValue");
        let stored = match (ty.1.as_str(), value) {
            ("string", Value::Text(t)) if !t.is_empty() => t.to_string(),
            ("int", Value::Int(n)) => n.to_string(),
            ("boolean", Value::Bool(b)) => b.to_string(),
            _ => return err("Use one matching nonempty Text, Integer or Boolean value"),
        };
        if ty.0 != "http://www.w3.org/2001/XMLSchema" { return err("Choose a simple constant type") }
        let change = papillon_package::object::Change { value: Some(vec![stored]), ..Default::default() };
        let xml = papillon_package::object::apply(&o, &change).map_err(x)?;
        if xml != o.xml {
            let (saved, _) = crate::store::save_xml(&mut **c, row.get(0), &xml, &self.user.username, Some(row.get(2))).map_err(x)?;
            if saved.data["value"] != value.to_json() { return err("The constant couldn't store that value") }
            crate::store::audit(&mut **c, &self.user.username, "constant-update", &id, "Process step").map_err(x)?;
        }
        Ok(())
    }
    fn change_group(&self, name: &str, a: &Fields) -> R<Value> {
        self.admin_only("change groups")?;
        let allowed: &[&str] = match name {
            "editgroup" => &["group", "name", "description"],
            "addadminstogroup" => &["group", "newAdministrators"],
            "removegroupadmins" => &["group", "administratorsToRemove"],
            _ => &["group"],
        };
        check_inputs(name, a, allowed)?;
        let id = oid(arg(a, "group"));
        // A previous step can have created or edited this group in the same transaction.
        let mut c = self.c.borrow_mut();
        c.execute("select pg_advisory_xact_lock(7271002)", &[]).map_err(records::db)?;
        let row = c.query_opt("select path,xml,version from pp_object where uuid=$1 and kind='group'
            and not deleted and xml<>'' and data->>'system' is distinct from 'true'", &[&id]).map_err(records::db)?
            .ok_or_else(|| x("Choose an existing application group"))?;
        let xml: &str = row.get(1);
        let changed = match name {
            "deletegroup" => {
                if c.query_opt("select 1 where exists(select from pp_object where not deleted and uuid<>$1
                    and kind<>'application' and position($1 in xml)>0)
                    or exists(select from pp_idp where config->>'authGroup'=$1 or config->>'apiGroup'=$1
                        or (config->'managedGroups') ? $1)
                    or exists(select from pp_task_assignee a join pp_task t on t.id=a.task
                        where a.kind='group' and a.id=$1 and t.status in ('assigned','accepted'))
                    or exists(select from pp_task where $1=any(return_groups) and status in ('assigned','accepted'))",
                    &[&id]).map_err(records::db)?.is_some() { return err("This group is still in use") }
                for sql in [
                    "insert into pp_object_version(uuid,version,name,xml,by) select uuid,version,name,xml,updated_by from pp_object where uuid=$1 on conflict do nothing",
                    "update pp_object set deleted=true, rev=nextval('pp_rev'), version=version+1 where uuid=$1",
                    "delete from pp_member where uuid=$1",
                    "delete from pp_group_member where grp=$1 or (is_group and member=$1)",
                    "delete from pp_group_rules where grp=$1",
                ] { c.execute(sql, &[&id]).map_err(records::db)?; }
                drop(c);
                self.audit_account("group-delete", &id, "")?;
                return Ok(Value::Null)
            }
            "editgroup" => {
                let group = papillon_package::parse_object(row.get(0), xml).map_err(x)?;
                let mut change = papillon_package::object::Change::default();
                if !arg(a, "name").is_null() {
                    let title = arg(a, "name").to_text().trim().to_string();
                    if title.is_empty() || c.query_opt("select 1 from pp_object where kind='group' and not deleted and uuid<>$1 and lower(name)=lower($2)", &[&id,&title]).map_err(records::db)?.is_some() {
                        return err("Choose a nonempty, unused group name")
                    }
                    change.name = Some(title);
                }
                if !arg(a, "description").is_null() { change.description = Some(arg(a, "description").to_text()) }
                if change.name.is_none() && change.description.is_none() { return err("Set name or description") }
                papillon_package::object::apply(&group, &change).map_err(x)?
            }
            _ => {
                let remove = name == "removegroupadmins";
                let mut changes = vec![];
                for principal in arg(a, allowed[1]).items() {
                    let key = oid(&principal);
                    let group = matches!(principal, Value::Obj(ref o) if o.kind == "group");
                    let key = if group {
                        if !remove && (key == id || c.query_opt("select 1 from pp_object where uuid=$1 and kind='group' and not deleted", &[&key]).map_err(records::db)?.is_none()) {
                            return err("Choose a different existing group")
                        }
                        key
                    } else if remove { key } else {
                        c.query_opt("select username from pp_user where lower(username)=lower($1) and active", &[&key]).map_err(records::db)?
                            .ok_or_else(|| x("Choose an active user"))?.get(0)
                    };
                    changes.push((group, key));
                }
                if changes.is_empty() { return err(format!("Set {}", allowed[1])) }
                group_admins(xml, &changes, remove).map_err(x)?
            }
        };
        if changed != xml {
            crate::store::save_xml(&mut **c, row.get(0), &changed, &self.user.username, Some(row.get(2))).map_err(x)?;
            drop(c);
            self.audit_account("group-change", &id, name)?;
        }
        Ok(Value::Null)
    }
    fn group_edit(&self, g: &Value, who: &Value, remove: bool) -> R<()> {
        let id = if let Value::Obj(o) = g { o.id.clone() } else { g.to_text() };
        let o = self.reg.get(&id).filter(|o| o.kind == "group").ok_or_else(|| ExprError::new("That group isn't here"))?;
        let members = who.items();
        let nested = |w: &Value| matches!(w, Value::Obj(o) if o.kind == "group");
        if !remove && members.iter().any(nested) { crate::store::lock_groups(&mut **self.c.borrow_mut()).map_err(x)?; }
        for w in &members {
            if nested(w) {
                // Nesting changes inherited access only. Sign-in groups and
                // account changes use direct user memberships. Check the DB
                // because the process may just have created the subgroup.
                if !remove && self.c.borrow_mut().query_opt("with recursive sub(id) as (
                    select uuid from pp_object where uuid=$1 and kind='group' and not deleted
                    union select m.member from pp_group_member m join sub on sub.id=m.grp where m.is_group)
                    select 1 where exists(select 1 from sub) and not exists(select 1 from sub where id=$2)",
                    &[&oid(w), &o.uuid]).map_err(records::db)?.is_none() {
                    return err("Choose an existing group that does not contain the target group")
                }
            } else if remove {
                // Imported memberships can outlive (or predate) the account.
                self.editable_account_if_present(&oid(w))?;
            } else {
                self.editable_account(&oid(w))?;
            }
        }
        for w in members {
            let (m, is_group) = if let Value::Obj(o) = &w { (o.id.clone(), o.kind == "group") } else { (w.to_text(), false) };
            let sql = if remove {
                "delete from pp_group_member where grp=$1 and lower(member)=lower($2) and is_group=$3"
            } else {
                "insert into pp_group_member values ($1,$2,$3) on conflict do nothing"
            };
            self.c.borrow_mut().execute(sql, &[&o.uuid, &m, &is_group]).map_err(records::db)?;
            self.audit_account(if remove { "group-member-remove" } else { "group-member-add" }, &o.uuid, &format!("{} {m}", if is_group { "group" } else { "user" }))?;
        }
        Ok(())
    }
}
fn task_body(base: &str, task: i64, text: &str) -> String {
    let base = base.trim().trim_end_matches('/');
    if base.is_empty() { text.into() } else { format!("{text}\n\n{base}/suite/tasks/{task}") }
}

#[test]
fn task_mail_needs_a_public_address_for_links() {
    assert_eq!(task_body("", 4, "Overdue"), "Overdue");
    assert_eq!(task_body("https://apps.example.test/", 4, "Assigned"), "Assigned\n\nhttps://apps.example.test/suite/tasks/4");
}

impl Drop for PHost<'_> { fn drop(&mut self) { if self.tx.get() && Rc::strong_count(&self.c) == 1 { let _ = self.c.borrow_mut().batch_execute("rollback"); } } }

/// Smart service functions Papillon refuses in expressions; their process steps work.
const GROUPS_AND_ACCOUNTS: &[&str] = &["addmemberstogroup", "createuser", "deactivateuser", "reactivateuser", "updateuserprofile", "updateusertype", "creategroup", "removegroupmembers", "setgroupattributes", "editgroup", "deletegroup", "addadminstogroup", "removegroupadmins"];

// Never run an old model expression as the report reader. Only fixed values can
// be recovered from model history without the original evaluation environment.
fn fixed_deadline(xml: &str) -> Any<Option<J>> {
    use papillon_package::xml::{doc, NodeX};
    let d = doc(xml)?;
    let Some(deadline) = d.root_element().path(&["process_model_port","pm","meta","deadline"]) else { return Ok(None) };
    if deadline.txt("enabled") != "true" { return Ok(None) }
    if deadline.txt("type") == "1" {
        let s = deadline.txt("aex");
        let at = Value::text(s.trim().trim_start_matches('=').trim_matches('"')).datetime();
        return Ok(at.map(|t| json!({"at":t.and_utc()})))
    }
    let factor = match deadline.txt("units").as_str() { "0" => 60., "1" => 3600., "2" => 86400., _ => return Ok(None) };
    let Ok(amount) = deadline.txt("rex").trim().trim_start_matches('=').parse::<f64>() else { return Ok(None) };
    let seconds = amount * factor;
    Ok((0.0..=3e9).contains(&seconds).then(|| json!({"seconds":seconds})))
}

#[test]
fn only_fixed_process_deadlines() {
    let read = |value: &str| fixed_deadline(&format!("<processModelHaul><process_model_port><pm><meta><deadline><enabled>true</enabled>{value}</deadline></meta></pm></process_model_port></processModelHaul>")).unwrap();
    assert_eq!(read("<units>1</units><rex>=1.5</rex>"), Some(json!({"seconds":5400.})));
    assert_eq!(read("<type>1</type><aex>2024-01-01</aex>").unwrap()["at"],"2024-01-01T00:00:00Z");
    assert_eq!(read("<units>2</units><rex>pv!days</rex>"),None);
    assert_eq!(read("<type>1</type><aex>now()</aex>"),None);
}

// Use the grid writer for its size limits, formula protection and CSV quoting.
fn report_sheet(columns: &[Value], rows: &[Value], header: bool, xlsx: bool) -> Any<String> {
    anyhow::ensure!(!columns.is_empty(), "Choose at least one visible report column");
    let fields = columns.iter().map(|v| v.field("field").map(Value::to_text)
        .ok_or_else(|| x("Missing report field"))).collect::<R<Vec<_>>>()?;
    let mut page = json!({"columns":columns.iter().map(Value::to_plain_json).collect::<Vec<_>>(), "rows":{"cells":[]}});
    let mut body = if xlsx { String::new() } else { String::from("\u{feff}") };
    if header { records::export_page(&mut body, &page, true, xlsx)?; }
    for chunk in rows.chunks(256) {
        let cells = chunk.iter().map(|row| {
            let values: serde_json::Map<_,_> = fields.iter().enumerate().map(|(i,k)|
                (i.to_string(), row.field(k).unwrap_or(&Value::Null).to_plain_json())).collect();
            json!({"v":values})
        }).collect();
        page["rows"]["cells"] = J::Array(cells);
        records::export_page(&mut body, &page, false, xlsx)?;
    }
    Ok(body)
}

#[test]
fn report_export_uses_visible_order_even_when_empty() {
    let cols = Value::from_json(&json!([{"label":"Title","field":"c2"},{"label":"ID","field":"c0"}])).items();
    let rows = Value::from_json(&json!([{"c0":7,"c1":"hidden","c2":"=1,2"}])).items();
    let csv = report_sheet(&cols, &rows, true, false).unwrap();
    let mut reader = csv::Reader::from_reader(csv.as_bytes());
    assert_eq!(reader.headers().unwrap().iter().collect::<Vec<_>>(), ["Title","ID"]);
    assert_eq!(reader.records().next().unwrap().unwrap().iter().collect::<Vec<_>>(), ["'=1,2","7"]);
    assert!(!report_sheet(&cols, &rows, false, true).unwrap().contains("hidden"));
    assert!(report_sheet(&cols, &[], true, true).unwrap().contains("Title"));
}

// Administrators are distinct from members. Keep unknown XML and membership intact.
fn group_admins(xml: &str, changes: &[(bool,String)], remove: bool) -> Any<String> {
    use papillon_package::xml::{doc, esc, Edits, NodeX};
    let d = doc(xml)?;
    let root = d.root_element();
    let admins = root.child("admins");
    let mut edits = Edits::new(xml);
    let mut missing = String::new();
    for (group, list, tag) in [(false,"users","userUuid"), (true,"groups","groupUuid")] {
        let parent = admins.and_then(|n| n.child(list));
        let old = parent.map(|n| n.kids(tag)).unwrap_or_default();
        let key = |s: &str| if group { s.to_string() } else { s.to_ascii_lowercase() };
        let requested = changes.iter().filter(|(g,_)| *g == group).map(|(_,id)| id);
        if remove {
            let ids: std::collections::HashSet<_> = requested.map(|s| key(s)).collect();
            for node in old {
                if ids.contains(&key(&node.all_text())) { edits.replace(node, String::new()) }
            }
            continue
        }
        let mut seen: std::collections::HashSet<_> = old.iter().map(|n| key(&n.all_text())).collect();
        let more: String = requested.filter(|s| seen.insert(key(s))).map(|s| format!("<{tag}>{}</{tag}>", esc(s))).collect();
        if more.is_empty() { continue }
        if let Some(p) = parent {
            if let Some(last) = p.last_child() { edits.insert(last.range().end, more) }
            else { edits.content(p, more) }
        } else { missing += &format!("<{list}>{more}</{list}>") }
    }
    if !missing.is_empty() {
        if let Some(p) = admins {
            if let Some(last) = p.last_child() { edits.insert(last.range().end, missing) }
            else { edits.content(p, missing) }
        } else {
            let last = root.last_child().ok_or_else(|| x("Incomplete group"))?;
            edits.insert(last.range().end, format!("<admins>{missing}</admins>"));
        }
    }
    Ok(edits.done())
}

#[test]
fn group_admins_are_separate_from_members() {
    let xml = "<groupHaul><group><uuid>g</uuid></group><members><users><userUuid>lee</userUuid></users></members><admins><users/><!--keep--></admins></groupHaul>";
    let changes = [(false,"lee".into()), (true,"x&y".into()), (false,"LEE".into())];
    let existing = xml.replace("<users/>", "<users><userUuid keep='1'>sam</userUuid></users>");
    let both = group_admins(&existing, &changes, false).unwrap();
    assert!(group_admins(&both, &changes, true).unwrap().contains("<userUuid keep='1'>sam</userUuid>"));
    let added = group_admins(xml, &changes, false).unwrap();
    assert_eq!(group_admins(&added, &changes, false).unwrap(), added);
    let data = papillon_package::parse_object("group/g.xml", &added).unwrap().data;
    assert_eq!(data["adminUsers"], json!(["lee"]));
    assert_eq!(data["adminGroups"], json!(["x&y"]));
    let removed = group_admins(&added, &changes, true).unwrap();
    assert!(removed.contains("<!--keep-->"));
    let data = papillon_package::parse_object("group/g.xml", &removed).unwrap().data;
    assert_eq!(data["users"], json!(["lee"]));
    assert_eq!(data["adminUsers"], json!([]));
    assert_eq!(data["adminGroups"], json!([]));
}

fn folder_name(name: &str) -> R<&str> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 255 { return err("A folder needs a name of 1 to 255 characters") }
    Ok(name)
}
fn check_inputs(name: &str, a: &Fields, allowed: &[&str]) -> R<()> {
    if let Some(k) = a.keys().find(|k| !allowed.iter().any(|n| n.eq_ignore_ascii_case(k))) {
        return err(format!("a!{name}() doesn't support {k}"))
    }
    Ok(())
}
#[test]
fn service_inputs_are_case_insensitive_and_report_typos() {
    let fields = [("TASKID".into(), Value::Int(7)), ("asignee".into(), Value::Null)].into();
    let e = check_inputs("reassignTask", &fields, &["taskId", "assignee"]).unwrap_err();
    assert!(e.message.contains("asignee"));
}
pub(crate) fn arg<'v>(f: &'v Fields, k: &str) -> &'v Value { static N: Value = Value::Null; f.iter().find(|(n, _)| n.eq_ignore_ascii_case(k)).map_or(&N, |x| x.1) }
fn xml_record(xml: &str, ty: &str, fields: Vec<(String,String)>) -> R<Value> {
    if fields.is_empty() { return err("Choose a custom data type with fields") }
    let doc = papillon_package::xml::doc(xml).map_err(|_| ExprError::new("Invalid XML"))?;
    let root = doc.root_element();
    if root.attributes().len() != 0 || root.children().any(|n| n.is_text() && !n.text().unwrap_or_default().trim().is_empty()) {
        return err("Use a record containing only field elements")
    }
    let mut out = Fields::new();
    for node in root.children().filter(|n| n.is_element()) {
        let Some((key, field)) = fields.iter().find(|(name,_)| name == node.tag_name().name()) else { return err("Unknown XML field") };
        if node.children().any(|c| c.is_element()) || node.attributes().len() != 0 { return err("Use simple XML elements without attributes") }
        let base = field.trim_end_matches("?list").trim_start_matches("{http://www.w3.org/2001/XMLSchema}");
        let text: String = node.children().filter(|n| n.is_text()).filter_map(|n| n.text()).collect();
        // Ordinary expression casts tolerate stray characters in numbers.
        let v = match base.to_lowercase().as_str() {
            "text" | "string" => Value::text(&text),
            "int" | "long" | "integer" => text.trim().parse().map_or(Value::Null, Value::Int),
            "decimal" | "double" => text.trim().parse::<f64>().ok().filter(|n| n.is_finite()).map_or(Value::Null, Value::Dec),
            "boolean" => match text.trim() { "true" | "1" => Value::Bool(true), "false" | "0" => Value::Bool(false), _ => Value::Null },
            "date" | "datetime" | "time" => Value::text(text.trim()).cast(base)?,
            _ => return err("Unsupported XML field type"),
        };
        if v.is_null() && !text.is_empty() { return err("Invalid XML field value") }
        if field.ends_with("?list") {
            let entry = out.entry(key.clone()).or_insert_with(|| Value::list(vec![]));
            if let Value::List(items) = entry { Arc::make_mut(items).push(v) }
        } else if out.insert(key.clone(), v).is_some() { return err("Repeated scalar XML field") }
    }
    Ok(Value::Typed(Arc::from(ty), Arc::new(out)))
}

fn process_info(r: Started) -> Value {
    Value::map([("pp".into(), one("id", Value::Int(r.id))), ("pv".into(), r.finished.map_or(Value::Null, Value::map))].into())
}
fn one(k: &str, v: Value) -> Value { Value::map([(k.to_string(), v)].into_iter().collect()) }

// Row expressions run while the query owns the connection. Allow pure expression
// rules and references, without starting another query, process or integration.
pub(crate) struct Reader<'a>(&'a dyn Host, chrono::NaiveDateTime);
impl<'a> Reader<'a> {
    pub(crate) fn new(host: &'a dyn Host) -> Self { Reader(host, host.now()) }
}
impl PHost<'_> { pub(crate) fn reader(&self) -> Reader<'_> { Reader::new(self) } }
impl Host for Reader<'_> {
    fn eval_rule(&self, id: &str, eval: &mut dyn FnMut() -> R<Value>) -> R<Value> { self.0.eval_rule(id, eval) }
    fn now(&self) -> chrono::NaiveDateTime { self.1 }
    fn zone(&self) -> &str { self.0.zone() }
    fn type_fields(&self, id: &str) -> Vec<(String, String)> { self.0.type_fields(id) }
    fn user(&self) -> String { self.0.user() }
    fn rule_by_id(&self, id: &str) -> Option<Arc<RuleDef>> { self.0.rule_by_id(id) }
    fn rule_by_name(&self, n: &str) -> Option<Arc<RuleDef>> { self.0.rule_by_name(n) }
    fn name_ref(&self, d: &str, n: &str) -> Option<Value> { self.0.name_ref(d, n) }
    fn stored_ref(&self, id: &str) -> Option<Value> { self.0.stored_ref(id) }
    fn field_path(&self, id: &str) -> Option<Vec<String>> { self.0.field_path(id) }
    fn calendar(&self, _: &str) -> R<Arc<Calendar>> { err("Calendars are unavailable in fields calculated on read") }
}

impl Host for PHost<'_> {
    #[cfg(not(target_arch = "wasm32"))]
    fn eval_rule(&self, id: &str, eval: &mut dyn FnMut() -> R<Value>) -> R<Value> { crate::trace::run(crate::trace::Work::Rule(id), eval) }
    fn rule_time(&self, id: &str, elapsed: std::time::Duration) { crate::timings::record(id, elapsed, false); }
    fn zone(&self) -> &str { &self.user.zone }
    fn calendar(&self, name: &str) -> R<Arc<Calendar>> {
        let key = crate::admin::calendar_key(name).map_err(x)?;
        if let Some(cal) = self.calendar.borrow().get(&key) { return Ok(cal.clone()) }
        let cal = Arc::new(crate::admin::calendar(&mut self.c.borrow_mut(), &key).map_err(x)?);
        self.calendar.borrow_mut().insert(key, cal.clone());
        Ok(cal)
    }
    fn rule_by_id(&self, id: &str) -> Option<Arc<RuleDef>> { self.reg.get(id)?.rule() }
    fn rule_by_name(&self, n: &str) -> Option<Arc<RuleDef>> { self.reg.named("rule", n)?.rule() }
    fn type_fields(&self, id: &str) -> Vec<(String, String)> {
        let Some(o) = self.reg.get(id).or_else(|| self.reg.named("datatype", id)).filter(|o| o.kind == "datatype") else { return vec![] };
        o.data["fields"].as_array().into_iter().flatten().filter_map(|f| {
            let mut ty = f["type"].as_str()?.to_string();
            if f["list"] == true && !ty.ends_with("?list") { ty.push_str("?list") }
            Some((f["name"].as_str()?.to_string(), ty))
        }).collect()
    }
    fn name_ref(&self, d: &str, rest: &str) -> Option<Value> {
        match d {
            "translation" => {
                let (name,key) = rest.split_once('.').unwrap_or((rest,""));
                let set = self.reg.named("translationSet", name)?;
                if self.can(&set) < Level::Viewer { return None }
                let values = translations(&set.data, &self.user.locale);
                if key.is_empty() { Some(values) } else { values.field(key).cloned() }
            }
            "recordtype" => self.reg.record_name(rest),
            "type" => Some(Value::obj("type", rest)),
            "site" | "portal" => {
                let (name, page) = rest.rsplit_once(".pages.").unwrap_or((rest, ""));
                let o = self.reg.named(d, name)?;
                if page.is_empty() { Some(Value::obj(d, &o.uuid)) }
                else { Some(Value::obj(d, format!("{}/{page}", o.uuid))) }
            }
            _ => None,
        }
    }
    fn stored_ref(&self, id: &str) -> Option<Value> {
        if let Some(path) = id.strip_prefix(crate::store::TRANSLATION) {
            let (set,row) = path.split_once('/')?;
            let o = self.reg.get(set)?;
            if o.kind != "translationSet" || self.can(&o) < Level::Viewer { return None }
            let r = crate::store::list(&o.data["strings"], "uuid", row)?;
            return translated(&o.data, &r, &self.user.locale);
        }
        self.reg.stored(id)
    }
    fn user_filters(&self, rt: &str, only: &[String]) -> R<Vec<Value>> {
        let Some(o) = self.reg.get(rt).filter(|o| o.kind == "recordType") else { return Ok(vec![]) };
        if self.can(&o) < Level::Viewer { return Ok(vec![]) }
        let ctx = Ctx::new(self);
        let mut out = vec![];
        let m = |kv: Vec<(&str, Value)>| Value::map(kv.into_iter().map(|(k, v)| (k.to_string(), v)).collect());
        let fields = o.data["fields"].as_array().into_iter().flatten().filter_map(|f| {
            let id = f["uuid"].as_str()?;
            Some((f["name"].as_str()?.to_owned(), Value::obj("recordField", &format!("{rt}/{id}"))))
        }).collect();
        let filters = Env::with_fields(Some(Value::map(fields)));
        for f in o.data["filters"].as_array().into_iter().flatten() {
            let id = f["uuid"].as_str().unwrap_or_default();
            if id.is_empty() || (!only.is_empty() && !only.iter().any(|x| x == id)) { continue }
            let expr = f["expr"].as_str().unwrap_or("").trim().trim_start_matches('=');
            if !expr.is_empty() {
                // a!recordFilterList(name, options: a!recordFilterListOption(id, name, filter), allowMultipleSelections, isVisible)
                let v = ctx.run(expr, &filters)?;
                // a!userRecordFilterList returns a one-element facet array.
                let v = match &v {
                    Value::List(items) if items.len() == 1 && items[0].field("options").is_some() => &items[0],
                    _ => &v,
                };
                if v.field("isVisible").is_some_and(|x| !x.is_empty() && !x.truthy()) { continue }
                // a!recordFilterDateRange(name, field, defaultFrom, defaultTo)
                if v.field("options").is_none() && v.field("field").is_some_and(|x| !x.is_empty()) {
                    let fld = v.field("field").cloned().unwrap_or(Value::Null);
                    let dt = match &fld { Value::Obj(o) => self.reg.field(&o.id).and_then(|(_, _, f)| f).is_some_and(|f| records::short(f["type"].as_str().unwrap_or("")).eq_ignore_ascii_case("datetime")), _ => false };
                    out.push(m(vec![("id", Value::text(id)), ("label", v.field("name").cloned().unwrap_or_else(|| Value::text(f["name"].as_str().unwrap_or("")))), ("kind", Value::text("dateRange")), ("field", fld), ("dateTime", Value::Bool(dt)),
                        ("default", Value::list(vec![Value::text(iso(v.field("defaultFrom"))), Value::text(iso(v.field("defaultTo")))]))]));
                    continue;
                }
                let opts: Vec<Value> = v.field("options").map(|x| x.items()).unwrap_or_default().iter().enumerate().map(|(i, x)| m(vec![
                    ("id", Value::text(x.field("id").filter(|v| !v.is_empty()).map_or((i + 1).to_string(), |v| v.to_text()))), ("label", x.field("name").cloned().unwrap_or(Value::Null)), ("filter", x.field("filter").cloned().unwrap_or(Value::Null))])).collect();
                let names: Vec<String> = v.field("defaultOption").map(|x| x.items().iter().map(|y| y.to_text()).collect()).unwrap_or_default();
                let default: Vec<Value> = opts.iter().filter(|o| o.field("label").is_some_and(|l| names.contains(&l.to_text()))).filter_map(|o| o.field("id").cloned()).collect();
                out.push(m(vec![("id", Value::text(id)), ("default", Value::list(default)), ("label", v.field("name").cloned().unwrap_or_else(|| Value::text(f["name"].as_str().unwrap_or("")))), ("multiple", Value::Bool(v.field("allowMultipleSelections").is_none_or(|x| x.is_empty() || x.truthy()))), ("options", Value::list(opts))]));
                continue;
            }
            // A filter on a field offers the values that field has
            let path = format!("{rt}/{}", f["field"].as_str().unwrap_or(""));
            let Some((_, rels, Some(fld))) = self.reg.field(&path) else { continue };
            let owner = match rels.last() { Some(r) => match self.reg.get(r["target"].as_str().unwrap_or("")) { Some(t) => records::Table::record(&self.reg, &t)?, None => continue }, None => Table::shape(&self.reg, &o)? };
            // A filter on a field this person can't see isn't offered
            let owner = self.guards()?.strip(owner);
            let Ok(col) = owner.col(fld["uuid"].as_str().unwrap_or("")) else { continue };
            let label = f["label"].as_str().map(str::trim).filter(|l| !l.is_empty()).map(|l| ctx.run(l, &Env::root())).transpose()?.unwrap_or_else(|| Value::text(fld["label"].as_str().filter(|l| !l.is_empty()).or(fld["name"].as_str()).unwrap_or("")));
            // Dates are chosen as a range, not from a list of every date
            let ty = records::short(&col.ty).to_lowercase();
            if ty == "date" || ty == "datetime" {
                out.push(m(vec![("id", Value::text(id)), ("label", label), ("kind", Value::text("dateRange")), ("field", Value::obj("recordField", &path)), ("dateTime", Value::Bool(ty == "datetime")), ("default", Value::list(vec![]))]));
                continue;
            }
            let g = self.guards()?;
            let vals: Vec<String> = if Table::source_rule(&o).is_some() {
                let page = m(vec![("startIndex", Value::Int(1)), ("batchSize", Value::Int(10000))]);
                let args = [("recordType".into(), Value::obj("recordType", rt)), ("pagingInfo".into(), page)].into();
                let data = self.query("queryrecordtype", &args)?;
                // Too many records to list every choice: leave this filter out rather than fail the whole list
                if data.total > data.rows.len() as i64 { continue }
                data.rows.iter().filter_map(|r| r.field(&col.name)).filter(|v| !v.is_null()).map(Value::to_text).collect::<std::collections::BTreeSet<_>>().into_iter().collect()
            } else { records::distinct(&mut **self.c.borrow_mut(), &self.reg, &owner, col, &g, &self.reader())? };
            let default: Vec<Value> = match f["default"].as_str().map(str::trim).filter(|d| !d.is_empty()) { Some(d) => ctx.run(d, &Env::root())?.items().iter().map(|x| Value::text(x.to_text())).filter(|x| vals.contains(&x.to_text())).collect(), None => vec![] };
            let opts: Vec<Value> = vals.iter().map(|x| m(vec![("id", Value::text(x)), ("label", Value::text(x)), ("filter", m(vec![("#t", Value::text("queryFilter")), ("field", Value::obj("recordField", &path)), ("operator", Value::text("=")), ("value", Value::text(x))]))])).collect();
            out.push(m(vec![("id", Value::text(id)), ("label", label), ("multiple", Value::Bool(f["multiple"] == true)), ("options", Value::list(opts)), ("default", Value::list(default))]));
        }
        Ok(out)
    }
    fn field_path(&self, id: &str) -> Option<Vec<String>> { let (_, rels, f) = self.reg.field(id)?; Some(rels.iter().chain(f.iter()).filter_map(|x| x["name"].as_str().map(Into::into)).collect()) }
    fn report_counts(&self, people: &[String], total: bool) -> R<Vec<Value>> {
        // UNION visits each (manager, descendant) once even for a supervisor cycle.
        let rows = self.c.borrow_mut().query("with recursive roots as (
                select name, n from unnest($1::text[]) with ordinality p(name,n)
            ), reports(manager, person) as (
                select r.name,u.username from roots r join pp_user u on lower(u.supervisor)=lower(r.name) where u.active
                union
                select d.manager,u.username from reports d join pp_user u on lower(u.supervisor)=lower(d.person)
                where $2 and u.active
            )
            select count(d.person) from roots r left join reports d on d.manager=r.name and d.person<>r.name
            group by r.n order by r.n", &[&people, &total]).map_err(records::db)?;
        Ok(rows.iter().map(|r| Value::Int(r.get(0))).collect())
    }
    fn organization(&self, user: &str, all: bool) -> R<(Vec<Value>, Vec<Value>)> {
        let mut c = self.c.borrow_mut();
        let mut path = vec![];
        let mut current = user.to_string();
        while let Some(row) = c.query_opt("select username, supervisor from pp_user where lower(username)=lower($1) and active", &[&current]).map_err(records::db)? {
            let name: String = row.get(0);
            let person = Value::obj("user", &name);
            if path.contains(&person) { break }
            path.push(person);
            let Some(parent) = row.get::<_, Option<String>>(1) else { break };
            if !all && path.len() >= 2 { break }
            current = parent;
        }
        path.reverse();
        let reports = c.query("select username from pp_user where lower(supervisor)=lower($1) and active order by last_name,first_name,username", &[&user]).map_err(records::db)?
            .iter().map(|r| Value::obj("user", &r.get::<_, String>(0))).collect();
        Ok((path, reports))
    }
    fn browse(&self, parent: &Value, kinds: &[&str]) -> R<(Vec<(Value, String)>, bool)> {
        if self.in_portal.get() { return err("Folder and group browsers can't be used in a portal") }
        crate::plugins::browse(self, &oid(parent), kinds).map_err(|e| ExprError::new(e.to_string()))
    }
    fn folder_path(&self, root: &Value, folder: &Value) -> R<Option<Vec<Value>>> {
        crate::plugins::folder_path(self, &oid(root), &oid(folder)).map_err(|e| ExprError::new(e.to_string()))
    }
    fn user(&self) -> String { self.user.username.clone() }
    fn query(&self, kind: &str, a: &Fields) -> R<QueryResult> {
        let query = || self.step(|| {
            if kind == "queryprocessanalytics" { return self.process_report(a, false) }
            if kind == "queryentity" {
                let t = self.entity(arg(a, "entity"))?;
                let mut q = arg(a, "query").fields().cloned().unwrap_or_default();
                if let Value::Bool(count) = arg(a, "fetchTotalCount") { q.insert("fetchTotalCount".into(), Value::Bool(*count)); }
                return records::query(&mut **self.c.borrow_mut(), &self.reg, &t, &q, &records::Guards::new(), self)
            }
            if kind == "queryrecordbyidentifier" && matches!(arg(a, "identifier"), Value::List(ids) if ids.len() != 1) {
                return err("Choose a single record identifier")
            }
            if kind == "queryrecordbyidentifier" && oid(arg(a, "recordType")) == "papillon-user" {
                let rows: Vec<_> = self.user_record(&oid(arg(a, "identifier")))?.into_iter().collect();
                return Ok(QueryResult { columns: vec![], total: rows.len() as i64, rows, start: 1, batch: 1, ids: vec![], sort: Value::Null })
            }
            let o = self.readable_record(arg(a, "recordType"))?;
            let t = Table::shape(&self.reg, &o)?;
            let mut q = a.clone();
            if kind == "queryrecordbyidentifier" {
                q.insert("#byIdentifier".into(), Value::Bool(true));
                let k = t.cols.iter().find(|c| c.key).ok_or_else(|| ExprError::new("This record type has no primary key"))?;
                let f: Fields = [("#t", Value::text("queryFilter")), ("field", Value::text(&k.name)), ("operator", Value::text("=")), ("value", arg(a, "identifier").clone())].into_iter().map(|(k, v)| (k.to_string(), v)).collect();
                q.insert("filters".into(), Value::map(f));
                q.insert("fetchTotalCount".into(), Value::Bool(false));
            }
            let g = self.guards()?;
            // Fields hidden from this person can't be read, filtered, sorted or grouped
            let full = Table::source_rule(&o).map(|_| t.clone());
            let t = g.strip(t);
            if let Some(id) = Table::source_rule(&o) {
                if g.contains_key(&o.uuid) { return err("A rule-backed source cannot enforce this row restriction") }
                return self.rule_page(&t, id, &q, full.as_ref().filter(|f| f.cols.len() != t.cols.len()))
            }
            records::query(&mut **self.c.borrow_mut(), &self.reg, &t, &q, &g, &self.reader())
        });
        #[cfg(not(target_arch = "wasm32"))]
        return crate::trace::run(crate::trace::Work::Query(kind), query);
        #[cfg(target_arch = "wasm32")]
        query()
    }
    fn native(&self, rule: &RuleDef, args: &Fields, saving: bool) -> R<Value> {
        let o = self.reg.get(&rule.uuid).ok_or_else(|| ExprError::new("This integration no longer exists"))?;
        if o.data["type"] == "papillon.ai" && !saving { return err(format!("{} calls an AI service, so it only runs when something is saved or submitted, or in a process", o.name)) }
        if o.data["write"] == true && !saving { return err(format!("{} changes data, so it only runs when something is saved", o.name)) }
        // Calling another system or an AI service is an action, for screens that allow only one
        if saving && (o.data["write"] == true || o.data["type"] == "papillon.ai") { self.wrote.set(true) }
        self.integration(&o, args)
    }
    fn service(&self, name: &str, a: &Fields) -> R<Value> { if name != "executestoredprocedureforquery" { self.wrote.set(true) }
        self.step(|| Ok(match name {
            "executestoredprocedureforquery" | "executestoredprocedureonsave" => {
                if !self.tx.get() { return err("A stored procedure needs a transaction") }
                let save = name.ends_with("onsave");
                let allowed = self.app.cfg.get(if save { "procedures.save" } else { "procedures.query" });
                crate::procedures::execute(&mut self.c.borrow_mut(), allowed, save, a, &self.app.log)?
            }
            "writerecords" => one("recordsUpdated", self.write(arg(a, "records"), None)?),
            "deleterecords" => { self.delete(arg(a, "records"))?; one("recordsDeleted", arg(a, "records").clone()) }
            "writetodatastoreentity" => { let t = self.entity(arg(a, "dataStoreEntity"))?; one("storedValues", Value::list(self.store_rows(&t, arg(a, "valueToStore"))?)) }
            "exportprocessreporttoexcel" | "exportprocessreporttocsv" => self.export_report(name, a)?,
            "writetomultipledatastoreentities" => {
                check_inputs(name, a, &["valuesToStore"])?;
                let all = arg(a, "valuesToStore").items();
                let mut store = None;
                let mut to = vec![];
                // Everything is checked before the first row is written
                for (i, d) in all.iter().enumerate() {
                    let entity = d.field("entity").filter(|v| !v.is_empty()).ok_or_else(|| ExprError::new(format!("Item {} of valuesToStore has no entity. Use a!entityData()", i + 1)))?;
                    let of = oid(entity).split_once('@').map(|(_, s)| s.to_string());
                    if *store.get_or_insert_with(|| of.clone()) != of { return err("All the entities must belong to the same data store. Nothing was written") }
                    to.push(self.entity(entity)?);
                }
                let mut saved = vec![];
                for (t, d) in to.iter().zip(&all) {
                    let data = d.field("data").cloned().unwrap_or(Value::Null);
                    let rows = if data.items().is_empty() { vec![] } else { self.store_rows(t, &data)? };
                    let mut out = d.fields().cloned().unwrap_or_default();
                    out.insert("data".into(), Value::list(rows));
                    saved.push(Value::map(out));
                }
                one("storedValues", Value::list(saved))
            }
            // Records are always read from their table, so there is nothing to copy. Custom fields kept with a row are
            // worked out again, as something other than Papillon may have changed it
            "syncrecords" => {
                check_inputs(name, a, &["recordType", "identifiers"])?;
                let ids = arg(a, "identifiers").items();
                if ids.is_empty() || ids.len() > 1000 { return err("Set identifiers to between 1 and 1,000 key values") }
                let o = self.readable_record(arg(a, "recordType"))?;
                let t = Table::record(&self.reg, &o)?;
                let key = t.key()?.clone();
                let ids: Vec<Value> = ids.iter().map(|v| v.field(&key.name).unwrap_or(v).clone()).collect();
                let filter = Value::map([("#t".into(), Value::text("queryFilter")), ("field".into(), Value::text(&key.name)), ("operator".into(), Value::text("in")), ("value".into(), Value::list(ids))].into());
                let page = Value::map([("startIndex".into(), Value::Int(1)), ("batchSize".into(), Value::Int(1000))].into());
                let query: Fields = [("recordType".into(), Value::obj("recordType", &o.uuid)), ("filters".into(), filter), ("pagingInfo".into(), page)].into();
                let seen = self.query("queryrecordtype", &query)?;
                if t.cols.iter().any(|c| c.calc.is_some() && !c.measured()) {
                    for id in &seen.ids { self.recalc(&t, Some(id), None, 1)?; }
                    one("recordsUpdated", Value::list(self.query("queryrecordtype", &query)?.rows))
                } else { one("recordsUpdated", Value::list(seen.rows)) }
            }
            "exportdatastoreentitytoexcel" | "exportdatastoreentitytocsv" => {
                let xlsx = name.ends_with("excel");
                let mut inputs = vec!["entity", "selection", "aggregation", "filters", "documentName", "saveInFolder", "includeHeader"];
                if xlsx { inputs.extend(["template", "sheetNumber", "startRow", "startColumn"]); }
                check_inputs(name, a, &inputs)?;
                let folder = oid(arg(a, "saveInFolder"));
                self.can_add_to(&folder, true)?;
                let t = self.entity(arg(a, "entity"))?;
                let mut query = Fields::new();
                for (key, tag) in [("selection", "querySelection"), ("aggregation", "queryAggregation")] {
                    let v = arg(a, key);
                    if v.is_empty() { continue }
                    if v.field("#t").map(Value::to_text).as_deref() != Some(tag) { return err(format!("Use a!{tag}() for {key}")) }
                    if key == "selection" && v.field("columns").is_none() { return err("Set columns in a!querySelection()") }
                    if !query.is_empty() { return err("Choose either selection or aggregation") }
                    query.insert(key.into(), v.clone());
                }
                query.insert("filters".into(), arg(a, "filters").clone());
                let header = arg(a, "includeHeader");
                let bytes = records::export_entity(self, &t, &query, header.is_null() || header.truthy(), xlsx, a).map_err(x)?;
                let ext = if xlsx { "xlsx" } else { "csv" };
                let doc = crate::office::save(self, ext, &arg(a, "documentName").to_text(), Some(&folder), &bytes).map_err(x)?;
                one("newDocument", doc)
            }
            "deletefromdatastoreentities" => {
                check_inputs(name, a, &["dataToDelete"])?;
                for d in arg(a, "dataToDelete").flattened()? {
                    if let Some(fields) = d.fields().filter(|f| arg(f, "#t").to_text() == "entityDataIdentifiers") {
                        check_inputs("entityDataIdentifiers", fields, &["#t", "entity", "identifiers"])?;
                    }
                    let t = self.entity(d.field("entity").unwrap_or(&Value::Null))?;
                    let data = d.field("identifiers").or_else(|| d.field("data")).ok_or_else(|| ExprError::new("Set identifiers or data"))?;
                    records::delete(&mut **self.c.borrow_mut(), &self.reg, &t, data, &self.user.username)?;
                }
                Value::Null
            }
            "sendmessage" => one("matched", Value::Int(self.send_message(a)?)),
            "startprocess" => {
                check_inputs(name, a, &["processModel", "processParameters", "isSynchronous"])?;
                let o = self.reg.get(&arg(a, "processModel").to_text()).filter(|o| o.kind == "processModel").ok_or_else(|| ExprError::new("Choose a process model to start"))?;
                if self.can(&o) < Level::Viewer { return err(format!("You don't have permission to start {}", o.name)) }
                let given = arg(a, "processParameters").fields().cloned().unwrap_or_default();
                let r = crate::proc::start(self, &o, &given, None).map_err(x)?;
                one("processInfo", process_info(r))
            }
            "sendemail" => { self.email(arg(a, "to"), arg(a, "subject"), arg(a, "body"), arg(a,"IsHTML").is_null() || arg(a,"IsHTML").truthy(), a)?; Value::Null }
            // An expression can come from a rule or screen any designer edits, so it never changes accounts or groups
            _ if GROUPS_AND_ACCOUNTS.contains(&name) => return err(format!("a!{name}() changes accounts or groups, which only a step in a process model saved by an administrator can do. Use the step there, and a!startProcess() to run it")),
            "createfolder" => {
                check_inputs(name, a, &["name", "parentFolder", "parentKnowledgeCenter"])?;
                let parent = [arg(a, "parentFolder"), arg(a, "parentKnowledgeCenter")].into_iter().find(|v| !v.is_empty()).ok_or_else(|| ExprError::new("Choose a parent folder"))?;
                one("folder", self.create_folder(&arg(a, "name").to_text(), Some(parent))?)
            }
            "movedocument" => {
                self.move_document(arg(a, "document"), arg(a, "destination"))?;
                one("document", arg(a, "document").clone())
            }
            "movefolder" => {
                check_inputs(name, a, &["folder", "destinationFolder", "destinationKC"])?;
                let to = [arg(a, "destinationFolder"), arg(a, "destinationKC")].into_iter().find(|v| !v.is_empty()).ok_or_else(|| ExprError::new("Choose a destination folder"))?;
                self.move_folder(&oid(arg(a, "folder")), &oid(to))?;
                Value::Null
            }
            "editfolderproperties" | "editknowledgecenterproperties" => {
                let which = if name == "editfolderproperties" { "folder" } else { "knowledgeCenter" };
                check_inputs(name, a, &[which, "name"])?;
                let id = self.made_folder(&oid(arg(a, which)))?;
                let title = arg(a, "name").to_text();
                let title = folder_name(&title)?;
                self.c.borrow_mut().execute("update pp_folder set name=$2 where id=$1", &[&id, &title]).map_err(records::db)?;
                Value::Null
            }
            "submituploadedfiles" => {
                let Some(fields) = self.uploads.borrow().clone() else { return err("a!submitUploadedFiles() works only in the saveInto of a button or link on a screen") };
                if let Some((k, _)) = a.iter().find(|(k, _)| !k.eq_ignore_ascii_case("documents")) { return err(format!("a!submitUploadedFiles() has no parameter {k}")) }
                // Files already submitted, or not on this screen, are ignored
                let only = (!arg(a, "documents").is_empty()).then(|| arg(a, "documents").items().iter().map(oid).collect::<Vec<_>>());
                let filed = crate::ui::file_uploads(self, &fields, only.as_deref())
                    .map_err(|e| e.downcast::<postgres::Error>().map_or_else(x, records::db))?;
                one("documents", Value::list(filed.iter().map(|d| Value::obj("document", d)).collect()))
            }
            // These do what the process step of the same name does, with its permission checks
            "deletedocument" | "deletefolder" | "createknowledgecenter" | "deleteknowledgecenter" | "editdocumentproperties" | "lockdocument" | "unlockdocument" => {
                let (step, names): (&str, &[(&str, &str)]) = match name {
                    "lockdocument" => ("internal2.lockdocument", &[("document", "Document")]),
                    "unlockdocument" => ("internal2.unlockdocument", &[("document", "Document")]),
                    "deleteknowledgecenter" => ("internal2.deletefolder", &[("knowledgeCenter", "Content"), ("deleteSubfolders", "DeleteChildren")]),
                    "deletedocument" => ("internal2.deletedocument", &[("document", "Content")]),
                    "deletefolder" => ("internal2.deletefolder", &[("folder", "Content"), ("deleteSubfolders", "DeleteChildren")]),
                    "createknowledgecenter" => ("papillon.create-knowledge-center", &[("name", "Name")]),
                    _ => ("papillon.edit-document-properties", &[("document", "Document"), ("name", "Name"), ("description", "Description")]),
                };
                // An input this version doesn't carry out must not look as if it had been
                if let Some((k, _)) = a.iter().find(|(k, v)| !v.is_empty() && !matches!(v, Value::Bool(false)) && !names.iter().any(|(n, _)| n.eq_ignore_ascii_case(k))) { return err(format!("a!{name}() doesn't support {k}")) }
                let inputs = names.iter().map(|(from, to)| (to.to_string(), arg(a, from).clone())).collect();
                if let Some((first, _)) = names.first() { if arg(a, first).is_empty() { return err(format!("Set {first}")) } }
                let out = self.smart_service(step, &inputs)?;
                match name {
                    "createknowledgecenter" => one("newKnowledgeCenter", out.get("NewKnowledgeCenter").cloned().unwrap_or(Value::Null)),
                    _ => Value::Null,
                }
            }
            "cancelprocess" => {
                let id = arg(a, "processId").int().ok_or_else(|| ExprError::new("Set processId to the process to cancel"))?;
                if id == self.pid.get() { return err("A process can't cancel itself. End it with a Terminate event") }
                // Same answer whether the process is missing or out of reach, so its number gives nothing away
                let model: Option<String> = self.c.borrow_mut().query_opt("select model from pp_process where id=$1", &[&id]).map_err(records::db)?.map(|r| r.get(0));
                if !model.is_some_and(|m| crate::proc::can_repair(self, &m)) { return err("You don't have permission to cancel this process") }
                self.other_process(id)?;
                // Subprocesses it waits for are cancelled with it. Lock the tree first so none starts after the check
                crate::proc::lock_tree(self, id).map_err(x)?;
                let inner = self.c.borrow_mut().query("with recursive inner_(id,model) as (select id,model from pp_process where parent=$1 and status in ('active','paused')
                    union select p.id,p.model from pp_process p join inner_ i on p.parent=i.id where p.status in ('active','paused')) select distinct model from inner_", &[&id]).map_err(records::db)?;
                if !inner.iter().all(|r| crate::proc::can_repair(self, r.get(0))) { return err("Ask an administrator of its subprocesses to cancel this process") }
                crate::proc::cancel(self, id).map_err(x)?;
                crate::store::audit(&mut **self.c.borrow_mut(), &self.user.username, "process-cancel", &id.to_string(), "a!cancelProcess").map_err(x)?;
                Value::Null
            }
            "accepttask" | "reassigntask" => {
                let accept = name == "accepttask";
                check_inputs(name, a, if accept { &["taskId"] } else { &["taskId", "assignee"] })?;
                let id = arg(a, "taskId").int().ok_or_else(|| ExprError::new("Set taskId to an open task"))?;
                let who = match arg(a, "assignee") {
                    Value::Null if accept => String::new(),
                    Value::Text(s) => s.to_string(),
                    Value::Obj(o) if o.kind == "user" => o.id.clone(),
                    _ => return err("Set assignee to a single active user"),
                };
                crate::proc::handoff(self, id, if accept { "accept" } else { "reassign" }, &who).map_err(x)?;
                if accept {
                    crate::store::audit(&mut **self.c.borrow_mut(), &self.user.username, "task-accept", &id.to_string(), "a!acceptTask").map_err(x)?;
                }
                Value::Null
            }
            "completetask" => {
                let id = arg(a, "taskId").int().ok_or_else(|| ExprError::new("Set taskId to the task to complete"))?;
                let task = crate::proc::task(self, id).map_err(x)?;
                let mut inputs = task.inputs.clone();
                for (k, v) in arg(a, "taskInputs").fields().into_iter().flatten() {
                    let Some((_, slot)) = inputs.iter_mut().find(|(n, _)| n.eq_ignore_ascii_case(k)) else { return err(format!("{} has no input named {k}", task.name)) };
                    *slot = v.clone();
                }
                self.other_process(task.process)?;
                if self.completing.borrow().len() >= 64 { return err("Too many nested task completions") }
                self.completing.borrow_mut().push(self.pid.get());
                let result = crate::proc::complete(self, &task, inputs);
                self.completing.borrow_mut().pop();
                result.map_err(x)?;
                Value::Null
            }
            _ => return err(format!("a!{name}() isn't supported yet")),
        }))
    }
    fn component_plugin(&self, name:&str) -> R<Option<(String,J)>> {
        if SYSTEM_NAMES.contains(&name) || SYSTEM_NAMES.contains(&format!("a!{name}").as_str()) { return Ok(None) }
        Ok(self.c.borrow_mut().query_opt("select revision,parameters from pp_component where name=$1",&[&name]).map_err(records::db)?
            .map(|r| (r.get(0),r.get(1))))
    }
    fn plugin_rule(&self, name: &str) -> Option<String> {
        let id: String = self.c.borrow_mut().query_opt("select target from pp_plugin where name=$1 and kind='function'", &[&name.to_lowercase()]).ok()??.get(0);
        self.reg.get(&id).filter(|o| o.kind == "rule").map(|o| o.uuid.clone())
    }
    fn system(&self, name: &str, a: &[Value]) -> Option<R<Value>> {
        let g = |i: usize| a.get(i).cloned().unwrap_or(Value::Null);
        let id = |v: &Value| if let Value::Obj(o) = v { o.id.clone() } else { v.to_text() };
        Some(match name {
            "user" => {
                let r = match self.profile(&id(&g(0))) { Ok(r) => r, Err(e) => return Some(Err(e)) };
                let Some(r) = r else { return Some(Ok(Value::Null)) };
                let s = |i: usize| r.get::<_, String>(i);
                Ok(match g(1).to_text().to_lowercase().as_str() { "firstname" => Value::text(s(1)), "lastname" => Value::text(s(2)), "email" => Value::text(s(3)), "department" => Value::text(s(5)), "timezone" | "timezoneid" => Value::text(s(6)), "username" | "" => Value::text(s(0)), "status" => Value::Int(r.get::<_, bool>(4) as i64), _ => Value::Null })
            }
            "getdocumentsfromfolder" | "getdocumentinternalidsfromfolder" | "getsubfoldersfromfolder" | "finddocumentsbyname" | "findfoldersbyname" => crate::plugins::content(self,name,a).map_err(x),
            "getgroupbyname" => self.system("a!groupsbyname",a)?.map(|v| v.items().into_iter().next().unwrap_or(Value::Null)),
            "getgroupnames" => Ok(Value::list(g(0).items().iter().filter_map(|v| self.reg.get(&id(v)).filter(|o| o.kind=="group").map(|o| Value::text(&o.name))).collect())),
            "getgroupsforuser" | "getgroupsformemberuser" => return self.system("a!groupsforuser", a),
            "getgroupmembers" | "getusersingroup" | "getmembergroups" => return self.system("a!groupmembers", &[g(0),g(1),Value::text(if name=="getmembergroups" {"GROUP"} else {"USER"})]),
            "doesgroupexist" => return self.system("a!doesgroupexist",a),
            "isuseractive" | "isusersystemadministrator" => self.c.borrow_mut().query_opt("select active,role='admin' from pp_user where lower(username)=lower($1)", &[&id(&g(0))])
                .map(|r| Value::Bool(r.is_some_and(|r| r.get(if name=="isuseractive" {0} else {1})))).map_err(records::db),
            "getuserbyemail" => self.c.borrow_mut().query_opt("select username from pp_user where email<>'' and lower(email)=lower($1) order by username limit 1", &[&g(0).to_text()])
                .map(|r| r.map_or(Value::Null, |r| Value::obj("user",r.get::<_,String>(0)))).map_err(records::db),
            "isusernameavailablefornewaccount" => self.system("isusernametaken",a)?.map(|v| Value::Bool(!g(0).to_text().trim().is_empty() && !v.truthy())),
            "usersearch" | "getusersby" | "getdeactivatedusersby" | "getactiveusersby" => crate::plugins::users(self,name,a).map_err(x),
            "getparentsofgroups" => (|| {
                let groups:Vec<String> = g(0).items().iter().map(id).collect();
                let rows = self.c.borrow_mut().query("select distinct grp from pp_members where is_group and member=any($1) order by grp",&[&groups]).map_err(records::db)?;
                Ok(Value::list(rows.iter().map(|r| Value::obj("group",r.get::<_,String>(0))).collect()))
            })(),
            "group" => Ok(self.reg.get(&id(&g(0))).map_or(Value::Null, |o| Value::text(if g(1).to_text().eq_ignore_ascii_case("description") { &o.description } else { &o.name }))),
            "numontimeprocessesforprocessmodel" | "numoverdueprocessesforprocessmodel" | "averagetasklagtimeforprocessmodel" | "averagetaskworktimeforprocessmodel"
            | "numprocessesforprocessmodelforstatus" | "numtasksforprocessmodelforstatus" | "numontimetasksforprocessmodel" | "numoverduetasksforprocessmodel" | "averagetaskcompletiontimeforprocessmodel" => {
                self.model_statistic(name, &id(&g(0)), g(1), g(2))
            }
            "a!latesthealthcheck" => (|| {
                if !self.user.admin() { return err("Only administrators can read the health report") }
                let start = chrono::Utc::now().naive_utc();
                let report = crate::health::report(self).map_err(x)?;
                Ok(Value::map([
                    ("startDateTime".into(), Value::DateTime(start)),
                    ("runStatus".into(), Value::text("COMPLETED")),
                    ("zip".into(), Value::Null),
                    ("report".into(), Value::from_json(&report)),
                ].into()))
            })(),
            "a!groupsbytype" => self.groups_by_type(&id(&g(0)), g(1)),
            "a!doesuserhaveaccess" => (|| {
                let fields = g(0).items();
                for v in &fields {
                    let Value::Obj(field) = v else { return err("Choose record fields") };
                    if field.kind != "recordField" { return err("Choose record fields") }
                    let Some((root, rels, Some(col))) = self.reg.field(&field.id) else { return Ok(Value::Bool(false)) };
                    let mut rt = root.uuid.clone();
                    for rel in rels {
                        if self.readable_record(&Value::obj("recordType",&rt)).is_err() { return Ok(Value::Bool(false)) }
                        rt = rel["target"].as_str().unwrap_or_default().to_owned();
                    }
                    let Ok(table) = self.record_table(&Value::obj("recordType",&rt)) else { return Ok(Value::Bool(false)) };
                    if !table.cols.iter().any(|c| col["uuid"] == c.uuid) { return Ok(Value::Bool(false)) }
                }
                Ok(Value::Bool(!fields.is_empty()))
            })(),
            "torecord" => (|| {
                let ty = match g(1) {
                    Value::Typed(ty, _) => ty.to_string(),
                    Value::Obj(o) if o.kind == "type" => o.id.clone(),
                    _ => return err("Choose a custom data type"),
                };
                xml_record(&g(0).to_text(), &ty, self.type_fields(&ty))
            })(),
            "userlocale" => (|| {
                let user = id(&g(0));
                let locale = if user.is_empty() || user.eq_ignore_ascii_case(&self.user.username) {
                    self.user.locale.clone()
                } else {
                    self.profile(&user)?.ok_or_else(|| ExprError::new("Unknown user"))?.get(7)
                };
                Ok(Value::text(if locale.is_empty() { "en_US".into() } else { locale.replace('-', "_") }))
            })(),
            "getprocessmodelemail" => {
                let model = id(&g(0));
                if self.reg.get(&model).is_some_and(|o| o.kind == "processModel" && self.can(&o) >= Level::Viewer) {
                    model_address(&model, self.app.cfg.get("smtp.from")).map(Value::text)
                } else { err("Choose a process model you can access") }
            }
            // The value of an attribute defined by the group's type, or null
            "getgroupattribute" => (|| {
                let group = id(&g(0));
                let key = g(1).to_text();
                // A preceding Set Group Attributes step may not have committed yet.
                let attrs = if self.pid.get() != 0 {
                    self.c.borrow_mut().query_opt("select data->'attributes' from pp_object where uuid=$1 and kind='group' and not deleted", &[&group])
                        .map_err(records::db)?.and_then(|r| r.get::<_,Option<J>>(0))
                } else { self.reg.get(&group).filter(|o| o.kind == "group").map(|o| o.data["attributes"].clone()) };
                Ok(attrs.as_ref().and_then(J::as_object).and_then(|m| m.iter().find(|(n,_)| n.eq_ignore_ascii_case(&key)))
                    .map_or(Value::Null, |(_,v)| Value::text(v.as_str().unwrap_or(""))))
            })(),
            "isusermemberofgroup" | "a!isusermemberofgroup" => (|| {
                let (u, groups) = (id(&g(0)), g(1).items());
                let memberships = self.groups_for(&u)?;
                let n = groups.iter().filter(|x| memberships.contains(&id(x))).count();
                Ok(Value::Bool(if g(2).truthy() { n == groups.len() && n > 0 } else { n > 0 }))
            })(),
            // Users (the default), groups or both; direct members only, or everyone through nested groups
            "a!groupmembers" => self.group_members(&id(&g(0)), matches!(g(1), Value::Bool(true)), &g(2).to_text().to_uppercase(), g(3)),
            "getdistinctusers" => (|| { let mut v = vec![]; for x in g(0).flattened()? { match &x { Value::Obj(o) if o.kind == "group" => v.extend(self.members(&o.id)?), v2 => v.push(id(v2)) } } v.sort(); v.dedup(); Ok(Value::list(v.iter().map(|u| Value::obj("user", u)).collect())) })(),
            "a!groupsforuser" => if g(1).truthy() { (|| {
                let user = id(&g(0));
                let groups: Vec<_> = self.groups_for(&user)?.into_iter().collect();
                let rows = self.c.borrow_mut().query("select uuid from pp_object where kind='group' and not deleted and
                    (exists(select from jsonb_array_elements_text(data->'adminUsers') u where lower(u)=lower($1))
                    or (data->'adminGroups') ?| $2::text[]) order by name,uuid", &[&user,&groups]).map_err(records::db)?;
                Ok(Value::list(rows.iter().map(|r| Value::obj("group", r.get::<_,String>(0))).collect()))
            })() } else {
                self.groups_for(&id(&g(0))).map(|groups| Value::list(self.reg.of("group")
                    .into_iter().filter(|o| groups.contains(&o.uuid)).map(|o| Value::obj("group", &o.uuid)).collect()))
            },
            "folder" => {
                let f = oid(&g(0));
                let prop = g(1).to_text().to_lowercase();
                if let Some(rt) = f.strip_prefix("record:") {
                    return Some(self.record_folder(&Value::text(rt)).map(|o| match prop.as_str() {
                        "name" | "" => Value::text(format!("{} Folder", o.name)), "id" => Value::text(&f), _ => Value::Null
                    }))
                }
                if let Some(o) = self.reg.get(&f).filter(|o| o.kind == "folder") { return Some(Ok(match prop.as_str() { "name" | "" => Value::text(&o.name), "id" => Value::text(&o.uuid), "parentfolder" => o.parent.as_deref().map_or(Value::Null, |p| Value::obj("folder", p)), _ => Value::Null })) }
                self.c.borrow_mut().query_opt("select name,parent,created_by,created_at from pp_folder where id=$1", &[&f]).map_err(records::db).map(|r| r.map_or(Value::Null, |r| match prop.as_str() {
                    "name" | "" => Value::text(r.get::<_, String>(0)), "id" => Value::text(&f), "parentfolder" => r.get::<_, Option<String>>(1).map_or(Value::Null, |p| Value::obj("folder", &p)),
                    "creator" => Value::obj("user", r.get::<_, String>(2)), _ => Value::Null }))
            }
            "a!doesgroupexist" => Ok(Value::Bool(self.reg.get(&id(&g(0))).is_some_and(|o| o.kind == "group"))),
            "a!urlforsite" | "a!urlforportal" => (|| {
                let portal = name == "a!urlforportal";
                let mut url = self.page_url(if portal { "portal" } else { "site" }, &g(0))?;
                let mut pairs = vec![];
                let params = g(1);
                if let Some(fields) = params.fields() {
                    for (k, v) in fields {
                        if matches!(v, Value::Null) { continue }
                        let val = match v {
                            Value::Bool(b) => b.to_string(), Value::Date(d) => d.to_string(),
                            Value::DateTime(d) if !portal => d.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string(),
                            Value::Time(t) if !portal => t.format("%H:%M:%S%.3f").to_string(),
                            _ => oid(v),
                        };
                        pairs.push(format!("{}={}", url_encode(k), url_encode(&val)));
                    }
                } else if !params.is_empty() { return err("urlParameters must be a map") }
                if portal && !g(2).is_empty() { pairs.push(format!("locale={}", url_encode(&g(2).to_text()))) }
                if !pairs.is_empty() { url.push('?'); url.push_str(&pairs.join("&")); }
                Ok(Value::text(url))
            })(),
            "a!urlforrecord" => (|| {
                let rt = id(&g(0));
                let rt = if rt == "papillon-user" {
                    if g(2).is_empty() || !g(3).is_empty() { return err("Choose a user identifier without a custom view") }
                    rt
                } else {
                    self.reg.get(&rt).filter(|o| o.kind == "recordType" && self.can(o) >= Level::Viewer)
                        .ok_or_else(|| ExprError::new("Choose a record type"))?.uuid.clone()
                };
                let tempo = g(1).to_text().eq_ignore_ascii_case("TEMPO");
                let base = if tempo { format!("{}/suite/records", self.app.cfg.get("server.url").trim_end_matches('/')) }
                    else { format!("{}/record", self.page_url("site", &g(1))?) };
                let list = format!("{base}/{}", url_encode(&rt));
                if g(2).is_empty() {
                    if !tempo { return err("Choose a record identifier for a site page") }
                    return Ok(Value::list(vec![Value::text(list)]))
                }
                let view = if g(3).is_empty() { String::new() } else { format!("/{}", url_encode(&g(3).to_text())) };
                Ok(Value::list(g(2).items().iter().map(|v| Value::text(format!("{list}/{}{view}", url_encode(&oid(v))))).collect()))
            })(),
            "a!urlfortask" => {
                let base = self.app.cfg.get("server.url").trim_end_matches('/').to_string();
                let url = |v: &Value| v.int().map_or(Value::Null, |n| Value::text(format!("{base}/suite/tasks/{n}")));
                Ok(match g(0) { Value::List(l) => Value::list(l.iter().map(url).collect()), v => url(&v) })
            }
            "a!groupsbyname" => Ok(Value::list(self.reg.of("group").iter().filter(|o| o.name.eq_ignore_ascii_case(&g(0).to_text())).map(|o| Value::obj("group", &o.uuid)).collect())),
            "topeople" => Ok(g(0)),
            "a!doesdocumentexist" => (|| {
                let key = id(&g(0));
                let exists = if let Some(o) = self.reg.get(&key) { o.kind == "document" } else {
                    self.c.borrow_mut().query_opt("select 1 from pp_document where id=$1", &[&key]).map_err(records::db)?.is_some()
                };
                Ok(Value::Bool(exists && crate::http::can_download(self, &key).map_err(x)?))
            })(),
            "a!doesuserexist" => self.system("isusernametaken", &[Value::text(id(&g(0)))])?,
            "a!isuseractive" => self.system("isuseractive", a)?,
            "isusernametaken" => self.c.borrow_mut().query_opt("select 1 from pp_user where lower(username)=lower($1)", &[&g(0).to_text()]).map(|r| Value::Bool(r.is_some())).map_err(records::db),
            "supervisor" => self.c.borrow_mut().query_opt("select supervisor from pp_user where lower(username)=lower($1)", &[&id(&g(0))])
                .map_err(records::db).map(|r| r.and_then(|row| row.get::<_,Option<String>>(0)).filter(|s| !s.is_empty())
                    .map_or(Value::Null, |s| Value::obj("user", &s))),
            "a!userrecordidentifier" => (|| {
                let mut out = vec![];
                for user in g(0).items() {
                    let row = self.c.borrow_mut().query_opt("select username from pp_user where active and lower(username)=lower($1)", &[&id(&user)])
                        .map_err(records::db)?.ok_or_else(|| x("Unknown user"))?;
                    out.push(Value::map([("recordType".into(), Value::obj("recordType", "papillon-user")),
                        ("identifier".into(), Value::text(row.get::<_, String>(0)))].into()));
                }
                Ok(Value::list(out))
            })(),
            "a!documentfolderforrecordtype" => self.record_folder(&g(0)).map(|o| Value::obj("folder", &format!("record:{}", o.uuid))),
            "xpathdocument" | "xpathsnippet" => (|| {
                let single = name == "xpathdocument";
                let bytes = if single { crate::office::input(self, &g(0)).map_err(x)?.1 }
                    else { g(0).to_text().into_bytes() };
                if bytes.len() > 16 << 20 { return err("XML exceeds 16 MiB") }
                // Reject DTDs before the database XML parser sees the document.
                let doc = crate::office::xml(&bytes).map_err(x)?;
                let xml = std::str::from_utf8(&bytes).map_err(x)?;
                let mut prefix = g(2).to_text();
                if prefix.is_empty() { prefix = "ns".into() }
                let uri = doc.root_element().lookup_namespace_uri(Some(&prefix))
                    .or_else(|| doc.root_element().default_namespace()).unwrap_or("");
                let path = g(1).to_text();
                let path = if single { format!("string({path})") } else { path };
                // A costly path over a large document stops after five seconds, keeping a stricter operator limit
                let mut c = self.c.borrow_mut();
                let old: String = c.query_one("select current_setting('statement_timeout')", &[]).map_err(records::db)?.get(0);
                c.query_one("select set_config('statement_timeout', coalesce(least(nullif(setting::int,0),5000),5000)::text,true) from pg_settings where name='statement_timeout'", &[]).map_err(records::db)?;
                let rows = c.query("select node::text from unnest(xpath($1,xmlparse(document $2::text),
                    case when $4::text='' then array[]::text[] else array[[$3::text,$4]] end)) as results(node) limit 10001",
                    &[&path, &xml, &prefix, &uri]);
                if rows.is_ok() { c.query_one("select set_config('statement_timeout',$1,true)", &[&old]).map_err(records::db)?; }
                drop(c);
                let rows = rows.map_err(records::db)?;
                if rows.len() > 10000 { return err("Too many XPath results") }
                let mut values = vec![];
                for row in rows {
                    // PostgreSQL serializes both text and element nodes as XML.
                    let node = row.get::<_,String>(0);
                    let fragment = format!("<result>{node}</result>");
                    // A prefixed element can arrive without its namespace declaration: then keep the markup
                    values.push(Value::text(match crate::office::xml(fragment.as_bytes()) { Ok(tree) => tree.descendants().filter(|n| n.is_text()).filter_map(|n| n.text()).collect::<String>(), Err(_) => node }));
                }
                Ok(if single { values.pop().unwrap_or(Value::Null) } else { Value::list(values) })
            })(),
            "getexcelsheetnames" | "getexcelsheetcount" => crate::excel::sheet_names(self, &g(0), name=="getexcelsheetcount").map_err(x),
            "readtextfromfile" | "hashdocument" | "documenttobase64" | "encodebase64document" => (|| {
                use base64::Engine;
                use sha2::{Digest, Sha256, Sha512};
                let (ext, bytes) = crate::office::input(self, &g(0)).map_err(x)?;
                Ok(Value::text(match name {
                    "hashdocument" => match g(1).to_text().to_lowercase().replace('-', "").as_str() {
                        "" | "sha256" => format!("{:x}", Sha256::digest(&bytes)),
                        "sha512" => format!("{:x}", Sha512::digest(&bytes)),
                        _ => return err("Choose SHA-256 or SHA-512"),
                    },
                    "readtextfromfile" if matches!(ext.as_str(),"csv"|"tsv") => crate::excel::delimited::decode(&bytes,"").map_err(x)?,
                    "readtextfromfile" => {
                        decode_text(&bytes).ok_or_else(|| ExprError::new("Expected UTF-8 text, or UTF-16 with a byte order mark"))?
                    }
                    _ => base64::engine::general_purpose::STANDARD.encode(bytes),
                }))
            })(),
            "readexcelcellbyname" => crate::excel::named_cell(self,a).map_err(x),
            "readexcelsheet" | "readexcelsheetpaging" => crate::excel::read(self, a, name.ends_with("paging")).map_err(x),
            "document" => {
                let d = id(&g(0));
                if let Some(o) = self.reg.get(&d).filter(|o| o.kind == "document") { let (n, e) = (o.name.clone(), o.data["file"].as_str().unwrap_or("").rsplit('.').next().unwrap_or("").to_string()); return Some(Ok(match g(1).to_text().to_lowercase().as_str() { "extension" => Value::text(e), "id" => Value::text(&o.uuid), "folder" | "folderid" => o.parent.as_deref().map_or(Value::Null, |p| Value::obj("folder", p)), "description" => if self.can(&o) < crate::auth::Level::Viewer { Value::Null } else { Value::text(&o.description) }, _ => Value::text(n) })) }
                if g(1).to_text().eq_ignore_ascii_case("description") {
                    return Some(crate::http::can_download(self, &d).map_err(x).and_then(|allowed| {
                        if !allowed { return Ok(Value::Null) }
                        self.c.borrow_mut().query_opt("select description from pp_document where id=$1", &[&d]).map_err(records::db)
                            .map(|row| row.map_or(Value::Null, |r| Value::text(r.get::<_, String>(0))))
                    }))
                }
                self.c.borrow_mut().query_opt("select name,ext,size,folder from pp_document where id=$1 and (portal_screen is null or portal_screen=$3 or portal_screen=(select portal_screen from pp_process where id=$2))", &[&d, &self.pid.get(), &*self.portal_screen.borrow()]).map_err(records::db).map(|r| r.map_or(Value::Null, |r| match g(1).to_text().to_lowercase().as_str() { "extension" => Value::text(r.get::<_, String>(1)), "size" => Value::Int(r.get(2)), "folder" | "folderid" => r.get::<_, Option<String>>(3).map_or(Value::Null, |p| Value::obj("folder", &p)), _ => Value::text(r.get::<_, String>(0)) }))
            }
            _ => return None,
        })
    }
}
fn integration_outputs(response: &Value) -> Fields {
    ["Success", "Result", "Error", "ConnectedSystem"].into_iter()
        .map(|k| (k.into(), response.field(k).cloned().unwrap_or(Value::Null))).collect()
}

#[test]
fn failed_integration_keeps_the_system_reference() {
    let response = Value::from_json(&json!({"success":false,"error":{"message":"HTTP 503"},
        "connectedSystem":{"$obj":"connectedSystem","id":"warehouse"}}));
    let out = integration_outputs(&response);
    assert!(!out["Success"].truthy());
    assert_eq!(out["ConnectedSystem"].to_text(), "warehouse");
    assert_eq!(out["Error"].field("message").unwrap().to_text(), "HTTP 503");
    assert!(out["Result"].is_null());
}

// The expression returns a model address. Outgoing SMTP still uses the
// administrator's approved sender, and inbound routing is configured separately.
fn model_address(model: &str, sender: &str) -> R<String> {
    let domain = sender.trim().trim_end_matches('>').rsplit_once('@').map(|(_, domain)| domain);
    let Some(domain) = domain.filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))) else {
        return err("Configure an email address in smtp.from")
    };
    if model.is_empty() || model.len() > 48 || !model.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')) {
        return err("Invalid process model identifier for email")
    }
    Ok(format!("processmodeluuid{model}@{domain}"))
}

#[test]
fn process_model_addresses_use_the_local_domain() {
    assert_eq!(model_address("a-123", "Sender <no-reply@example.test>").unwrap(), "processmodeluuida-123@example.test");
    assert!(model_address("bad@other", "test@example.test").is_err());
    assert!(model_address("good", "missing").is_err());
}

// Check before trimming, including addresses expanded from directory entries.
fn mailbox(address: &str) -> R<&str> {
    let t = address.trim();
    if address.chars().any(char::is_control) || t.contains([',',';','<','>',' ']) || t.matches('@').count() != 1
        || t.starts_with('@') || t.ends_with('@') || t.len() > 254 {
        let shown: String = t.chars().filter(|c| !c.is_control()).take(80).collect();
        return err(format!("{shown} isn't one email address"))
    }
    Ok(t)
}

#[test]
fn one_mailbox() {
    assert_eq!(mailbox(" me@example.org ").unwrap(), "me@example.org");
    for bad in ["me@example.org\n", "\ryou@example.org", "me@example.org\r\nBcc: test@example.org", "a@b,c@d"] {
        assert!(mailbox(bad).is_err());
    }
}

fn merge_attributes(attrs: &mut J, defined: &[J], changes: &Fields) -> R<()> {
    let current = attrs.as_object_mut().ok_or_else(|| x("This group has no attributes"))?;
    if changes.is_empty() { return err("Specify the attributes to change") }
    let mut seen = std::collections::HashSet::new();
    for (key, value) in changes {
        let name = defined.iter().filter_map(|a| a["name"].as_str()).find(|n| n.eq_ignore_ascii_case(key))
            .ok_or_else(|| x(format!("The group's type has no attribute named {key}")))?;
        if !seen.insert(name) { return err(format!("Specify {name} only once")) }
        let text = match value {
            Value::Date(d) => d.to_string(),
            Value::Bool(b) => b.to_string(),
            Value::Map(_) | Value::Typed(..) | Value::List(_) => return err(format!("Choose one value for {name}")),
            _ => value.to_text(),
        };
        current.retain(|k,_| (!text.is_empty() && k == name) || !k.eq_ignore_ascii_case(name));
        if !text.is_empty() { current.insert(name.into(), J::String(text)); }
    }
    Ok(())
}

#[test]
fn update_named_attributes_only() {
    let mut attrs = json!({"Colour":"red","Owner":"Ann","Active":"true"});
    let defined = [json!({"name":"Active"}),json!({"name":"Colour"})];
    let changes = [("colour".into(),Value::Null),("ACTIVE".into(),Value::Bool(false))].into_iter().collect();
    merge_attributes(&mut attrs,&defined,&changes).unwrap();
    assert_eq!(attrs,json!({"Owner":"Ann","Active":"false"}));
    assert!(merge_attributes(&mut attrs,&[],&changes).is_err());
}

/// A response's text in the encoding it declares. Many older systems still send Latin-1.
fn response_text(b: &[u8], charset: &str) -> String {
    if let Some(t) = decode_text(b) { return t }
    if !matches!(charset, "iso-8859-1" | "latin1" | "us-ascii" | "windows-1252") { return String::from_utf8_lossy(b).into_owned() }
    windows_1252(b)
}
pub(crate) fn windows_1252(b: &[u8]) -> String {
    // Browsers read all of these as Windows-1252, which has printable characters where Latin-1 has control codes
    const HIGH: &str = "€\u{81}‚ƒ„…†‡ˆ‰Š‹Œ\u{8d}Ž\u{8f}\u{90}‘’“”•–—˜™š›œ\u{9d}žŸ";
    b.iter().map(|&x| if (0x80..0xA0).contains(&x) { HIGH.chars().nth(x as usize - 0x80).unwrap_or('\u{fffd}') } else { x as char }).collect()
}
#[test]
fn older_encodings_of_responses() {
    assert_eq!(response_text(b"Caf\xE9 \x80\x9F", "iso-8859-1"), "Café €Ÿ");
    assert_eq!(response_text("Café".as_bytes(), "iso-8859-1"), "Café");
    assert_eq!(response_text(b"Caf\xE9", "utf-8"), "Caf\u{fffd}");
}
pub(crate) fn decode_text(bytes: &[u8]) -> Option<String> {
    let utf16 = |rest: &[u8], le: bool| -> Option<String> {
        if rest.len() % 2 != 0 { return None }
        let units = rest.chunks_exact(2).map(|c| if le { u16::from_le_bytes([c[0], c[1]]) } else { u16::from_be_bytes([c[0], c[1]]) });
        char::decode_utf16(units).collect::<Result<String, _>>().ok()
    };
    match bytes {
        // UTF-32 starts with the UTF-16 mark followed by two zero bytes
        [0xFF, 0xFE, 0, 0, ..] => None,
        [0xFF, 0xFE, rest @ ..] => utf16(rest, true),
        [0xFE, 0xFF, rest @ ..] => utf16(rest, false),
        _ => { let t = std::str::from_utf8(bytes).ok()?; Some(t.strip_prefix('\u{feff}').unwrap_or(t).to_string()) }
    }
}

#[test]
fn text_files_in_utf8_or_marked_utf16() {
    assert_eq!(decode_text(b"\xEF\xBB\xBFcaf\xC3\xA9").as_deref(), Some("café"));
    assert_eq!(decode_text(&[0xFF, 0xFE, b'h', 0, 0xE9, 0]).as_deref(), Some("hé"));
    assert_eq!(decode_text(&[0xFE, 0xFF, 0, b'h', 0, 0xE9]).as_deref(), Some("hé"));
    assert_eq!(decode_text(&[0xFF, 0xFE, b'h']), None);
    assert_eq!(decode_text(&[0xFF, 0xFE, 0x00, 0xD8, b'a', 0]), None);
    assert_eq!(decode_text(b"caf\xE9"), None);
    assert_eq!(decode_text(&[0xFF, 0xFE, 0, 0, b'h', 0, 0, 0]), None);
}

fn document_lock(owner: Option<&str>, user: &str, admin: bool, lock: bool) -> R<()> {
    if owner.is_some_and(|who| !who.eq_ignore_ascii_case(user)) && (lock || !admin) {
        return err("This document is locked by another user")
    }
    Ok(())
}

#[test]
fn only_owner_or_admin_releases_a_lock() {
    assert!(document_lock(Some("Ann"),"ann",false,false).is_ok());
    assert!(document_lock(Some("Ann"),"ben",false,false).is_err());
    assert!(document_lock(Some("Ann"),"ben",true,false).is_ok());
    assert!(document_lock(Some("Ann"),"ben",true,true).is_err());
}

fn oid(v: &Value) -> String { if let Value::Obj(o) = v { o.id.clone() } else { v.to_text() } }
impl PHost<'_> {
    pub(crate) fn record_folder(&self, rt: &Value) -> R<Obj> {
        let o = self.readable_record(rt)?;
        if !o.data["fields"].as_array().into_iter().flatten().any(|f|
            records::short(f["type"].as_str().unwrap_or("")).eq_ignore_ascii_case("document")) {
            return err("Choose a record type with a Document field")
        }
        Ok(o)
    }
    /// A folder from a package (or a knowledge centre), or one made while running.
    pub(crate) fn can_add_to(&self, id: &str, document: bool) -> R<()> {
        let allowed = if let Some(rt) = id.strip_prefix("record:") {
            document && self.can(&self.record_folder(&Value::text(rt))?) >= Level::Editor
        } else if let Some(o) = self.reg.get(id) {
            matches!(o.kind.as_str(), "folder" | "knowledgeCenter" | "communityKnowledgeCenter" | "documentFolder")
                && self.can(&o) >= Level::Editor
        } else {
            let row = self.c.borrow_mut().query_opt("select created_by from pp_folder where id=$1 for key share", &[&id]).map_err(records::db)?;
            match row {
                None => false,
                Some(r) if self.ours(r.get(0))? => true,
                // Related processes may file documents without running the
                // whole step as the administrator who saved this version.
                Some(_) if document => match self.model_designer()? {
                    Some(by) => self.c.borrow_mut().query_opt("select 1 from pp_user where lower(username)=lower($1) and active and role='admin'", &[&by]).map_err(records::db)?.is_some(),
                    None => false,
                },
                Some(_) => false,
            }
        };
        if !allowed { return err("Choose a folder you can add to") }
        Ok(())
    }
    fn create_folder(&self, name: &str, parent: Option<&Value>) -> R<Value> {
        let name = folder_name(name)?;
        let parent = parent.map(oid);
        if let Some(p) = &parent { self.can_add_to(p, false)? }
        let id = format!("f-{}", &crate::auth::token()[..20]);
        self.c.borrow_mut().execute("insert into pp_folder(id,name,parent,created_by) values ($1,$2,$3,$4)", &[&id, &name, &parent, &self.user.username]).map_err(records::db)?;
        Ok(Value::obj("folder", &id))
    }
    /// Folders made while running can be renamed, moved and deleted by whoever made them. Those that packages bring are part of the design.
    fn made_folder(&self, id: &str) -> R<String> {
        if self.reg.get(id).is_some() || id.starts_with("record:") { return err("Folders that come with an application can't be changed by a process") }
        let by = self.c.borrow_mut().query_opt("select created_by from pp_folder where id=$1 for update", &[&id]).map_err(records::db)?.map(|r| r.get::<_, String>(0));
        let Some(by) = by else { return err("This folder doesn't exist") };
        if !self.ours(&by)? { return err("A process can only change folders made by whoever runs it or started it") }
        Ok(id.to_string())
    }
    fn move_folder(&self, id: &str, to: &str) -> R<()> {
        // One move at a time, so two crossing moves can't put each folder inside the other
        self.c.borrow_mut().execute("select pg_advisory_xact_lock(hashtext('papillon folder moves'))", &[]).map_err(records::db)?;
        let id = self.made_folder(id)?;
        self.can_add_to(to, false)?;
        let inside = self.c.borrow_mut().query_opt("with recursive up(id,parent) as (select id,parent from pp_folder where id=$1
            union select f.id,f.parent from pp_folder f join up on f.id=up.parent) select 1 from up where id=$2", &[&to, &id]).map_err(records::db)?.is_some();
        if inside { return err("A folder can't move into itself or a folder inside it") }
        self.c.borrow_mut().execute("update pp_folder set parent=$2 where id=$1", &[&id, &to]).map_err(records::db)?;
        Ok(())
    }
    /// Only uploaded documents move or go. Documents that packages bring are part of the design.
    fn uploaded(&self, d: &Value) -> R<String> {
        let id = oid(d);
        if self.reg.get(&id).is_some() { return err("Documents that come with an application can't be moved or deleted by a process") }
        let by = self.c.borrow_mut().query_opt("select created_by from pp_document where id=$1 and portal_screen is null", &[&id]).map_err(records::db)?.map(|r| r.get::<_, String>(0));
        let Some(by) = by else { return err("This document doesn't exist") };
        if !self.ours(&by)? { return err("A process can only move or delete documents uploaded by whoever runs it or started it") }
        self.same_visitor(&id)?;
        Ok(id)
    }
    /// Another visitor's file acting as the same service account isn't this portal screen's or process's to change.
    fn same_visitor(&self, id: &str) -> R<()> {
        if let (Some(from), Some(here)) = (crate::http::portal_origin(self, id).map_err(x)?, crate::http::portal_here(self).map_err(x)?) {
            if from != here { return err("This document doesn't exist") }
        }
        Ok(())
    }
    /// Whether something made by `by` is this process's to change: an administrator runs it, or `by` is whoever runs it or started it.
    pub(crate) fn ours(&self, by: &str) -> R<bool> {
        if self.user.admin() || by.eq_ignore_ascii_case(&self.user.username) { return Ok(true) }
        let pid = self.pid.get();
        Ok(pid != 0 && self.c.borrow_mut().query_opt("select 1 from pp_process where id=$1 and lower(initiator)=lower($2)", &[&pid, &by]).map_err(records::db)?.is_some())
    }
    fn move_document(&self, d: &Value, to: &Value) -> R<()> {
        let to = oid(to);
        self.can_add_to(&to, true)?;
        for x in d.items() { let id = self.uploaded(&x)?; self.c.borrow_mut().execute("update pp_document set folder=$2 where id=$1", &[&id, &to]).map_err(records::db)?; }
        Ok(())
    }
    fn lock_document(&self, id: &str, lock: bool) -> R<()> {
        self.same_visitor(id)?;
        let mut c = self.c.borrow_mut();
        let row = c.query_opt("select created_by,locked_by from pp_document where id=$1 and portal_screen is null for update", &[&id])
            .map_err(records::db)?.ok_or_else(|| x("Choose an existing document"))?;
        let user = &self.user.username;
        let allowed = if let Some(o) = self.reg.get(id) {
            o.kind == "document" && self.user.designer() && self.can(&o) >= Level::Editor
                && c.query_opt("select 1 from pp_object where uuid=$1 and not deleted", &[&id]).map_err(records::db)?.is_some()
        } else {
            (self.user.admin() || user.eq_ignore_ascii_case(row.get(0)))
                && c.query_opt("select 1 from pp_object where uuid=$1", &[&id]).map_err(records::db)?.is_none()
        };
        if !allowed { return err("You can't change the lock on this document") }
        document_lock(row.get(1), user, self.user.admin(), lock)?;
        c.execute("update pp_document set locked_by=$2 where id=$1", &[&id,&lock.then_some(user)]).map_err(records::db)?;
        Ok(())
    }
    fn delete_document(&self, d: &Value) -> R<()> { let id = self.uploaded(d)?; self.c.borrow_mut().execute("delete from pp_document where id=$1", &[&id]).map_err(records::db)?; Ok(()) }
    /// Only folders made while running can be deleted. Without DeleteChildren, the folder must be empty.
    fn delete_folder(&self, id: &str, children: bool, depth: u32) -> R<()> {
        if depth > 100 { return err("These folders are nested too deeply to delete") }
        if self.reg.get(id).is_some() { return err("Folders that come with an application can't be deleted by a process") }
        let by = self.c.borrow_mut().query_opt("select created_by from pp_folder where id=$1 for update", &[&id]).map_err(records::db)?.map(|r| r.get::<_, String>(0));
        let Some(by) = by else { return err("This folder doesn't exist") };
        if !self.ours(&by)? { return err("A process can only delete folders made by whoever runs it or started it") }
        let subs: Vec<String> = self.c.borrow_mut().query("select id from pp_folder where parent=$1", &[&id]).map_err(records::db)?.iter().map(|r| r.get(0)).collect();
        let docs: i64 = self.c.borrow_mut().query_one("select count(*) from pp_document where folder=$1", &[&id]).map_err(records::db)?.get(0);
        if !children && (docs > 0 || !subs.is_empty()) { return err("This folder isn't empty. Set DeleteChildren to delete what's in it too") }
        for s in subs { self.delete_folder(&s, true, depth + 1)? }
        // On a screen or in a portal, emptying a folder needs the same rights as deleting each file in it
        if self.pid.get() == 0 || crate::http::portal_here(self).map_err(x)?.is_some() {
            let files: Vec<String> = self.c.borrow_mut().query("select id from pp_document where folder=$1 for update", &[&id]).map_err(records::db)?.iter().map(|r| r.get(0)).collect();
            for f in files { self.uploaded(&Value::obj("document", f))?; }
        }
        let mut c = self.c.borrow_mut();
        c.execute("delete from pp_document where folder=$1", &[&id]).map_err(records::db)?;
        c.execute("delete from pp_folder where id=$1", &[&id]).map_err(records::db)?;
        Ok(())
    }
    /// Runs the process model standing in for a plug-in step. It gets the step's inputs by name, must finish
    /// without waiting, and its variables become the step's results.
    fn send_message(&self, args: &Fields) -> R<i64> {
        // proc::send_message counts actual starts and nesting in this transaction.
        // self.depth counts savepoints, including ordinary step execution.
        let model = self.reg.get(&arg(args, "processModel").to_text())
            .filter(|o| o.kind == "processModel" && self.can(o) >= Level::Viewer)
            .ok_or_else(|| ExprError::new("Choose a process model you can access"))?;
        crate::proc::send_message(self, &model.uuid, &arg(args, "correlation").to_text(), arg(args, "body")).map_err(x)
    }
    fn plugin_step(&self, kind: &str, a: &Fields) -> R<Fields> {
        let none = || err(format!("The “{}” step isn't supported yet ({kind}). Configure a step stand-in under Plug-ins that finishes without waiting.", papillon_process::model::kind_label(kind)));
        let Some(id) = self.c.borrow_mut().query_opt("select target from pp_plugin where name=$1 and kind='step'", &[&kind]).map_err(records::db)?.map(|r| r.get::<_, String>(0)) else { return none() };
        let o = self.reg.get(&id).filter(|o| o.kind == "processModel").ok_or_else(|| ExprError::new(format!("The stand-in for the {kind} step no longer exists")))?;
        let outer = self.pid.get();
        // Whoever edits the stand-in doesn't get the rights of the designer this step runs as
        let own = self.runner.clone().map(|u| self.scoped(self.reg.clone(), u));
        let r = crate::proc::start(own.as_ref().unwrap_or(self), &o, a, None).map_err(x);
        self.pid.set(outer);
        match r?.finished { Some(f) => Ok(f), None => err(format!("{}, the stand-in for the {kind} step, has to finish without waiting for a person or a timer", o.name)) }
    }
    /// Steps that change accounts, groups or constants. They run with the rights of whoever moves the process on, an
    /// administrator retrying it, say, so the model must also be one an administrator saved. Otherwise a designer
    /// could build a model that does admin things and wait for an admin to run it.
    fn admin_only(&self, what: &str) -> R<()> {
        if !self.user.admin() { return err(format!("Only administrators can {what}")) }
        let pid = self.pid.get();
        if pid == 0 { return err(format!("Only process models can {what}, so that an administrator has saved what does it")) }
        let ok = self.c.borrow_mut().query_opt("select 1 from pp_process p cross join lateral (select o.updated_by as by from pp_object o where o.uuid=p.model and o.version=p.model_version union all select v.by from pp_object_version v where v.uuid=p.model and v.version=p.model_version limit 1) w left join pp_user u on lower(u.username)=lower(w.by) where p.id=$1 and (w.by='system' or (u.role='admin' and u.active))", &[&pid]).map_err(records::db)?.is_some();
        if ok { Ok(()) } else { err(format!("Only process models last saved by an administrator can {what}")) }
    } }

impl ProcHost for PHost<'_> {
    fn designer(&self) -> R<Box<dyn ProcHost + '_>> {
        let name = self.model_designer()?.ok_or_else(|| ExprError::new("Missing process model version"))?;
        let user = auth::load(&mut self.c.borrow_mut(), &name).map_err(x)?
            .ok_or_else(|| ExprError::new(format!("Process designer {name} is missing or inactive")))?;
        let mut h = self.scoped(self.reg.clone(), user);
        h.runner = Some(self.user.clone());
        Ok(Box::new(h))
    }
    fn checkpoint(&self, s: &papillon_process::State, _: &Fields) {
        // A later step of this run may send the message an earlier one waits for, and senders look in the database
        if !s.tokens.iter().any(|t| t.state == "message") { return }
        let saved = serde_json::to_value(s).map_err(anyhow::Error::from)
            .and_then(|s| Ok(self.c.borrow_mut().execute("update pp_process set state=$2 where id=$1", &[&self.pid.get(), &s])?));
        if let Err(e) = saved { self.app.log.error(&format!("process {}: {e:#}", self.pid.get())) }
    }
    fn run_step(&self, step: &mut dyn FnMut() -> R<bool>) -> R<bool> { self.step(step) }
    #[cfg(not(target_arch = "wasm32"))]
    fn run_node(&self, model: &str, node: i64, step: &mut dyn FnMut() -> R<bool>) -> R<bool> {
        crate::trace::run(crate::trace::Work::Step(model, node), || self.run_step(step))
    }
    fn create_task(&self, t: TaskSpec) -> R<()> {
        let mut c = self.c.borrow_mut();
        let id: i64 = c.query_one("insert into pp_task(process,token,node,name,inputs,deadline,notify,priority) values ($1,$2,$3,$4,$5,$6,$7,$8) returning id", &[&self.pid.get(), &t.token, &t.node, &t.name, &Value::map(t.inputs).to_storage(), &t.deadline.map(|d| d.and_utc()), &t.notify, &(t.priority as i32)]).map_err(records::db)?.get(0);
        let mut people = 0;
        let mut group = false;
        for a in t.assignees {
            // Plain text can name a user or a group
            let (k, i) = self.task_assignee(&a);
            group |= k == "group";
            people += c.execute("insert into pp_task_assignee values ($1,$2,$3) on conflict do nothing", &[&id, &k, &i]).map_err(records::db)?;
        }
        drop(c);
        if (group || people > 1) && self.reopening == Some((self.pid.get(), t.node)) { return Ok(()) }
        self.assignment_mail(id, &t.name)
    }
    fn set_escalation(&self, token: i64, index: usize, due: chrono::NaiveDateTime) -> R<()> { self.c.borrow_mut().execute("insert into pp_job(kind,payload,run_at) values ('escalation',$1,$2)", &[&json!({ "process": self.pid.get(), "token": token, "index": index }), &due.and_utc()]).map_err(records::db)?; Ok(()) }
    fn escalate(&self, token: i64, reassign: Vec<Value>, email: Vec<Value>, message: String, priority: Option<i64>) -> R<()> {
        let r = self.c.borrow_mut().query_opt("select id,name,coalesce(deadline <= now(), false) from pp_task where process=$1 and token=$2 and status in ('assigned','accepted') order by id desc limit 1 for update", &[&self.pid.get(), &token]).map_err(records::db)?;
        let Some(r) = r else { return Ok(()) };
        let (id, name): (i64, String) = (r.get(0), r.get(1));
        if let Some(p) = priority { self.c.borrow_mut().execute("update pp_task set priority=$2 where id=$1", &[&id, &(p as i32)]).map_err(records::db)?; }
        if !reassign.is_empty() {
            let mut c = self.c.borrow_mut();
            c.execute("delete from pp_task_assignee where task=$1", &[&id]).map_err(records::db)?;
            // Back in the new people's lists, for anyone to accept
            c.execute("update pp_task set status='assigned',owner=null,return_groups='{}',pool=null where id=$1", &[&id]).map_err(records::db)?;
            for a in &reassign {
                let (k, i) = self.task_assignee(a);
                c.execute("insert into pp_task_assignee values ($1,$2,$3) on conflict do nothing", &[&id, &k, &i]).map_err(records::db)?;
            }
            drop(c);
            self.assignment_mail(id, &name)?;
        }
        let subject = if r.get::<_, bool>(2) { "Overdue" } else { "Reminder" };
        if !email.is_empty() { self.task_mail(id, &email, &format!("{subject}: {name}"), if message.is_empty() { "This task is waiting for someone to finish it." } else { &message })?; }
        Ok(())
    }
    fn set_timer(&self, token: i64, due: chrono::NaiveDateTime) -> R<()> { self.c.borrow_mut().execute("insert into pp_job(kind,payload,run_at) values ('timer',$1,$2)", &[&json!({ "process": self.pid.get(), "token": token }), &due.and_utc()]).map_err(records::db)?; Ok(()) }
    fn set_delay(&self, token: i64, due: chrono::NaiveDateTime) -> R<()> { self.c.borrow_mut().execute("insert into pp_job(kind,payload,run_at) values ('delay',$1,$2)", &[&json!({ "process": self.pid.get(), "token": token }), &due.and_utc()]).map_err(records::db)?; Ok(()) }
    fn start_sub(&self, model: &str, inputs: Fields, asynchronous: bool, token: i64) -> R<Started> {
        let o = self.reg.get(model).filter(|o| o.kind == "processModel").ok_or_else(|| ExprError::new("The subprocess's model isn't here"))?;
        self.may_use(&o)?;
        crate::proc::start(self, &o, &inputs, (!asynchronous).then_some((self.pid.get(), token))).map_err(x)
    }
    fn smart_service(&self, kind: &str, a: &Fields) -> R<Fields> { self.wrote.set(true);
        let f = |v: Vec<(&str, Value)>| v.into_iter().map(|(k, v)| (k.to_string(), v)).collect::<Fields>();
        let k = crate::plugins::step(kind).unwrap_or_else(|| kind.rsplit(".smart-services.").next().unwrap_or(kind));
        let pause = !arg(a, "PauseOnError").is_null() && !arg(a, "PauseOnError").truthy();
        let r = self.step(|| Ok(match k {
            "internal3.write_records_to_source" | "internal3.write_records_to_source_23r3" => {
                let rows = arg(a, "Records");
                let updated = if arg(a, "PapillonInsertOnly").truthy() {
                    let Value::Typed(id, _) = rows else { return err("Create requires one typed record") };
                    let table = self.record_table(&Value::obj("recordType", &**id))?;
                    Value::list(self.insert_rows(&table, rows)?)
                } else { self.write(rows, Some(arg(a, "RecordType")))? };
                if arg(a, "CaptureEvents").truthy() { self.capture_events(a, &updated)?; }
                f(vec![("RecordsUpdated", updated), ("ErrorOccurred", Value::Bool(false))])
            },
            "internal3.delete_records_from_source" | "internal3.delete_records_from_source_23r4" => f(vec![("CountOfRecordsDeleted", Value::Int(self.delete(arg(a, "Records"))?)), ("ErrorOccurred", Value::Bool(false))]),
            "write-to-data-store" => {
                let t = self.entity(arg(a, "DataStoreEntity"))?;
                // Imported models may name the single dynamic input after the entity.
                let v = if a.keys().any(|k| k.eq_ignore_ascii_case("ValueToStore")) { arg(a, "ValueToStore") } else {
                    let mut dynamic = a.iter().filter(|(k, _)| !matches!(k.to_ascii_lowercase().as_str(),
                        "datastoreentity" | "storedvalues" | "pauseonerror" | "erroroccurred" | "errormessage"));
                    let value = dynamic.next().map(|(_, v)| v).unwrap_or(&Value::Null);
                    if dynamic.next().is_some() { return err("Choose one value to store") }
                    value
                };
                if v.items().is_empty() { return err("Choose a value to store") }
                f(vec![("StoredValues", Value::list(self.store_rows(&t, v)?)), ("ErrorOccurred", Value::Bool(false))])
            }
            "delete-from-data-store" => { for d in arg(a, "DataToDelete").flattened()? { let t = self.entity(d.field("entity").unwrap_or(&Value::Null))?; records::delete(&mut **self.c.borrow_mut(), &self.reg, &t, d.field("data").unwrap_or(&Value::Null), &self.user.username)?; } f(vec![]) }
            "internal3.integration" => {
                let o = self.reg.get(&arg(a, "Integration").to_text()).ok_or_else(|| ExprError::new("Choose an integration to call"))?;
                integration_outputs(&self.integration(&o, a)?)
            }
            "internal.sendemail" | "internal.sendemail2" | "internal3.sendemail3" => {
                let body = ["BodyHTML", "RuntimeBodyTemplate", "BodyTemplate", "BodyText"].iter()
                    .map(|k| arg(a, k)).find(|v| !v.is_empty()).cloned().unwrap_or(Value::Null);
                let (body, html) = if matches!(&body, Value::Obj(o) if o.kind == "document") {
                    let (ext, bytes) = crate::office::input(self, &body).map_err(x)?;
                    let (text, html) = crate::office::email_template(&ext, &bytes, a).map_err(x)?;
                    (Value::text(text), html)
                } else { (body, arg(a, "IsHTML").is_null() || arg(a, "IsHTML").truthy()) };
                self.email(arg(a, "To"), arg(a, "Subject"), &body, html, a)?;
                f(vec![])
            }
            "start-process-2" => {
                let o = self.reg.get(&arg(a, "ProcessModel").to_text()).filter(|o| o.kind == "processModel").ok_or_else(|| ExprError::new("Choose a process model to start"))?;
                self.may_use(&o)?;
                let given = arg(a, "ProcessParameters").fields().cloned().unwrap_or_default();
                let mut r = crate::proc::start(self, &o, &given, None).map_err(x)?;
                // A designer can permit starting a model without granting the runner its data.
                if self.can(&o) < Level::Viewer { r.finished = None }
                f(vec![("ProcessId", Value::Int(r.id)), ("ProcessInfo", process_info(r))])
            }
            // News: an entry on a feed, and comments on it. Viewers narrow who sees an entry; empty means everyone who can see the feed
            k if k.starts_with("post-") && k.contains("event-to-feed") => {
                let fid = oid(arg(a, "FeedId"));
                let feed = self.reg.get(&fid).filter(|o| o.kind == "tempoFeed").ok_or_else(|| ExprError::new("Choose a feed to post to"))?;
                self.may_use(&feed)?;
                let msg = arg(a, "Message").to_text();
                if msg.trim().is_empty() { return err("A feed entry needs a message") }
                let (mut users, mut groups) = (vec![], vec![]);
                for v in arg(a, "Viewers").items() { match &v { Value::Obj(o) if o.kind == "group" => groups.push(o.id.clone()), v => users.push(oid(v)) } }
                let viewers = (!users.is_empty() || !groups.is_empty()).then(|| serde_json::json!({ "users": users, "groups": groups }));
                let tags = crate::news::tags(self, &Value::list(arg(a, "RecordTags").items()).to_json())?;
                let id: i64 = self.c.borrow_mut().query_one("insert into pp_feed_entry(feed,author,message,viewers,tags,process) values ($1,$2,$3,$4,$5,nullif($6::bigint,0)) returning id", &[&feed.uuid, &self.user.username, &msg.chars().take(10000).collect::<String>(), &viewers, &tags, &self.pid.get()]).map_err(records::db)?.get(0);
                crate::news::notify(self, id, &msg.chars().take(10000).collect::<String>())?;
                f(vec![("EntryId", Value::text(id.to_string()))])
            }
            k if k.starts_with("post-comment-to-feed") => {
                let id: i64 = arg(a, "EntryId").to_text().trim().parse().map_err(|_| ExprError::new("EntryId must be the ID of a feed entry"))?;
                let msg = arg(a, "Message").to_text();
                if msg.trim().is_empty() { return err("A comment needs a message") }
                let feed: Option<String> = self.c.borrow_mut().query_opt("select feed from pp_feed_entry where id=$1", &[&id]).map_err(records::db)?.map(|r| r.get(0));
                let feed = feed.and_then(|f| self.reg.get(&f)).ok_or_else(|| ExprError::new("There is no such feed entry"))?;
                self.may_use(&feed)?;
                let c: i64 = self.c.borrow_mut().query_one("insert into pp_feed_comment(entry,author,message) values ($1,$2,$3) returning id", &[&id, &self.user.username, &msg.chars().take(10000).collect::<String>()]).map_err(records::db)?.get(0);
                crate::news::notify(self, id, &msg.chars().take(10000).collect::<String>())?;
                f(vec![("CommentId", Value::text(c.to_string()))])
            }
            "constant-update" => { self.update_constant(a)?; Fields::new() }
            "a!incrementConstant" => {
                self.admin_only("update constants")?;
                check_inputs("incrementConstant", a, &["constant"])?;
                // Held to the end of the step, so two processes counting at once get two numbers
                self.c.borrow_mut().execute("select pg_advisory_xact_lock(7271002)", &[]).map_err(records::db)?;
                let id = oid(arg(a, "Constant"));
                let old = self.c.borrow_mut().query_opt("select data->'value' from pp_object where uuid=$1 and kind='constant' and not deleted", &[&id]).map_err(records::db)?
                    .and_then(|r| r.get::<_, Option<J>>(0)).and_then(|v| v.as_i64()).ok_or_else(|| x("Choose an existing constant holding one whole number"))?;
                let new = old.checked_add(1).filter(|n| i32::try_from(*n).is_ok()).ok_or_else(|| x("The constant can't count any higher"))?;
                self.update_constant(&[("Constant".into(), arg(a, "Constant").clone()), ("NewValue".into(), Value::Int(new))].into())?;
                f(vec![("OldValue", Value::Int(old)), ("NewValue", Value::Int(new))])
            }
            // The function reads its inputs by their exact names
            "a!executeStoredProcedureOnSave" => {
                let named: Fields = a.iter().map(|(k, v)| (k.chars().take(1).flat_map(char::to_lowercase).chain(k.chars().skip(1)).collect::<String>(), v.clone())).collect();
                self.service("executestoredprocedureonsave", &named)?.fields().cloned().unwrap_or_default()
            }
            "complete-task-2" | "a!cancelProcess" | "a!moveFolder" | "a!editFolderProperties"
            | "a!exportProcessReportToExcel" | "a!exportProcessReportToCSV"
            | "a!exportDataStoreEntityToExcel" | "a!exportDataStoreEntityToCSV"
            | "a!writeToMultipleDataStoreEntities" | "a!syncRecords" => {
                let name = if k == "complete-task-2" { "completetask".into() } else { k[2..].to_ascii_lowercase() };
                self.service(&name, a)?.fields().cloned().unwrap_or_default()
            }
            "a!editGroup" | "a!deleteGroup" | "a!addAdminsToGroup" | "a!removeGroupAdmins" => {
                self.change_group(&k[2..].to_ascii_lowercase(), a)?;
                Fields::new()
            }
            "internal.19" => { self.admin_only("add people to groups")?; self.group_edit(arg(a, "Group"), arg(a, "UsersAndGroups"), false)?; f(vec![]) }
            "papillon.send-message" => f(vec![("Matched", Value::Int(self.send_message(a)?))]),
            "papillon.remove-group-members" => {
                self.admin_only("remove people from groups")?;
                let (group, members) = (arg(a, "Group"), arg(a, "UsersAndGroups"));
                self.group_edit(group, members, true)?;
                // Check after all removals. A nested group removed in this same step no longer grants membership.
                let users: Vec<_> = members.items().iter().filter(|v| !matches!(v, Value::Obj(o) if o.kind == "group")).map(oid).collect();
                let retained: Vec<String> = self.c.borrow_mut().query("with recursive sub(grp) as (
                    select $1::text union select m.member from pp_group_member m join sub s on m.grp=s.grp where m.is_group
                ) select u.username from pp_user u where u.active and lower(u.username) in (select lower(x) from unnest($2::text[]) x)
                    and exists (select 1 from pp_rule_groups(u.username,u.department,u.supervisor) g(id) join sub on sub.grp=g.id)
                    order by u.username", &[&oid(group), &users]).map_err(records::db)?.iter().map(|r| r.get(0)).collect();
                let warning = if retained.is_empty() { Value::Null } else {
                    Value::text(format!("Still in the group through a membership rule: {}", retained.join(", ")))
                };
                f(vec![("Warning", warning), ("StillMembers", Value::list(retained.iter().map(|u| Value::obj("user", u)).collect()))])
            }
            "internal2.setgroupattributes" => {
                self.admin_only("change group attributes")?;
                let id = oid(arg(a, "Group"));
                let changes = arg(a,"Attributes").fields().ok_or_else(|| x("Pass a map of group attributes"))?;
                self.set_group_attributes(&id,changes).map_err(x)?;
                let names: Vec<&str> = changes.keys().map(String::as_str).collect();
                self.audit_account("group-change", &id, &format!("attributes {}", names.join(", ")))?;
                f(vec![("Group", Value::obj("group", &id))])
            }
            "internal3.createGroup" => {
                self.admin_only("create groups")?;
                // A parent group has the new group as a member, so its members count as the parent's too
                let parent = match arg(a, "Parent_Group") { Value::Null => None, Value::Obj(o) => Some(o.id.clone()), v if v.is_empty() => None, v => Some(v.to_text()) };
                // Checked in the database: a group made earlier in this process isn't in the registry yet
                if let Some(p) = &parent { if self.c.borrow_mut().query_opt("select 1 from pp_object where uuid=$1 and kind='group' and not deleted", &[p]).map_err(records::db)?.is_none() { return err("Parent_Group isn't a group") } }
                let u = crate::studio::create(self, &serde_json::json!({ "kind": "group", "name": arg(a, "Name").to_text(), "description": arg(a, "Description").to_text() })).map_err(x)?;
                if let Some(p) = parent { self.c.borrow_mut().execute("insert into pp_group_member values ($1,$2,true) on conflict do nothing", &[&p, &u]).map_err(records::db)?; }
                f(vec![("Group", Value::obj("group", &u))])
            }
            "papillon.update-user-profile" | "papillon.change-user-groups" => {
                self.admin_only("edit user accounts")?;
                let name = oid(arg(a, "User"));
                if name.eq_ignore_ascii_case(&self.user.username) { return err("A process can't edit the account of whoever runs it") }
                let (name,_) = self.editable_account(&name)?;
                let user = Value::obj("user", &name);
                if k == "papillon.update-user-profile" {
                    let mut changes = json!({});
                    for key in ["firstName", "lastName", "email", "supervisor", "department", "zone"] {
                        let v = arg(a, key);
                        // Blank means leave it as it is, so an empty variable can't wipe someone's email
                        if !v.is_null() && !v.to_text().trim().is_empty() { changes[key] = J::String(v.to_text()); }
                    }
                    let changed = crate::admin::edit_user(&mut **self.c.borrow_mut(), &name, &changes).map_err(x)?;
                    self.audit_account("user-change", &name, &changed.unwrap_or_default())?;
                } else {
                    let add = arg(a, "AddGroups").items();
                    let remove = arg(a, "RemoveGroups").items();
                    let ids: std::collections::HashSet<_> = add.iter().map(oid).collect();
                    if remove.iter().any(|g| ids.contains(&oid(g))) { return err("A group can't be added and removed together") }
                    for g in &add { self.group_edit(g, &user, false)? }
                    for g in &remove { self.group_edit(g, &user, true)? }
                }
                f(vec![("User", user)])
            }
            "papillon.generate-docx" | "papillon.generate-pdf" | "papillon.generate-text" => {
                let ext = if k == "papillon.generate-docx" { "docx" } else { "pdf" };
                let folder = arg(a, "Folder");
                let dest = (!folder.is_empty()).then(|| oid(folder));
                if let Some(id) = &dest { self.can_add_to(id, true)? }
                let doc = if k == "papillon.generate-text" {
                    crate::office::generate_text(self, &arg(a, "Name").to_text(), dest.as_deref(), arg(a, "Template"), arg(a, "Data"))
                } else { crate::office::generate(self, ext, &arg(a, "Name").to_text(), dest.as_deref(),
                    arg(a, "Template"), arg(a, "Data"), arg(a, "Interface")) }.map_err(x)?;
                f(vec![("NewDocument", doc)])
            }
            "internal.adduser" => {
                self.admin_only("create user accounts")?;
                let (name, pw) = (arg(a, "UserName").to_text(), arg(a, "Password").to_text());
                // Without a password the person gets a temporary one and must change it
                crate::admin::insert_user(&mut **self.c.borrow_mut(), name.trim(), &arg(a, "FirstName").to_text(), &arg(a, "LastName").to_text(), &arg(a, "Email").to_text(), "user", (!pw.is_empty()).then_some(pw.as_str()), "", "", None, &[], &self.user.username).map_err(x)?;
                self.app.log.audit(&self.user.username, "", "user-create", name.trim());
                f(vec![("NewUsername", Value::obj("user", name.trim()))])
            }
            "ReactivateUsers" | "a!reactivateUser" => {
                self.admin_only("reactivate user accounts")?;
                for user in arg(a, if k=="a!reactivateUser" {"User"} else {"Users"}).flattened()? {
                    let (n,_) = self.editable_account(&oid(&user))?;
                    self.c.borrow_mut().execute("update pp_user set active=true where username=$1", &[&n]).map_err(records::db)?;
                    self.audit_account("user-reactivate", &n, "")?;
                }
                f(vec![])
            }
            "internal2.deactivateuser" | "DeactivateUsers" => {
                self.admin_only("deactivate user accounts")?;
                for u in arg(a, if k=="internal2.deactivateuser" {"User"} else {"Users"}).flattened()? {
                    let n = oid(&u);
                    if n.eq_ignore_ascii_case(&self.user.username) { return err("A process can't deactivate the account of whoever runs it") }
                    let (n,_) = self.editable_account(&n)?;
                    let mut c = self.c.borrow_mut();
                    c.execute("update pp_user set active=false where username=$1", &[&n]).map_err(records::db)?;
                    c.execute("delete from pp_session where lower(username)=lower($1)", &[&n]).map_err(records::db)?;
                    drop(c); self.audit_account("user-deactivate", &n, "")?;
                }
                f(vec![])
            }
            "internal2.changeusertype" => {
                self.admin_only("change user types")?;
                let n = oid(arg(a, "User"));
                if n.eq_ignore_ascii_case(&self.user.username) { return err("A process can't change the user type of whoever runs it") }
                let (n,cur) = self.editable_account(&n)?;
                // Appian's user types: 1 is a basic user, 2 a system administrator. Designers stay designers.
                let before = cur.clone();
                let role = match arg(a, "UserType").int() {
                    Some(2) => "admin".to_string(),
                    Some(1) => cur,
                    _ => return err("UserType must be 1 (basic user) or 2 (system administrator)"),
                };
                self.c.borrow_mut().execute("update pp_user set role=$2 where lower(username)=lower($1)", &[&n, &role]).map_err(records::db)?;
                self.audit_account("user-change", &n, &format!("role {before} to {role}"))?;
                f(vec![])
            }
            "papillon.create-knowledge-center" => {
                let folder = self.create_folder(&arg(a, "Name").to_text(), None)?;
                f(vec![("NewKnowledgeCenter", folder.clone()), ("NewFolder", folder)])
            }
            "internal2.lockdocument" | "internal2.unlockdocument" => {
                let mut doc = arg(a, "Document");
                if doc.is_null() { doc = arg(a, "Content") }
                let id = oid(doc);
                self.lock_document(&id, k == "internal2.lockdocument")?;
                f(vec![("Document", Value::obj("document", &id))])
            }
            "papillon.edit-document-properties" => {
                let doc = arg(a, "Document");
                let id = self.uploaded(doc)?;
                let name = arg(a, "Name");
                let name = (!name.is_null()).then(|| name.to_text().trim().to_string());
                let description = arg(a, "Description");
                let description = (!description.is_null()).then(|| description.to_text());
                if name.is_none() && description.is_none() { return err("Set a name or description") }
                if name.as_ref().is_some_and(|n| n.is_empty() || n.chars().count() > 255 || n.contains(['/', '\\']) || n.chars().any(char::is_control)) {
                    return err("Choose a document name of 1 to 255 characters without path separators")
                }
                let changed = self.c.borrow_mut().execute("update pp_document set name=coalesce($2,name), description=coalesce($3,description) where id=$1", &[&id,&name,&description]).map_err(records::db)?;
                if changed == 0 { return err("This document no longer exists") }
                f(vec![("Document", Value::obj("document", &id))])
            }
            "internal.9" => f(vec![("NewFolder", self.create_folder(&arg(a, "FolderName").to_text(), [arg(a, "ParentFolder"), arg(a, "Knowledgecenter")].into_iter().find(|v| !v.is_empty()))?)]),
            "internal2.movedocument" => { self.move_document(arg(a, "Content"), arg(a, "Destination"))?; f(vec![]) }
            "internal2.deletedocument" => { for d in arg(a, "Content").flattened()? { self.delete_document(&d)? } f(vec![]) }
            "internal2.deletefolder" => { for d in arg(a, "Content").flattened()? { self.delete_folder(&oid(&d), arg(a, "DeleteChildren").truthy(), 0)? } f(vec![]) }
            "ImportCSVtoDB" | "ImportExceltoDB" => {
                let csv = k.contains("CSV");
                let pick = |keys:&[&str]| keys.iter().map(|key| arg(a,key)).find(|v| !v.is_empty()).unwrap_or(&Value::Null);
                let table = if !arg(a,"DataStoreEntity").is_empty() { self.entity(arg(a,"DataStoreEntity"))? }
                    else if !arg(a,"RecordType").is_empty() { self.record_table(arg(a,"RecordType"))? }
                    else {
                        self.admin_only("import by table name")?;
                        let name = pick(&["TableName","Table"]).to_text();
                        let mut tables = self.reg.of("recordType").into_iter().filter_map(|o| Table::record(&self.reg,&o).ok()).filter(|t| t.name.eq_ignore_ascii_case(&name));
                        let t = match tables.next() {
                            Some(t) => t,
                            None => Table::import_table(self, &name).map_err(x)?,
                        };
                        if tables.next().is_some() { return err("Choose the record type explicitly") }
                        t
                    };
                let count = crate::excel::import(self,&table,pick(&["Document","CSVDocument","ExcelDocument","File"]),csv.then(|| arg(a,"Encoding").to_text()),arg(a,"SheetNumber").clone(),arg(a,"StartRow").clone(),pick(&["ColumnMapping","ColumnMappings","Columns","ColumnNames"])).map_err(x)?;
                f(vec![("RowsImported",count.clone()),("NumberOfRowsImported",count)])
            }
            "MergeExcelDocuments" => {
                let folder = arg(a,"Folder").to_text();
                if !folder.is_empty() { self.can_add_to(&folder,true)?; }
                let docs = if arg(a,"Documents").is_empty() { arg(a,"ExcelDocuments") } else { arg(a,"Documents") };
                let name = arg(a,"Name").to_text();
                let doc = crate::excel::merge(self,docs,arg(a,"Template"),arg(a,"Data"),if name.is_empty() {"Merged"} else {&name},(!folder.is_empty()).then_some(folder.as_str())).map_err(x)?;
                f(vec![("NewDocument",doc.clone()),("MergedDocument",doc)])
            }
            _ => return self.plugin_step(kind, a),
        }));
        match r { Err(e) if pause => Ok(f(vec![("ErrorOccurred", Value::Bool(true)), ("Error", Value::text(e.message))])), r => r }
    }
}

/// A date as YYYY-MM-DD, for date range filters. Anything else is no date.
fn iso(v: Option<&Value>) -> String {
    match v { Some(Value::Date(d)) => d.format("%Y-%m-%d").to_string(), Some(Value::DateTime(d)) => d.date().format("%Y-%m-%d").to_string(), _ => String::new() }
}

fn translated(set: &J, row: &J, locale: &str) -> Option<Value> {
    let matches = |l: &str| l.replace('-', "_").eq_ignore_ascii_case(&locale.replace('-', "_"));
    let values = row["values"].as_object()?;
    let local = values.iter().find(|(l, _)| matches(l)).and_then(|(_, v)| v.as_str()).filter(|s| !s.is_empty());
    local.or_else(|| values.get(set["defaultLocale"].as_str()?)?.as_str()).map(Value::text)
}

fn translations(set: &J, locale: &str) -> Value {
    Value::map(set["strings"].as_array().into_iter().flatten().filter_map(|r| {
        Some((r["key"].as_str()?.to_owned(), translated(set, r, locale)?))
    }).collect())
}

#[test]
fn translation_locale_and_fallback() {
    let data = serde_json::json!({"defaultLocale":"en_US","strings":[{"key":"hello","values":{"fr_CA":"Salut","en_US":"Hello"}},{"key":"bye","values":{"en_US":"Bye"}}]});
    let fr = translations(&data, "fr-ca");
    assert_eq!(fr.field("hello").unwrap().to_text(), "Salut");
    assert_eq!(fr.field("bye").unwrap().to_text(), "Bye");
    assert_eq!(translations(&data, "").field("hello").unwrap().to_text(), "Hello");
}

// Analytic report expressions are evaluated as the caller. Group only those
// evaluated rows that survived both the saved filters and the caller's query.
struct ReportColumn {
    field: String,
    alias: String,
    function: String,
}

fn report_columns(selection: &Value, key: &str, cols: &[(i64,String)]) -> R<Vec<ReportColumn>> {
    let mut names = std::collections::HashSet::new();
    let mut out = vec![];
    for column in selection.field(key).map(Value::items).unwrap_or_default() {
        if column.field("visible").is_some_and(|v| !v.truthy()) { continue }
        let text = |name| column.field(name).map(Value::to_text).unwrap_or_default();
        let field = text("field").to_lowercase();
        if !cols.iter().any(|(id,_)| field == format!("c{id}")) { return err(format!("Unknown report column {field}")) }
        let mut alias = text("alias");
        if alias.is_empty() { alias = field.clone() }
        if !names.insert(alias.to_lowercase()) { return err(format!("Duplicate report alias {alias}")) }
        let function = text("aggregationFunction").to_uppercase();
        if !matches!(function.as_str(), ""|"COUNT"|"DISTINCT_COUNT"|"SUM"|"AVG"|"MIN"|"MAX") {
            return err(format!("Unknown report aggregation {function}"))
        }
        if !text("groupingFunction").is_empty() { return err("Group by a report column without an interval") }
        out.push(ReportColumn { field, alias, function });
    }
    if out.is_empty() { return err("Choose at least one report column") }
    Ok(out)
}

fn report_groups(data: Vec<(i64, Fields)>, columns: &[ReportColumn]) -> R<Vec<(i64, Fields)>> {
    let mut groups = std::collections::BTreeMap::<String,Vec<Fields>>::new();
    if columns.iter().all(|c| !c.function.is_empty()) { groups.insert("[]".into(), vec![]); }
    for (_, row) in data {
        let key = columns.iter().filter(|c| c.function.is_empty())
            .map(|c| row[&c.field].to_json()).collect::<Vec<_>>();
        groups.entry(J::Array(key).to_string()).or_default().push(row);
    }
    groups.into_values().map(|rows| {
        let mut fields = Fields::new();
        for c in columns {
            let values = rows.iter().map(|r| &r[&c.field]).filter(|v| !v.is_null());
            let result = match c.function.as_str() {
                "" => rows[0][&c.field].clone(),
                "COUNT" => Value::Int(values.count() as i64),
                "DISTINCT_COUNT" => Value::Int(values.map(|v| v.to_json().to_string()).collect::<std::collections::HashSet<_>>().len() as i64),
                "AVG" | "SUM" => {
                    let (mut sum, mut n) = (0.0, 0);
                    for v in values {
                        if !matches!(v, Value::Int(_) | Value::Dec(_) | Value::Interval(_)) { return err(format!("{} needs a numeric column", c.function)) }
                        sum += v.num().unwrap();
                        n += 1;
                    }
                    if n == 0 { Value::Null } else { Value::Dec(if c.function == "AVG" { sum / f64::from(n) } else { sum }) }
                }
                _ => {
                    let mut best = Value::Null;
                    for value in values {
                        if best.is_null() { best = value.clone(); continue }
                        let order = papillon_expr::value::compare(value, &best).ok_or_else(|| x("Incomparable report values"))?;
                        if (c.function == "MIN" && order.is_lt()) || (c.function == "MAX" && order.is_gt()) { best = value.clone() }
                    }
                    best
                }
            };
            fields.insert(c.alias.clone(), result);
        }
        Ok((0, fields))
    }).collect()
}


// Count candidates before evaluating columns or filtering, even on a short final page.
fn report_more(scanned: usize, batch: usize) -> R<bool> {
    if scanned > 50_000 { return err("Narrow the report to 50000 candidates or fewer by date, model or process ID") }
    Ok(batch == 512)
}

#[test]
fn report_candidate_limit() {
    assert!(report_more(49_664, 512).unwrap());
    assert!(!report_more(50_000, 336).unwrap());
    for batch in [337, 512] {
        assert!(report_more(49_664 + batch, batch).unwrap_err().to_string().contains("Narrow the report"));
    }
}

/// Whether a report row passes a query filter or logical expression on its columns.
fn report_filter(f: &Fields, x: &Value) -> bool {
    match x {
        Value::List(l) => l.iter().all(|y| report_filter(f, y)),
        _ if x.field("#t").map(|t| t.to_text()).as_deref() == Some("queryLogicalExpression") || x.field("operator").is_some() && x.field("field").is_none() => {
            let skip = x.field("ignoreFiltersWithEmptyValues").is_some_and(|v| v.truthy());
            let parts: Vec<Value> = ["filters", "logicalExpressions"].iter().flat_map(|k| x.field(k).map(|v| v.items()).unwrap_or_default()).filter(|y| !(skip && y.field("value").is_some_and(|v| v.is_empty()) && y.field("field").is_some())).collect();
            match x.field("operator").map(|o| o.to_text().to_uppercase()).as_deref() { Some("OR") => parts.is_empty() || parts.iter().any(|y| report_filter(f, y)), Some("NAND") => !parts.iter().all(|y| report_filter(f, y)), _ => parts.iter().all(|y| report_filter(f, y)) }
        }
        _ => {
            if x.field("applyWhen").is_some_and(|w| !w.truthy()) { return true }
            let col = f.get(&x.field("field").map(|v| v.to_text()).unwrap_or_default()).cloned().unwrap_or(Value::Null);
            let v = x.field("value").cloned().unwrap_or(Value::Null);
            let (a, b) = (col.to_text().to_lowercase(), v.to_text().to_lowercase());
            // Dates without a time describe the entire UTC day, including
            // the upper endpoint of a between filter.
            let compare = |v: &Value| {
                if col.is_null() && v.datetime().is_some() && matches!(v, Value::Text(_) | Value::Date(_) | Value::DateTime(_)) { return None }
                if matches!(col, Value::Date(_) | Value::DateTime(_)) {
                    let day = match v {
                        Value::Date(d) => Some(*d),
                        Value::Text(s) => papillon_expr::value::parse_date(s),
                        _ => None,
                    };
                    return if let Some(d) = day { col.date()?.partial_cmp(&d) }
                        else { col.datetime()?.partial_cmp(&v.datetime()?) };
                }
                papillon_expr::value::compare(&col, v)
            };
            let cmp = || compare(&v);
            use std::cmp::Ordering::*;
            match x.field("operator").map(|o| o.to_text().to_lowercase()).unwrap_or_default().as_str() {
                "=" => cmp() == Some(Equal), "<>" => cmp() != Some(Equal), "<" => cmp() == Some(Less), ">" => cmp() == Some(Greater), "<=" => matches!(cmp(), Some(Less | Equal)), ">=" => matches!(cmp(), Some(Greater | Equal)),
                "in" => v.items().iter().any(|y| compare(y) == Some(Equal)), "not in" => !v.items().iter().any(|y| compare(y) == Some(Equal)),
                "is null" => col.is_empty(), "not null" => !col.is_empty(),
                "starts with" => a.starts_with(&b), "ends with" => a.ends_with(&b), "includes" | "search" => a.contains(&b), "not includes" => !a.contains(&b),
                "between" => { let i = v.items(); i.len() == 2 && matches!(compare(&i[0]), Some(Greater | Equal)) && matches!(compare(&i[1]), Some(Less | Equal)) }
                _ => false,
            }
        }
    }
}

#[cfg(test)]
mod system_names {
    #[test]
    fn host_system_names_are_listed() {
        let src = include_str!("host.rs");
        let start = src.find("    fn system(&self, name: &str").unwrap();
        let body = &src[start..start + src[start + 10..].find("\n    fn ").unwrap() + 10];
        for line in body.lines().filter(|l| l.starts_with("            \"")) {
            for name in line.split("=>").next().unwrap().split('|').map(|n| n.trim().trim_matches('"')) {
                assert!(super::SYSTEM_NAMES.contains(&name), "{name} is missing from SYSTEM_NAMES");
            }
        }
    }
}

/// Network errors name the address they failed on, and an address can carry a key in its path or query: keep only
/// the scheme and host, so the message shown to designers and users doesn't
pub(crate) fn without_urls(m: &str) -> String {
    m.split(' ').map(|w| if w.contains("://") { w.split(['?', '#']).next().unwrap_or("").split_once("://").map(|(s, rest)| {
        // Drop user:password@ as well
        // Only the host: a path can hold a token too, as webhook addresses do
        let auth = rest.split('/').next().unwrap_or(rest);
        let rest = auth.rsplit('@').next().unwrap_or(auth).trim_end_matches(':').to_string();
        format!("{s}://{rest}")
    }).unwrap_or_default() } else { w.to_string() }).collect::<Vec<_>>().join(" ")
}
#[cfg(test)]
#[test]
fn network_errors_lose_keys_in_addresses() {
    assert_eq!(without_urls("https://user:pw@api.example.com/v1/x?key=SECRET: Connection refused"), "https://api.example.com Connection refused");
    assert_eq!(without_urls("https://hooks.example.com/services/T0/B0/SECRET: timed out"), "https://hooks.example.com timed out");
}
