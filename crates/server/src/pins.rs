//! Follow the dependencies of one process model, including subprocesses. Rules,
//! constants and model references stay live. Only type definitions are pinned.
use crate::store::{self, Obj, Registry};
use anyhow::Result;
use papillon_expr::{lexer::{lex, Tok}, value::Fields, Value};
use papillon_process::Model;
use serde_json::Value as J;
use std::collections::HashSet;

pub fn versions(reg: &Registry, model: &Model, vars: &Fields) -> Result<J> {
    let mut walk = Dependencies { reg, seen: HashSet::new(), pending: vec![] };
    walk.seen.insert(model.uuid.clone());
    walk.model(model);
    for v in vars.values() { walk.value(v) }
    let mut pins = serde_json::Map::new();
    while let Some(o) = walk.pending.pop() {
        match o.kind.as_str() {
            "datatype" => {
                pins.insert(o.uuid.clone(), J::from(o.version));
                for f in o.data["fields"].as_array().into_iter().flatten() {
                    if let Some(t) = f["type"].as_str() { walk.ty(t) }
                }
            }
            // A model that doesn't parse can't run either: it mustn't stop others starting, or the server
            "processModel" => if let Ok(m) = o.model() { walk.model(m.as_ref()) },
            "constant" => {
                if let Some(t) = o.data["type"].as_str() { walk.ty(t) }
                walk.value(&Value::from_json(&o.data["value"]));
            }
            "rule" | "interface" | "decision" | "integration" => {
                for p in o.data["params"].as_array().into_iter().flatten() {
                    if let Some(t) = p["type"].as_str() { walk.ty(t) }
                }
                if let Some(s) = o.data["definition"].as_str() { walk.expr(s) }
                if o.kind == "integration" {
                    walk.config(&o.data["shared"]);
                    walk.config(&o.data["config"]);
                }
            }
            "recordType" => if let Some(id) = o.data["entity"].as_str() { walk.entity(id) },
            _ => {}
        }
    }
    Ok(J::Object(pins))
}

