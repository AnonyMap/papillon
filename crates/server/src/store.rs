//! Design objects: kept in PostgreSQL, cached in memory on every node.
use crate::db::{Conn, Pool};
use anyhow::{Context, Result};
use papillon_expr::eval::Body;
use papillon_expr::{refs, RuleDef, Value};
use papillon_package::Object;
use papillon_process::Model;
use serde_json::{json, Value as J};
use std::collections::HashMap;
use std::sync::{Arc, OnceLock, RwLock};

pub struct ObjInner { pub uuid: String, pub kind: String, pub name: String, pub description: String, pub parent: Option<String>, pub data: J, pub xml: String, pub path: String, pub version: i32, pub pkg_version: String, rule: OnceLock<Option<Arc<RuleDef>>>, model: OnceLock<Result<Arc<Model>, String>> }
pub type Obj = Arc<ObjInner>;

impl ObjInner {
    pub fn from_row(r: &postgres::Row) -> Obj { Arc::new(ObjInner { uuid: r.get("uuid"), kind: r.get("kind"), name: r.get("name"), description: r.get("description"), parent: r.get("parent"), data: r.get("data"), xml: r.get("xml"), path: r.get("path"), version: r.get("version"), pkg_version: r.get("pkg_version"), rule: OnceLock::new(), model: OnceLock::new() }) }
    /// An object that isn't (or isn't yet) the stored one, such as an older version or an unsaved edit.
    pub fn of(o: Object, version: i32) -> Obj { Arc::new(ObjInner { uuid: o.uuid, kind: o.kind, name: o.name, description: o.description, parent: o.parent, data: o.data, xml: o.xml, path: o.path, version, pkg_version: o.version, rule: OnceLock::new(), model: OnceLock::new() }) }
    /// Rules, interfaces, constants, decisions and integrations, ready to call.
    pub fn rule(&self) -> Option<Arc<RuleDef>> {
        self.rule.get_or_init(|| {
            let body = match self.kind.as_str() {
                "rule" | "interface" | "decision" => {
                    let src = self.data["definition"].as_str().unwrap_or("");
                    Body::Expr(papillon_expr::parse(src).unwrap_or_else(|e| papillon_expr::parse(&format!("error(\"{} has a mistake: {}\")", self.name.replace('"', "'"), e.message.replace('"', "'"))).unwrap()))
                }
                "constant" => Body::Const(Value::from_json(&self.data["value"])),
                "integration" => Body::Native,
                _ => return None,
            };
            let params = self.data["params"].as_array().into_iter().flatten().map(|p| (p["name"].as_str().unwrap_or("").to_string(), p["type"].as_str().unwrap_or("").to_string())).collect();
            Some(Arc::new(RuleDef { uuid: self.uuid.clone(), name: self.name.clone(), kind: self.kind.clone(), params, body }))
        }).clone()
    }
    pub fn model(&self) -> Result<Arc<Model>> { self.model.get_or_init(|| papillon_process::parse(&self.xml).map(Arc::new).map_err(|e| e.to_string())).clone().map_err(|e| anyhow::anyhow!(e)) }
    pub fn object(&self) -> Object { Object { uuid: self.uuid.clone(), kind: self.kind.clone(), name: self.name.clone(), description: self.description.clone(), parent: self.parent.clone(), path: self.path.clone(), xml: self.xml.clone(), data: self.data.clone(), version: self.pkg_version.clone() } }
    #[cfg(test)] pub fn test(uuid: &str, kind: &str, parent: Option<&str>, data: J) -> Obj { Arc::new(ObjInner { uuid: uuid.into(), kind: kind.into(), name: uuid.into(), description: String::new(), parent: parent.map(Into::into), data, xml: String::new(), path: String::new(), version: 1, pkg_version: String::new(), rule: OnceLock::new(), model: OnceLock::new() }) }
}

/// All current objects, indexed for expression lookups.
#[derive(Default, Clone)]
pub struct Registry { by_id: HashMap<String, Obj>, by_name: HashMap<String, String>, pub rev: i64 }
pub const FIELD: &str = "urn:appian:record-field:v1:";
pub const TRANSLATION: &str = "urn:appian:translation-string:v1:";
pub const TYPE: &str = "urn:appian:record-type:v1:";
pub const REL: &str = "urn:appian:record-relationship:v1:";
pub const ACTION: &str = "urn:appian:record-action:v1:";
fn callable(k: &str) -> bool { matches!(k, "rule" | "interface" | "constant" | "decision" | "integration") }

impl Registry {
    #[cfg(test)] pub fn test(v: Vec<Obj>) -> Self { let mut r = Self::default(); for o in v { r.put(o) } r }
    pub(crate) fn put(&mut self, o: Obj) {
        self.remove(&o.uuid);
        let k = if callable(&o.kind) { "rule" } else { &o.kind };
        self.by_name.insert(format!("{k}/{}", o.name.to_lowercase()), o.uuid.clone());
        self.by_id.insert(o.uuid.clone(), o);
    }
    fn remove(&mut self, id: &str) {
        let Some(o) = self.by_id.remove(id) else { return };
        let mut freed = vec![];
        self.by_name.retain(|k, v| { let mine = *v == o.uuid; if mine { freed.push(k.clone()) } !mine });
        // Another object of the same name, if there is one, can be found by it again
        let key = |x: &Obj| format!("{}/{}", if callable(&x.kind) { "rule" } else { &x.kind }, x.name.to_lowercase());
        for k in freed { if let Some(x) = self.by_id.values().filter(|x| key(x) == k).min_by_key(|x| x.uuid.clone()) { self.by_name.insert(k, x.uuid.clone()); } }
    }
    pub fn get(&self, id: &str) -> Option<Obj> { self.by_id.get(id).or_else(|| self.by_id.get(id.strip_prefix(TYPE)?)).cloned() }
    pub fn named(&self, kind: &str, name: &str) -> Option<Obj> { self.by_name.get(&format!("{}/{}", if callable(kind) { "rule" } else { kind }, name.to_lowercase())).and_then(|u| self.get(u)) }
    pub fn all(&self) -> impl Iterator<Item = &Obj> { self.by_id.values() }
    pub fn of(&self, kind: &str) -> Vec<Obj> { let mut v: Vec<_> = self.all().filter(|o| o.kind == kind).cloned().collect(); v.sort_by_key(|o| o.name.to_lowercase()); v }

    /// Follows a stored path like `<type>/<relationship>/<field>` to (type, relationships, field).
    pub fn field(&self, path: &str) -> Option<(Obj, Vec<J>, Option<J>)> {
        let mut parts = path.split('/');
        let root = self.get(parts.next()?)?;
        let (mut cur, mut rels, mut field) = (root.clone(), vec![], None);
        for p in parts {
            if let Some(r) = list(&cur.data["relationships"], "uuid", p) { cur = self.get(r["target"].as_str()?)?; rels.push(r); }
            else { field = Some(list(&cur.data["fields"], "uuid", p)?); }
        }
        Some((root, rels, field))
    }
    /// `Case.relationships.customer.fields.name`, in plain or `{uuid}name` form, to a value.
    pub fn record_name(&self, rest: &str) -> Option<Value> {
        let parts = split_dots(rest);
        let id = |p: &str| p.strip_prefix('{').and_then(|r| r.split_once('}')).map(|(u, n)| (u.to_string(), n.to_string()));
        let root = match id(&parts[0]) { Some((u, _)) => self.get(&u)?, None => self.named("recordType", &parts[0])? };
        if parts.len() == 1 { return Some(Value::obj("recordType", &root.uuid)) }
        let (mut cur, mut path, mut kind) = (root.clone(), root.uuid.clone(), "recordType");
        for p in parts[1..].chunks(2) {
            let [sec, name] = p else { return None };
            let pick = |l: &J, nk: &str| match id(name) { Some((u, _)) => list(l, "uuid", &u), None => l.as_array()?.iter().find(|x| x[nk].as_str().is_some_and(|n| n.eq_ignore_ascii_case(name))).cloned() };
            let x = match sec.to_lowercase().as_str() {
                "fields" => { kind = "recordField"; pick(&cur.data["fields"], "name")? }
                "relationships" => { kind = "recordRelationship"; let r = pick(&cur.data["relationships"], "name")?; cur = self.get(r["target"].as_str()?)?; r }
                "actions" => { kind = "recordAction"; pick(&cur.data["actions"], "key")? }
                "filters" => { kind = "recordUserFilter"; pick(&cur.data["filters"], "name")? }
                _ => return None,
            };
            path = format!("{path}/{}", x["uuid"].as_str()?);
        }
        Some(Value::obj(kind, path))
    }
    pub fn stored(&self, id: &str) -> Option<Value> {
        if let Some(path) = id.strip_prefix("urn:appian:user-filter:v1:") {
            let (owner, filter) = path.split_once('/')?;
            list(&self.get(owner)?.data["filters"], "uuid", filter)?;
            return Some(Value::obj("userFilter", path))
        }
        for (p, k) in [(FIELD, "recordField"), (REL, "recordRelationship"), (ACTION, "recordAction"), (TYPE, "recordType")] { if let Some(x) = id.strip_prefix(p) { self.get(x.split('/').next()?)?; return Some(Value::obj(k, x)) } }
        self.get(id).map(|o| Value::obj(match o.kind.as_str() { "rulesFolder" | "communityKnowledgeCenter" => "folder", k => k }, &o.uuid))
    }
}
pub fn list(l: &J, key: &str, v: &str) -> Option<J> { l.as_array()?.iter().find(|x| x[key].as_str() == Some(v)).cloned() }
fn split_dots(s: &str) -> Vec<String> { let (mut out, mut cur, mut d) = (vec![], String::new(), 0); for c in s.chars() { match c { '{' => d += 1, '}' => d -= 1, '.' if d == 0 => { out.push(std::mem::take(&mut cur)); continue } _ => {} } cur.push(c) } out.push(cur); out }