struct Dependencies<'a> {
    reg: &'a Registry,
    seen: HashSet<String>,
    pending: Vec<Obj>,
}
impl Dependencies<'_> {
    fn add(&mut self, obj: Option<Obj>) {
        if let Some(o) = obj {
            if self.seen.insert(o.uuid.clone()) { self.pending.push(o) }
        }
    }
    fn ty(&mut self, name: &str) {
        let name = name.trim_end_matches("?list").trim_end_matches("[]");
        let name = name.strip_prefix("{http://www.appian.com/ae/types/2009}").unwrap_or(name);
        self.add(self.reg.get(name).or_else(|| self.reg.named("datatype", name)).filter(|o| o.kind == "datatype"))
    }
    fn entity(&mut self, id: &str) {
        let Some((e, ds)) = id.split_once('@') else { return };
        let Some(store) = self.reg.get(ds) else { return };
        if let Some(ent) = store::list(&store.data["entities"], "uuid", e) {
            if let Some(t) = ent["type"].as_str() { self.ty(t) }
        }
    }
    // Nested HTTP parameters, headers and multipart parts may contain
    // expressions. Ordinary strings, including URL and body text, are literals.
    fn config(&mut self, j: &J) {
        match j {
            J::Array(items) => for item in items { self.config(item) },
            J::Object(fields) => {
                if let Some(expr) = j["$expr"].as_str() { self.expr(expr) }
                else { for field in fields.values() { self.config(field) } }
            }
            _ => {}
        }
    }
    fn record(&mut self, path: &str) {
        // Pin only the path used, even when the root was already visited.
        self.add(self.reg.get(path.split('/').next().unwrap_or("")));
        if let Some((_, rels, _)) = self.reg.field(path) {
            for rel in rels { self.add(rel["target"].as_str().and_then(|id| self.reg.get(id))) }
        }
    }
    fn value(&mut self, v: &Value) {
        match v {
            Value::Obj(o) if o.kind == "entity" => self.entity(&o.id),
            Value::Obj(o) if matches!(o.kind.as_str(),"processModel"|"integration") => self.add(self.reg.get(&o.id)),
            Value::Obj(o) if o.kind.starts_with("record") => self.record(&o.id),
            Value::Typed(_,fields) | Value::Map(fields) => {
                if let Value::Typed(t,_) = v {
                    if let Some(rt) = self.reg.get(t).filter(|o| o.kind == "recordType") { self.add(Some(rt)) }
                    else { self.ty(t) }
                }
                for item in fields.values() { self.value(item) }
            }
            Value::List(items) => for item in items.iter() { self.value(item) },
            _ => {}
        }
    }
    fn expr(&mut self, s: &str) {
        if !s.contains(['!', '#']) { return }
        let tokens: Vec<_> = lex(s).unwrap_or_default().into_iter().map(|t| t.tok)
            .filter(|t| !matches!(t, Tok::Space | Tok::Comment)).collect();
        for (i, token) in tokens.iter().enumerate() {
            match token {
                Tok::Ref(id) => {
                    if let Some(obj) = self.reg.get(id) { self.add(Some(obj)) }
                    else if let Some(v) = self.reg.stored(id) { self.value(&v) }
                }
                Tok::Name(n) => {
                    let (domain, name) = papillon_expr::parser::split_name(n);
                    match domain.as_str() {
                        "type" => self.ty(&name),
                        "rule" | "cons" => self.add(self.reg.named("rule",&name)),
                        "recordtype" => {
                            // Quoted paths are one token. Unquoted paths have a token per dot and name.
                            let mut path = name;
                            for part in tokens[i+1..].chunks_exact(4) {
                                let [Tok::Op("."),Tok::Name(section),Tok::Op("."),Tok::Name(rel)] = part else { break };
                                if !section.eq_ignore_ascii_case("relationships") { break }
                                path.push_str(".relationships.");
                                path.push_str(rel);
                            }
                            if let Some(r) = self.reg.record_name(&path) { self.value(&r) }
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
    }
    fn model(&mut self, m: &Model) {
        for a in &m.alerts { if a.kind == "expression" { self.expr(&a.value) } }
        if m.process_name.trim_start().starts_with('=') { self.expr(&m.process_name) }
        for p in &m.pvs { self.ty(&p.ty); self.value(&Value::from_json(&p.value)); }
        for form in m.start_form.iter().chain(m.nodes.iter().filter_map(|n| n.form.as_ref())) {
            self.expr(&form.expression);
            if let Some(id) = &form.interface { self.add(self.reg.get(id)) }
            for (_, expr) in &form.inputs { self.expr(expr) }
        }
        for n in &m.nodes {
            if let Some(sub) = &n.sub {
                self.add(self.reg.get(&sub.model));
                for p in sub.inputs.iter().chain(&sub.outputs) { self.expr(&p.expr) }
            }
            for p in &n.params {
                self.ty(&p.ty);
                self.expr(&p.expr);
                self.value(&Value::from_json(&p.value));
                if (p.name.eq_ignore_ascii_case("ProcessModel") && n.kind.ends_with("start-process-2"))
                    || (p.name.eq_ignore_ascii_case("Integration") && n.kind == "internal3.integration") {
                    let id = p.expr.trim().trim_start_matches('=').trim().trim_matches('"');
                    self.add(self.reg.get(if id.is_empty() { p.value.as_str().unwrap_or("") } else { id }))
                }
            }
            for p in &n.outputs { self.expr(&p.expr) }
            for p in &n.rules { self.expr(&p.expr) }
            for s in &n.conditions { self.expr(s) }
            self.expr(&n.message_filter);
            if let Some(multi) = &n.multi { self.expr(&multi.expr); self.expr(&multi.count) }
            if let Some(d) = &n.deadline { self.expr(&d.absolute); self.expr(&d.amount); }
            for timer in n.timers.iter().chain(&n.exceptions) {
                self.expr(&timer.absolute);
                for (_,s) in &timer.amounts { self.expr(s) }
            }
            if let Some(r) = &n.repeat {
                self.expr(&r.value);
                for (_,s) in &r.amounts { self.expr(s) }
            }
            for e in &n.escalations {
                for (_,s) in &e.amounts { self.expr(s) }
                self.expr(&e.message);
                if let Some(m) = &e.send { self.expr(&m.process_model); self.expr(&m.correlation); self.expr(&m.body); }
            }
        }
        let steps = m.nodes.iter().flat_map(|n| &n.assignees);
        let events = m.nodes.iter().flat_map(|n| &n.escalations).flat_map(|e| e.reassign.iter().chain(&e.email));
        for a in steps.chain(events).chain(m.lanes.iter().flat_map(|l| &l.assignees)) {
            if a.kind == "expression" { self.expr(&a.value) }
        }
    }
}

/// Instances predating type history receive a snapshot once. Leave existing
/// snapshots alone, even if a rule has changed since the instance started.
pub fn backfill(c: &mut impl postgres::GenericClient) -> Result<()> {
    let mut reg = Registry::default();
    let mut after = 0i64;
    loop {
        let rows = c.query("select p.id,p.pvs,coalesce(m.xml,v.xml) from pp_process p
            left join pp_object m on m.uuid=p.model and m.version=p.model_version
            left join pp_object_version v on v.uuid=p.model and v.version=p.model_version
            where p.id>$1 and p.type_versions is null and p.status in ('active','paused')
            order by p.id limit 100 for update of p", &[&after])?;
        if rows.is_empty() { return Ok(()) }
        if after == 0 {
            for row in c.query("select * from pp_object where not deleted", &[])? {
                reg.put(store::ObjInner::from_row(&row))
            }
        }
        for row in rows {
            after = row.get(0);
            // An orphaned instance must not prevent the server from starting.
            let Some(xml) = row.get::<_, Option<String>>(2) else { continue };
            let Ok(model) = papillon_process::parse(&xml) else { continue };
            let vars = Value::from_json(&row.get(1));
            let pins = versions(&reg, &model, vars.fields().unwrap_or(&Fields::new()))?;
            c.execute("update pp_process set type_versions=$1 where id=$2", &[&pins, &after])?;
        }
    }
}

#[test]
fn cyclic_rules_and_types_are_walked_once() {
    use papillon_process::model::Pv;
    use serde_json::json;
    let obj = store::ObjInner::test;
    let r = Registry::test(vec![
        obj("X","datatype",None,json!({"fields":[{"type":"Y?list"}]})),
        obj("Y","datatype",None,json!({"fields":[{"type":"X"}]})),
        obj("Unused","datatype",None,J::Null),
        obj("First","rule",None,json!({"definition":"rule!Second() /* type!Unused() */"})),
        obj("Second","rule",None,json!({"definition":"rule!First(type!X())"})),
    ]);
    let m = Model { process_name: "=rule!First()".into(), pvs:vec![Pv { ty:"Text".into(),value:json!("type!Unused"),..Default::default() }],..Default::default() };
    assert_eq!(versions(&r,&m,&Fields::new()).unwrap(), json!({"X":1,"Y":1}));
}

#[test]
fn integration_paths_and_typed_inputs() {
    use papillon_process::model::{Node,Param};
    use serde_json::json;
    let obj = store::ObjInner::test;
    let mut objects: Vec<_> = ["Body","Url","Root","Child","Grandchild","Outer","Inner","Unused"].iter()
        .map(|t| obj(t,"datatype",None,J::Null)).collect();
    objects.extend([
        obj("Send","integration",None,json!({
            "shared":{"relativePath":{"$expr":"rule!Path()"}},
            "config":{"parts":[{"value":{"$expr":"type!Body()"}},{"value":"type!Unused()"}]}
        })),
        obj("Path","rule",None,json!({"definition":"type!Url()"})),
        obj("Store","dataStore",None,json!({"entities":[{"uuid":"a","type":"Root"},{"uuid":"b","type":"Child"},{"uuid":"c","type":"Grandchild"},{"uuid":"d","type":"Unused"}]})),
        obj("A","recordType",None,json!({"entity":"a@Store","relationships":[{"uuid":"ab","name":"child","target":"B"},{"uuid":"ad","name":"other","target":"D"}]})),
        obj("B","recordType",None,json!({"entity":"b@Store","relationships":[{"uuid":"bc","name":"next","target":"C"}]})),
        obj("C","recordType",None,json!({"entity":"c@Store","fields":[{"uuid":"f","name":"title"}]})),
        obj("D","recordType",None,json!({"entity":"d@Store"})),
    ]);
    let reg = Registry::test(objects);
    let step = Node { kind:"internal3.integration".into(), params:vec![Param{name:"Integration".into(),expr:"\"Send\"".into(),..Default::default()}],..Default::default() };
    let vars = Value::from_json(&json!({"x":{"m":[{"$type":"Outer","$v":{"y":{"$type":"Inner","$v":{}}}}]}}));
    let pins = |m| versions(&reg,&m,vars.fields().unwrap()).unwrap();
    assert_eq!(pins(Model{nodes:vec![step],..Default::default()}),json!({"Body":1,"Url":1,"Outer":1,"Inner":1}));
    for name in ["'recordType!A.relationships.child.relationships.next.fields.title'", "#\"urn:appian:record-field:v1:A/ab/bc/f\"", "recordType!A.relationships.child.relationships.next"] {
        assert_eq!(pins(Model{process_name:format!("={name}"),..Default::default()}),json!({"Root":1,"Child":1,"Grandchild":1,"Outer":1,"Inner":1}));
    }
}