fn plain_name(n: &str) -> bool { !n.is_empty() && n.chars().all(|c| c.is_alphanumeric() || c == '_') }
impl refs::Names for Registry {
    fn display(&self, id: &str) -> Option<String> {
        if let Some(path) = id.strip_prefix(TRANSLATION) {
            let (set, row) = path.split_once('/')?;
            let o = self.get(set)?;
            let r = list(&o.data["strings"], "uuid", row)?;
            let key = r["key"].as_str()?;
            let name = format!("translation!{}.{key}", o.name);
            return (plain_name(key) && plain_name(&o.name)).then_some(name);
        }
        if let Some(rest) = [FIELD, REL, ACTION, TYPE].iter().find_map(|p| id.strip_prefix(p)) {
            let mut parts = rest.split('/');
            let mut cur = self.get(parts.next()?)?;
            let mut s = format!("recordType!{}", cur.name);
            for p in parts {
                if let Some(r) = list(&cur.data["relationships"], "uuid", p) { s += &format!(".relationships.{}", r["name"].as_str()?); cur = self.get(r["target"].as_str()?)?; }
                else if let Some(f) = list(&cur.data["fields"], "uuid", p) { s += &format!(".fields.{}", f["name"].as_str()?); }
                else { s += &format!(".actions.{}", list(&cur.data["actions"], "uuid", p)?["key"].as_str()?); }
            }
            // A name with a dot, or one used twice, wouldn't be read back as the same thing: leave its ID
            if refs::Names::stored(self, &s).as_deref() != Some(id) { return None }
            // Names with spaces need quotes, which changes how they are read back
            return Some(if s["recordType!".len()..].split('.').all(plain_name) { s } else { format!("'{}'", s.replace('\'', "''")) });
        }
        let o = self.get(id).filter(|o| callable(&o.kind))?;
        // A name used twice can't be turned back into one UUID, so leave it
        if self.named(&o.kind, &o.name)?.uuid != o.uuid || !plain_name(&o.name) { return None }
        Some(format!("{}!{}", if o.kind == "constant" { "cons" } else { "rule" }, o.name))
    }
    fn stored(&self, name: &str) -> Option<String> {
        let (d, n) = name.split_once('!')?;
        if d.eq_ignore_ascii_case("translation") {
            let (set,key) = n.split_once('.')?;
            let o = self.named("translationSet",set)?;
            let r = o.data["strings"].as_array()?.iter().find(|r| r["key"].as_str().is_some_and(|k| k.eq_ignore_ascii_case(key)))?;
            return Some(format!("{TRANSLATION}{}/{}",o.uuid,r["uuid"].as_str()?));
        }
        if d.eq_ignore_ascii_case("recordType") {
            let Value::Obj(o) = self.record_name(n)? else { return None };
            return Some(format!("{}{}", match o.kind.as_str() { "recordType" => TYPE, "recordField" => FIELD, "recordRelationship" => REL, _ => ACTION }, o.id));
        }
        self.named("rule", n).map(|o| o.uuid.clone())
    }
}

/// The shared cache. Each request checks one number to see whether another node changed anything.
#[derive(Default)]
pub struct Store { registry: RwLock<Arc<Registry>>, pub site_fields: crate::ui::SiteCache }
impl Store {
    pub fn fresh(&self, c: &mut Conn) -> Result<Arc<Registry>> {
        let have = self.registry.read().unwrap().clone();
        let max: i64 = c.query_one("select coalesce(max(rev),0) from pp_object", &[])?.get(0);
        if max == have.rev { return Ok(have) }
        // Not while holding the lock: a database that stops answering would hold up everyone who only reads
        let mut r = (*have).clone();
        for row in c.query("select * from pp_object where rev > $1 order by rev", &[&r.rev])? {
            let o = ObjInner::from_row(&row);
            r.rev = r.rev.max(row.get("rev"));
            if row.get("deleted") { r.remove(&o.uuid) } else { r.put(o) }
        }
        let r = Arc::new(r);
        let mut w = self.registry.write().unwrap();
        if r.rev > w.rev { *w = r.clone() }
        Ok(r)
    }
}

/// Saves an object. With `expect`, refuses if someone else saved first.
pub fn save(c: &mut impl postgres::GenericClient, o: &Object, user: &str, expect: Option<i32>) -> Result<i32> {
    save_as(c, o, user, expect, Publication::Publish)
}

pub enum Publication<'a> { Publish, Restore, Metadata, Import(&'a mut Vec<String>) }

pub fn save_as(c: &mut impl postgres::GenericClient, o: &Object, user: &str, expect: Option<i32>, publication: Publication<'_>) -> Result<i32> {
    // One writer at a time keeps revision numbers in commit order for the caches
    c.execute("select pg_advisory_xact_lock(7271002)", &[])?;
    let old = c.query_opt("select version, name, xml, deleted, data from pp_object where uuid=$1 for update", &[&o.uuid])?;
    // One Web API per address and method, or one could answer in another's place
    if o.kind == "webApi" {
        let (m, p) = (o.data["method"].as_str().unwrap_or("GET").to_uppercase(), o.data["path"].as_str().unwrap_or("").trim_matches('/').to_lowercase());
        if let Some(r) = c.query_opt("select name from pp_object where kind='webApi' and not deleted and uuid<>$1 and upper(coalesce(data->>'method','GET'))=$2 and lower(trim(both '/' from coalesce(data->>'path','')))=$3", &[&o.uuid, &m, &p])? {
            anyhow::bail!("The Web API {} already answers {m} at /{p}. Choose another address", r.get::<_, String>(0))
        }
    }
    // Two people can pick the same name or address at the same moment, and an old version can bring back one that is taken since
    let fresh = |now: &str, before: &dyn Fn(&postgres::Row) -> String| old.as_ref().is_none_or(|r| r.get::<_, bool>(3) || !before(r).eq_ignore_ascii_case(now));
    if !matches!(publication, Publication::Import(_)) && fresh(&o.name, &|r| r.get(1)) {
        let kinds: &[&str] = match o.kind.as_str() {
            k if callable(k) => &["rule", "interface", "constant", "decision", "integration"],
            k @ ("recordType" | "group" | "groupType" | "site" | "application" | "webApi" | "translationSet" | "dataStore" | "tempoFeed" | "portal") => &[k],
            _ => &[],
        };
        if c.query_opt("select 1 from pp_object where not deleted and uuid<>$1 and kind=any($2) and lower(name)=lower($3) limit 1", &[&o.uuid, &kinds, &o.name])?.is_some() { anyhow::bail!("The name {} is already used", o.name) }
    }
    if matches!(o.kind.as_str(), "site" | "portal") && !(o.kind == "site" && matches!(publication, Publication::Import(_))) {
        let at = o.data["urlStub"].as_str().unwrap_or("");
        if !at.is_empty() && fresh(at, &|r| r.get::<_, J>(4)["urlStub"].as_str().unwrap_or("").into()) {
            if let Some(r) = c.query_opt("select name from pp_object where kind=$1 and not deleted and uuid<>$2 and data->>'urlStub'=$3 limit 1", &[&o.kind, &o.uuid, &at])? {
                anyhow::bail!("The {} {} already has the address {at}. Choose another one", o.kind, r.get::<_, String>(0))
            }
        }
    }
    let now = old.as_ref().map(|r| r.get::<_, i32>(0)).unwrap_or(0);
    if let Some(e) = expect { if e != now { return crate::http::deny(409, format!("Someone else saved this while you were editing (now version {now}, you have {e}). Reload to see their changes")) } }
    if let Some(r) = &old { c.execute("insert into pp_object_version(uuid,version,name,xml,by) select uuid,version,name,xml,updated_by from pp_object where uuid=$1 on conflict do nothing", &[&o.uuid]).map(|_| r)?; }
    let v = now + 1;
    c.execute("insert into pp_object(uuid,kind,name,description,parent,path,xml,data,pkg_version,version,updated_by) values ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)
        on conflict (uuid) do update set kind=$2,name=$3,description=$4,parent=$5,path=$6,xml=$7,data=$8,pkg_version=$9,version=$10,updated_by=$11,updated_at=now(),deleted=false,rev=nextval('pp_rev')",
        &[&o.uuid, &o.kind, &o.name, &o.description, &o.parent, &o.path, &o.xml, &o.data, &o.version, &v, &user])?;
    if o.kind == "processModel" && !matches!(publication, Publication::Metadata) {
        let previous = old.as_ref().filter(|r| !r.get::<_, bool>(3)).map(|r| r.get::<_, &str>(2));
        // Neither an import nor an old version runs a one-time start whose moment has passed
        let mut skipped = vec![];
        let log = match publication { Publication::Import(notes) => Some(notes), Publication::Restore => Some(&mut skipped), _ => None };
        crate::proc::publish_timers(c, &o.uuid, previous, &o.xml, user, log)?;
    }
    if o.kind == "group" {
        lock_groups(c)?;
        // Only members this save adds: one an administrator removed here stays removed
        let before: J = old.as_ref().filter(|r| !r.get::<_, bool>(3)).map_or(J::Null, |r| r.get(4));
        let added = |k: &str, m: &str| !before[k].as_array().is_some_and(|l| l.iter().any(|x| x == m));
        let mut nested = 0;
        for (k, g) in [("users", false), ("groups", true)] { for m in o.data[k].as_array().into_iter().flatten().filter_map(|m| m.as_str()).filter(|m| added(k, m)) { let n = c.execute("insert into pp_group_member values ($1,$2,$3) on conflict do nothing", &[&o.uuid, &m, &g])?; if g { nested += n } } }
        // Appian's parent group: this group is one of its members
        if let Some(p) = o.parent.as_ref().filter(|p| !p.is_empty() && **p != o.uuid) { nested += c.execute("insert into pp_group_member select uuid,$2,true from pp_object where uuid=$1 and kind='group' on conflict do nothing", &[p, &o.uuid])?; }
        // Groups saved earlier that name this one as their parent, as a package's groups come in any order
        nested += c.execute("insert into pp_group_member select $1,uuid,true from pp_object where kind='group' and parent=$1 and uuid<>$1 and not deleted on conflict do nothing", &[&o.uuid])?;
        if nested > 0 && c.query_opt("with recursive sub(id) as (select member from pp_group_member where grp=$1 and is_group
            union select x.member from pp_group_member x join sub on sub.id=x.grp where x.is_group) select 1 from sub where id=$1", &[&o.uuid])?.is_some() {
            anyhow::bail!("The group {} would contain itself through its members or parent group", o.name)
        }
    }
    if o.kind == "application" { for m in o.data["objects"].as_array().into_iter().flatten().filter_map(|m| m["uuid"].as_str()) { c.execute("insert into pp_member values ($1,$2) on conflict do nothing", &[&o.uuid, &m])?; } }
    Ok(v)
}
/// Groups inside each other would give everyone in either the access of both, so one change at a time may nest them
pub fn lock_groups(c: &mut impl postgres::GenericClient) -> Result<()> {
    // Saving a group holds the save lock already, so everyone takes that one first
    c.execute("select pg_advisory_xact_lock(7271002)", &[])?;
    c.execute("select pg_advisory_xact_lock(7271006)", &[])?;
    Ok(())
}
/// Re-reads changed XML and saves it, so stored data always matches the XML.
pub fn save_xml(c: &mut impl postgres::GenericClient, path: &str, xml: &str, user: &str, expect: Option<i32>) -> Result<(Object, i32)> {
    let o = papillon_package::parse_object(path, xml).context("The result wouldn't be a valid object")?;
    let v = save(c, &o, user, expect)?;
    Ok((o, v))
}
/// Sets or clears a value that belongs to this environment only. Secrets are encrypted.
pub fn set_override(c: &mut impl postgres::GenericClient, key: &str, uuid: &str, name: &str, v: Option<&str>) -> Result<()> {
    let Some(v) = v.filter(|v| !v.is_empty()) else { c.execute("delete from pp_override where uuid=$1 and key=$2", &[&uuid, &name])?; return Ok(()) };
    let hide = matches!(name, "password" | "apiKeyValue" | "clientSecret" | "captchaSecret");
    let (plain, sec) = if hide { (None, Some(crate::auth::encrypt(key, v)?)) } else { (Some(v), None) };
    c.execute("insert into pp_override values ($1,$2,$3,$4) on conflict (uuid,key) do update set value=$3, secret=$4", &[&uuid, &name, &plain, &sec])?;
    Ok(())
}
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering::SeqCst};
/// Whether this node's last audit record couldn't be written, and how many couldn't since it started.
pub static AUDIT_FAILED: AtomicBool = AtomicBool::new(false);
pub static AUDIT_FAILURES: AtomicU64 = AtomicU64::new(0);
/// The chain head's position the first heartbeat after the alarm saw, or i64::MIN before then.
static ALARM_BASE: AtomicI64 = AtomicI64::new(i64::MIN);
/// Raising and ending the alarm take turns, so an alarm raised during the check isn't lost.
static ALARM: std::sync::Mutex<()> = std::sync::Mutex::new(());
fn alarm() {
    let _turn = ALARM.lock().unwrap_or_else(|e| e.into_inner());
    ALARM_BASE.store(i64::MIN, SeqCst);
    AUDIT_FAILED.store(true, SeqCst);
    AUDIT_FAILURES.fetch_add(1, SeqCst);
}
/// Raises the alarm when `e` came from linking audit records as a transaction committed.
/// The action was undone with it, which is safe, but nobody would know records can't be written.
pub fn note_failure(e: &anyhow::Error) {
    #[cfg(target_arch = "wasm32")]
    let linking = { let _ = e; false };
    #[cfg(not(target_arch = "wasm32"))]
    let linking = e.chain().filter_map(|x| x.downcast_ref::<postgres::Error>()).filter_map(|p| p.as_db_error())
        .any(|d| d.where_().is_some_and(|w| w.contains("pp_chain()")));
    if linking { alarm() }
}
/// Ends the alarm once the chain has moved on since the first heartbeat after it: a record was linked
/// and committed. Inserting a record proves nothing, as linking it at commit can still fail.
pub fn end_alarm_when_linked(c: &mut impl postgres::GenericClient) -> Result<()> {
    if !AUDIT_FAILED.load(SeqCst) { return Ok(()) }
    let failures = AUDIT_FAILURES.load(SeqCst);
    let Some(pos) = c.query_opt("select pos from pp_audit_head", &[])?.map(|r| r.get::<_, i64>(0)) else { return Ok(()) };
    let _turn = ALARM.lock().unwrap_or_else(|e| e.into_inner());
    // A failure while the head was read: that position may come from before it
    if AUDIT_FAILURES.load(SeqCst) != failures { return Ok(()) }
    let base = ALARM_BASE.load(SeqCst);
    if base == i64::MIN { ALARM_BASE.store(pos, SeqCst); }
    else if pos > base { AUDIT_FAILED.store(false, SeqCst); }
    Ok(())
}
pub fn audit(c: &mut impl postgres::GenericClient, user: &str, action: &str, target: &str, detail: &str) -> Result<()> {
    let result = c.execute("insert into pp_audit(username,action,target,detail) select $1,$2,$3,$4 where exists(select from pp_audit_head)", &[&user, &action, &target, &detail]);
    if !matches!(result,Ok(1)) {
        alarm();
        result?;
        anyhow::bail!("Audit insertion failed")
    }
    Ok(())
}
/// No such constraint, or not a deferrable one.
fn older_trigger(e: &postgres::Error) -> bool {
    #[cfg(not(target_arch = "wasm32"))]
    let code = e.as_db_error().map(|d| d.code().code());
    #[cfg(target_arch = "wasm32")]
    let code = e.as_db_error().map(|d| d.code());
    matches!(code, Some("42704" | "42809"))
}
/// For actions that only take access away: signing out, turning an account off, revoking a key. They go
/// ahead even when the record can't be written, and the node raises the alarm instead. Needs a transaction.
pub fn audit_or_alarm(c: &mut impl postgres::GenericClient, user: &str, action: &str, target: &str, detail: &str) -> Result<()> {
    c.batch_execute("savepoint audit_record")?;
    // Link the record now: a failure at commit would undo the action too
    let written = audit(c, user, action, target, detail).and_then(|()| {
        c.batch_execute("savepoint audit_link")?;
        match c.batch_execute("set constraints pp_chain_insert immediate") {
            Ok(()) => c.batch_execute("set constraints pp_chain_insert deferred")?,
            // An older node restarting during an upgrade puts back its own trigger, which links on insert
            Err(e) if older_trigger(&e) => c.batch_execute("rollback to savepoint audit_link")?,
            Err(e) => { alarm(); return Err(e.into()) }
        }
        Ok(())
    });
    match written {
        Ok(()) => c.batch_execute("release savepoint audit_record")?,
        Err(e) => {
            c.batch_execute("rollback to savepoint audit_record; release savepoint audit_record")?;
            eprintln!("ERROR No audit record for {action:?} of {target:?} by {user:?}: {e:#}");
        }
    }
    Ok(())
}

/// Built-in groups that exported applications refer to.
pub fn seed(p: &Pool) -> Result<()> {
    let mut c = p.get()?;
    let mut t = c.transaction()?;
    for (u, n) in [("SYSTEM_GROUP_ROLE_DESIGNERS", "Designers"), ("SYSTEM_GROUP_ROLE_APPLICATION_USERS", "Application Users")] {
        if t.query_opt("select 1 from pp_object where uuid=$1", &[&u])?.is_none() {
            let o = Object { uuid: u.into(), kind: "group".into(), name: n.into(), description: "Built-in group".into(), parent: None, path: format!("group/{u}.xml"), xml: String::new(), data: json!({ "users": [], "groups": [], "system": true }), version: String::new() };
            save(&mut t, &o, "system", None)?;
        }
    }
    t.commit()?;
    Ok(())
}

#[test]
fn translation_references_keep_both_ids() {
    let reg = Registry::test(vec![ObjInner::test("Messages", "translationSet", None,
        serde_json::json!({"strings":[{"key":"hello","uuid":"row"}]}))]);
    let src = "a!translationText(translation!Messages.hello)";
    let stored = refs::to_stored(src, "", &reg).unwrap();
    assert!(stored.contains("Messages/row"));
    assert_eq!(refs::references(&stored), vec!["Messages"]);
    assert_eq!(refs::to_display(&stored, &reg).unwrap(), src);
}
