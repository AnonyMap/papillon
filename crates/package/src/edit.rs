//! Patches to imported definitions from Workbench object editors.
use crate::object::{param_xml, split_type, typed, Object, Param};
use crate::xml::{doc, esc, Edits, NodeX};
use anyhow::{bail, ensure, Context, Result};
use papillon_expr::eval::sysrule;
use papillon_expr::parser::{walk, Arg, Expr, ExprKind};
use roxmltree::Node;
use serde_json::{json, Value as J};

fn s<'a>(j: &'a J, k: &str) -> &'a str { j[k].as_str().unwrap_or("") }

fn definition_attribute(e: &mut Edits, n: Node, key: &str, value: &str) {
    if let Some(a) = n.attributes().find(|a| a.name() == key) {
        if a.value() != value {
            let r = a.range_value();
            e.replace_range(r.start, r.end, crate::xml::esc_attr(value));
        }
    } else {
        let tag = &n.document().input_text()[n.range()];
        let at = n.range().start + tag.find(|c: char| c.is_whitespace() || matches!(c, '/' | '>')).unwrap();
        e.insert(at, format!(" {key}=\"{}\"", crate::xml::esc_attr(value)));
    }
}

// Only direct text belongs to these editors. A scalar can also carry
// extension children, comments and processing instructions.
fn definition_text(e: &mut Edits, n: Node, value: &str) {
    if n.all_text() == value { return }
    let mut text = Some(esc(value));
    let mut content = String::new();
    for child in n.children() {
        if child.is_text() { content.push_str(&text.take().unwrap_or_default()) }
        else { content.push_str(&n.document().input_text()[child.range()]) }
    }
    if let Some(rest) = text { content.push_str(&rest) }
    e.content(n, content);
}

/// Use the creation validators and serializers for new members only. The imported
/// store owns its source, publishing flags, permissions and history.
pub fn data_store(o: &Object, name: &str, description: &str, entities: &J) -> Result<String> {
    let template = crate::new::data_store(&o.uuid, name, description, entities)?;
    let fresh = doc(&template)?;
    let d = doc(&o.xml)?;
    let store = d.root_element().child("dataStore").context("Missing data store")?;
    let mut e = Edits::new(&o.xml);
    for (k, value) in [("name", name), ("description", description)] {
        if let Some(n) = store.child(k) { definition_text(&mut e, n, value) }
        else if !value.is_empty() { e.insert(store.child("name").context("Missing store name")?.range().end, format!("<{k}>{}</{k}>", esc(value))) }
    }
    if entities != &o.data["entities"] {
        let new_list = fresh.root_element().path(&["dataStore", "entities"]).context("Missing entity list")?;
        let list = store.child("entities");
        let old = list.map(|l| l.kids("entity")).unwrap_or_default();
        let mut by_id = std::collections::HashMap::new();
        for &x in &old {
            let id = x.txt("uuid");
            if id.trim().is_empty() { continue }
            ensure!(by_id.insert(id.trim().to_string(), x).is_none(), "Two imported entities have the same identifier");
        }
        let mut items = vec![];
        let mut seen = std::collections::HashSet::new();
        for (i, n) in new_list.kids("entity").into_iter().enumerate() {
            let id = n.txt("uuid");
            ensure!(seen.insert(id.clone()), "Two entities have the same identifier");
            // An imported entity without a UUID gets one on its first save.
            let original = if entities[i]["uuid"] == "" {
                let name = n.txt("name");
                old.iter().copied().find(|x| x.txt("uuid").is_empty() && x.txt("name").trim() == name)
            } else { by_id.get(&id).copied() };
            if let Some(x) = original {
                let mut patch = Edits::new(&o.xml);
                for k in ["uuid", "name", "type"] {
                    if let Some(child) = x.child(k) { definition_text(&mut patch, child, &n.txt(k)) }
                    else {
                        let at = if k == "uuid" { x.first_child().context("Incomplete entity")?.range().start }
                            else { x.last_child().context("Incomplete entity")?.range().end };
                        patch.insert(at, template[n.child(k).context("Incomplete entity")?.range()].to_string());
                    }
                }
                items.push(patch.slice(x.range().start, x.range().end));
            } else { items.push(template[n.range()].to_string()) }
        }
        if let Some(list) = list { e.members(list, &old, items, "\n            ") }
        else if !items.is_empty() {
            e.insert(store.last_child().context("Incomplete store")?.range().end, template[new_list.range()].to_string());
        }
    }
    Ok(e.done())
}

#[test]
fn data_store_text_keeps_comments_and_extensions() {
    let xml = "<name unit='x'>A<![CDATA[B]]><!--note--><hint/>C</name>";
    let d = doc(xml).unwrap();
    let mut e = Edits::new(xml);
    definition_text(&mut e, d.root_element(), "R&D");
    assert_eq!(e.done(), "<name unit='x'>R&amp;D<!--note--><hint/></name>");
}

mod portal;
pub use portal::portal;
mod datatype;

/// Keep original XSD declarations for edited fields, including annotations
/// and column constraints which aren't represented in the field editor.
pub fn datatype(o: &Object, description: &str, fields: &J) -> Result<String> {
    let template = crate::new::datatype(s(&o.data, "namespace"), &o.name, description, fields, o.data["table"].as_str())?;
    let fresh = doc(&template)?;
    let schema = fresh.root_element();
    let d = doc(&o.xml)?;
    let root = d.root_element();
    let ct = root.child("complexType").context("Missing complex type")?;
    let mut e = Edits::new(&o.xml);
    if description != o.description {
        let note = format!(r#"<documentation xmlns="http://www.w3.org/2001/XMLSchema">{}</documentation>"#, esc(description));
        if let Some(a) = ct.child("annotation") {
            if let Some(n) = a.child("documentation") { definition_text(&mut e, n, description) }
            else if let Some(x) = a.first_child() { e.insert(x.range().start, note) }
            else { e.content(a, note) }
        } else if let Some(x) = ct.first_child() {
            e.insert(x.range().start, format!(r#"<annotation xmlns="http://www.w3.org/2001/XMLSchema">{note}</annotation>"#));
        }
    }
    if fields == &o.data["fields"] { return Ok(e.done()) }
    let seq = ct.child("sequence").context("Missing field sequence")?;
    let old = seq.kids("element");
    let mut items = vec![];
    let mut used = std::collections::HashSet::new();
    for (i, n) in schema.path(&["complexType", "sequence"]).context("Missing field sequence")?.kids("element").into_iter().enumerate() {
        let field = &fields[i];
        // Workbench sends the original name on rename, and null for a new row.
        let name = field.get("originalName").unwrap_or(&field["name"]).as_str().map(str::trim);
        if let Some(j) = old.iter().position(|x| name.is_some() && x.attribute("name") == name) {
            ensure!(used.insert(j), "Two fields refer to the same imported field");
            items.push(datatype::patch(&o.xml, old[j], &o.data["fields"][j], field, n)?);
            continue
        }
        ensure!(field["originalName"].is_null(), "The original field is missing. Reload the data type");
        // A generated prefix can already mean something else on the imported schema.
        let ty = n.attr("type").context("Missing type")?;
        let (prefix, _) = ty.split_once(':').context("Missing namespace")?;
        let mut bindings = String::new();
        for p in ["xsd", prefix] {
            let uri = n.lookup_namespace_uri(Some(p)).context("Unknown namespace")?;
            if seq.lookup_namespace_uri(Some(p)) != Some(uri) {
                bindings.push_str(&format!(r#" xmlns:{p}="{}""#, crate::xml::esc_attr(uri)));
            }
            if prefix == "xsd" { break }
        }
        items.push(template[n.range()].replacen("<xsd:element", &format!("<xsd:element{bindings}"), 1));
    }
    for (tag, key) in [("import", "namespace"), ("include", "schemaLocation")] {
        for n in schema.kids(tag) {
            if !root.kids(tag).iter().any(|x| x.attr(key) == n.attr(key)) {
                e.insert(ct.range().start, format!("{}\n  ", template[n.range()].replacen("/>", r#" xmlns:xsd="http://www.w3.org/2001/XMLSchema"/>"#, 1)));
            }
        }
    }
    e.members(seq, &old, items, "\n      ");
    Ok(e.done())
}

// ---- Integrations and connected systems ----

/// A setting as typed XML: plain text, `{"$expr": ".."}`, a number, yes/no, or nothing.
fn value_xml(tag: &str, v: &J) -> String {
    let (t, x) = match v {
        J::Object(m) if m.contains_key("$expr") => ("a:Expression", esc(v["$expr"].as_str().unwrap_or(""))),
        J::Bool(b) => ("xsd:boolean", b.to_string()),
        J::Number(n) => ("xsd:int", n.to_string()),
        J::String(t) => ("xsd:string", esc(t)),
        _ => ("xsd:string", String::new()),
    };
    if x.is_empty() { format!("<{tag} xsi:type=\"{t}\"/>") } else { format!("<{tag} xsi:type=\"{t}\">{x}</{tag}>") }
}
fn named_pairs(v: &J) -> impl Iterator<Item = &J> {
    v.as_array().into_iter().flatten().filter(|p| !s(p, "name").trim().is_empty())
}
fn pair_xml(p: &J) -> String {
    format!("\n                    <item>\n                        <a:name>{}</a:name>\n                        {}\n                    </item>", esc(s(p, "name").trim()), value_xml("a:value", &p["value"]))
}
fn pairs_xml(tag: &str, v: &J) -> String {
    let items: String = named_pairs(v).map(pair_xml).collect();
    if items.is_empty() { format!("<{tag} xsi:type=\"a:NameValue?list\"/>") } else { format!("<{tag} xsi:type=\"a:NameValue?list\">{items}\n                </{tag}>") }
}
fn blank(v: &J) -> bool { matches!(v, J::Null) || v == "" || v.as_array().is_some_and(|a| a.is_empty()) }
/// Replaces `tag` inside a settings dictionary when its value differs.
fn put(e: &mut Edits, d: Node, tag: &str, v: &J, pairs: bool) -> Result<()> {
    let Some(n) = d.child(tag) else {
        if blank(v) { return Ok(()) }
        let at = d.last_element_child().context("These settings are empty")?.range().end;
        e.insert(at, format!("\n                {}", if pairs { pairs_xml(tag, v) } else { value_xml(tag, v) }));
        return Ok(());
    };
    let old = typed(n);
    if old == *v || blank(&old) && blank(v) { return Ok(()) }
    // Appending a header must not reserialize previous values or strip attributes.
    if let Some(existing) = old.as_array().filter(|_| pairs) {
        let mut next = named_pairs(v);
        if existing.iter().all(|item| Some(item) == next.next()) {
            let mut more: String = next.map(pair_xml).collect();
            if !more.is_empty() {
                if let Some(last) = n.last_child() { e.insert(last.range().end, more) }
                else { more.push_str("\n                "); e.content(n, more) }
            }
            return Ok(())
        }
    }
    // Multipart bodies and other structures aren't edited here, so they are never flattened
    if !pairs && (old.is_array() || old.is_object() && old.get("$expr").is_none()) { bail!("The {tag} of this integration has a structure the integration editor can't edit yet") }
    e.replace(n, if pairs { pairs_xml(tag, v) } else { value_xml(tag, v) });
    Ok(())
}
fn dict<'a, 'i>(n: Node<'a, 'i>, k: &str) -> Result<Node<'a, 'i>> { n.child(k).and_then(|x| x.child("Dictionary")).with_context(|| format!("This object has no {k}")) }

pub const METHODS: &[&str] = &["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS", "TRACE"];

/// Applies Designer's integration settings. Settings left out stay as they are.
pub fn integration(xml: &str, c: &J) -> Result<String> {
    let d = doc(xml)?;
    let n = d.root_element().child("outboundIntegration").context("This isn't an integration")?;
    let (shared, config) = (dict(n, "sharedConfigParameters")?, dict(n, "configParameters")?);
    let mut e = Edits::new(xml);
    for k in ["url", "relativePath"] { if let Some(v) = c.get(k) { put(&mut e, shared, k, v, false)? } }
    if let Some(m) = c["method"].as_str() { if !METHODS.contains(&m) { bail!("{m} isn't an HTTP method") } }
    if let Some(t) = c.get("timeout") { if !t.as_i64().is_some_and(|t| (1..=60).contains(&t)) { bail!("The timeout must be from 1 to 60 seconds") } }
    for k in ["method", "timeout", "contentType", "body", "automaticallyConvert"] { if let Some(v) = c.get(k) { put(&mut e, config, k, v, false)? } }
    for k in ["parameters", "headers", "parts", "fields"] { if let Some(v) = c.get(k) { put(&mut e, config, k, v, true)? } }
    // AI skills: what to ask and how long the answer may be
    if let Some(t) = c.get("maxTokens") { if !t.as_i64().is_some_and(|t| (1..=128_000).contains(&t)) { bail!("The maximum tokens must be from 1 to 128000") } }
    for k in ["instructions", "prompt", "maxTokens", "documents"] { if let Some(v) = c.get(k) { put(&mut e, config, k, v, false)? } }
    if c.get("type").is_some() { bail!("An integration's type can't be changed") }
    if let Some(v) = c["write"].as_bool() { if let Some(x) = n.child("isWrite") { e.text(x, if v { "true" } else { "false" }) } }
    if let Some(u) = c["connectedSystem"].as_str() {
        let on = if u.is_empty() { "false" } else { "true" };
        if let Some(x) = n.child("connectedSystemUuid") { e.text(x, u) }
        if let Some(x) = n.child("isConnectedSystemConnectionOptionSelected") { e.text(x, on) }
        if let Some(x) = shared.child("isInheritedUrlOptionSelected") { e.text(x, on) }
    }
    Ok(e.done())
}
/// Makes a new integration an AI skill. Only done when Designer creates one.
pub fn ai_skill(xml: &str) -> Result<String> {
    let d = doc(xml)?;
    let n = d.root_element().child("outboundIntegration").context("This isn't an integration")?;
    let t = n.child("integrationType").context("This integration has no type")?;
    ensure!(t.all_text() == "system.http", "Only a new HTTP integration can become an AI skill");
    let mut e = Edits::new(xml);
    e.text(t, "papillon.ai");
    integration(&e.done(), &json!({ "write": true, "maxTokens": 4096, "prompt": { "$expr": "" } }))
}
/// Applies a connected system's address and sign-in type. Secrets never go into the XML.
pub fn connected_system(xml: &str, c: &J) -> Result<String> {
    let d = doc(xml)?;
    let n = d.root_element().child("connectedSystem").context("This isn't a connected system")?;
    let shared = dict(n, "sharedConfigParameters")?;
    let mut e = Edits::new(xml);
    if let Some(v) = c.get("baseUrl") { put(&mut e, shared, "baseUrl", v, false)? }
    if let Some(a) = c["authType"].as_str() {
        if !matches!(a, "None" | "Basic" | "OAuthClientCredentials" | "OAuthAuthorizationCode") { bail!("Unknown connected system sign-in method") }
        if shared.child("authType").is_some_and(|x| x.all_text() != a) {
            put(&mut e, shared, "authType", &json!(a), false)?;
            let body = if a == "Basic" { "<authDetails xsi:type=\"a:OutboundIntegrationAuthBasic\">\n                    <a:username xsi:type=\"a:EncryptedText\"/>\n                    <a:password xsi:type=\"a:EncryptedText\"/>\n                    <a:isPreemptive>true</a:isPreemptive>\n                </authDetails>" } else { "<authDetails xsi:type=\"xsd:string\"/>" };
            if let Some(x) = shared.child("authDetails") { e.replace(x, body.into()) }
        }
    }
    Ok(e.done())
}

// ---- Group types and groups ----

/// Where an element's closing tag starts, to add a child at its end.
fn close_of(xml: &str, n: Node) -> usize { let r = n.range(); r.start + xml[r.clone()].rfind("</").unwrap_or(r.len()) }

const ATTR_TYPES: &[&str] = &["Text", "Number (Integer)", "Number (Decimal)", "Date", "Boolean", "User", "Group"];

/// Replaces the attributes a group type defines: `[{name, type}]`.
pub fn group_type(xml: &str, c: &J) -> Result<String> {
    let d = doc(xml)?;
    let n = d.root_element().child("groupType").context("This isn't a group type")?;
    let mut seen = std::collections::HashSet::new();
    let mut body = String::new();
    for a in c["attributes"].as_array().into_iter().flatten() {
        let (name, ty) = (s(a, "name").trim(), if s(a, "type").is_empty() { "Text" } else { s(a, "type") });
        ensure!(!name.is_empty() && name.len() <= 100 && name.chars().all(|c| c.is_alphanumeric() || c == ' ' || c == '_'), "Name attributes with letters, numbers, spaces or underscores");
        ensure!(ATTR_TYPES.contains(&ty), "Choose one of these types: {}", ATTR_TYPES.join(", "));
        ensure!(seen.insert(name.to_lowercase()), "There are two attributes named {name}");
        body += &format!("\n            <attribute>\n                <name>{}</name>\n                <type>{}</type>\n            </attribute>", esc(name), esc(ty));
    }
    ensure!(seen.len() <= 50, "A group type can have up to 50 attributes");
    let x = if body.is_empty() { "<attributes/>".to_string() } else { format!("<attributes>{body}\n        </attributes>") };
    let mut e = Edits::new(xml);
    match n.child("attributes") { Some(a) => e.replace(a, x), None => e.insert(close_of(xml, n), format!("    {x}\n    ")) }
    Ok(e.done())
}

/// Updates the group type, attributes or explicit package membership.
pub fn group(xml: &str, c: &J, defined: &[J]) -> Result<String> {
    let d = doc(xml)?;
    let n = d.root_element().child("group").context("This isn't a group")?;
    let mut e = Edits::new(xml);
    if let Some(remove) = c.get("removeSubgroup") {
        let id = remove.as_str().filter(|id| !id.trim().is_empty()).context("Choose a packaged subgroup")?;
        let groups = d.root_element().child("members").and_then(|m| m.child("groups")).context("No packaged subgroups")?;
        let mut found = false;
        for member in groups.kids("groupUuid").into_iter().filter(|u| u.all_text() == id) {
            e.replace(member, String::new());
            found = true;
        }
        ensure!(found, "This subgroup isn't in the package");
    }
    if let Some(id) = c["addSubgroup"].as_str() {
        let members = d.root_element().child("members").context("Missing group members")?;
        let tag = format!("<groupUuid>{}</groupUuid>", esc(id));
        if let Some(groups) = members.child("groups") {
            let old = groups.kids("groupUuid");
            ensure!(!old.iter().any(|u| u.all_text() == id), "This subgroup is already included");
            if let Some(last) = groups.last_child() { e.insert(last.range().end, tag) }
            else { e.content(groups, tag) }
        } else if let Some(last) = members.last_child() { e.insert(last.range().end, format!("<groups>{tag}</groups>")) }
        else { e.content(members, format!("<groups>{tag}</groups>")) }
    }
    if let Some(t) = c["groupType"].as_str() {
        let t = if t.is_empty() { "SYSTEM_GROUP_TYPE_CUSTOM" } else { t };
        match n.child("groupTypeUuid") { Some(x) => e.replace(x, format!("<groupTypeUuid>{}</groupTypeUuid>", esc(t))), None => e.insert(close_of(xml, n), format!("    <groupTypeUuid>{}</groupTypeUuid>\n    ", esc(t))) }
    }
    if let Some(m) = c["attributes"].as_object() {
        let mut body = String::new();
        for (k, v) in m {
            let ty = defined.iter().find(|a| s(a, "name").eq_ignore_ascii_case(k)).map(|a| s(a, "type")).with_context(|| format!("The group's type has no attribute named {k}"))?;
            let v = match v { J::String(t) => t.clone(), J::Null => String::new(), x => x.to_string() };
            if v.is_empty() { continue }
            ensure!(v.len() <= 4000, "Keep {k} under 4,000 characters");
            match ty {
                "Number (Integer)" => ensure!(v.trim().parse::<i64>().is_ok(), "{k} must be a whole number"),
                "Number (Decimal)" => ensure!(v.trim().parse::<f64>().is_ok_and(f64::is_finite), "{k} must be a number"),
                "Boolean" => ensure!(matches!(v.as_str(), "true" | "false"), "{k} must be true or false"),
                "Date" => ensure!(v.len() == 10 && v.as_bytes()[4] == b'-' && v.as_bytes()[7] == b'-', "{k} must be a date like 2026-12-31"),
                _ => {}
            }
            body += &format!("\n            <attribute>\n                <name>{}</name>\n                <value>{}</value>\n            </attribute>", esc(k), esc(&v));
        }
        let x = if body.is_empty() { "<attributes/>".to_string() } else { format!("<attributes>{body}\n        </attributes>") };
        match n.child("attributes") { Some(a) => e.replace(a, x), None => e.insert(close_of(xml, n), format!("    {x}\n    ")) }
    }
    Ok(e.done())
}

// ---- Decisions ----

/// The arguments of a decision-table call such as `dd_dr`, without its prefix.
fn call<'e>(e: &'e Expr, want: &str) -> Option<&'e [Arg]> {
    let ExprKind::Call(f, a) = &e.kind else { return None };
    let n = match &f.kind { ExprKind::Ref(id) => sysrule(id)?, ExprKind::Name(d, n) if d == "a" => n, _ => return None };
    n.eq_ignore_ascii_case(want).then_some(a)
}
fn arg<'e>(a: &'e [Arg], k: &str) -> Option<&'e Expr> { a.iter().find(|x| x.name.as_deref() == Some(k)).map(|x| &*x.value) }
fn items(e: Option<&Expr>) -> Vec<&Expr> { match e.map(|e| &e.kind) { Some(ExprKind::List(v)) => v.iter().map(|x| &**x).collect(), Some(_) => vec![e.unwrap()], None => vec![] } }

/// A decision table as data. Cells hold expression text.
pub fn decision(src: &str) -> Option<J> {
    let ast = papillon_expr::parse(src).ok()?;
    let mut table = None;
    walk(&ast, &mut |e| if table.is_none() && call(e, "dd_dd").is_some() { table = Some(e.clone()) });
    let table = table?;
    let a = call(&table, "dd_dd")?;
    let text = |e: Option<&Expr>| e.map_or("", |e| src.get(e.span.0..e.span.1).unwrap_or("")).to_string();
    let lit = |e: Option<&Expr>| match e.map(|e| &e.kind) { Some(ExprKind::Lit(v)) => v.to_text(), _ => String::new() };
    let int = |e: Option<&Expr>| lit(e).parse::<i64>().unwrap_or(0);
    let word = |e: Option<&Expr>, f: &str| e.and_then(|e| call(e, f)).and_then(|a| a.first()).map_or(String::new(), |x| lit(Some(&x.value)));
    let ty = |e: Option<&Expr>| text(e).trim_matches('\'').trim_start_matches("type!").rsplit('}').next().unwrap_or("Text").to_string();
    let extra = |a: &[Arg], known: &[&str]| -> String { a.iter().filter_map(|x| { let n = x.name.as_deref()?; (!known.contains(&n)).then(|| format!(", '{n}': {}", text(Some(&x.value)))) }).collect() };
    let outs = |e: Option<&Expr>| -> J { items(e).into_iter().filter_map(|o| call(o, "dd_dro")).map(|o| json!({ "output": int(arg(o, "decisionOutputId")), "expression": text(arg(o, "value")) })).collect() };
    Some(json!({
        "hitPolicy": word(arg(a, "hitPolicy"), "dd_dhp"),
        "inputs": items(arg(a, "inputs")).into_iter().filter_map(|i| call(i, "dd_di")).map(|i| json!({ "id": int(arg(i, "id")), "name": lit(arg(i, "name")), "type": ty(arg(i, "type")), "extra": extra(i, &["id", "name", "type"]) })).collect::<Vec<_>>(),
        "outputs": items(arg(a, "outputs")).into_iter().filter_map(|i| call(i, "dd_do")).map(|i| json!({ "id": int(arg(i, "id")), "name": lit(arg(i, "name")), "type": ty(arg(i, "type")), "list": text(arg(i, "returnListType")).starts_with("true"), "extra": extra(i, &["id", "name", "type", "returnListType"]) })).collect::<Vec<_>>(),
        "rules": items(arg(a, "rules")).into_iter().filter_map(|r| call(r, "dd_dr")).map(|r| json!({
            "inputs": items(arg(r, "inputs")).into_iter().filter_map(|i| call(i, "dd_dri")).map(|i| { let op = arg(i, "operator").and_then(|o| call(o, "dd_dop")).unwrap_or(&[]); json!({ "input": int(arg(i, "decisionInputId")), "operator": word(arg(op, "operator"), "dd_dopt"), "a": { "expression": text(arg(op, "value1")) }, "b": { "expression": text(arg(op, "value2")) } }) }).collect::<Vec<_>>(),
            "outputs": outs(arg(r, "outputs")),
        })).collect::<Vec<_>>(),
        "defaults": outs(arg(a, "defaultOutputs")),
    }))
}
const DT: &str = "http://www.appian.com/ae/types/2009";
/// Replace existing cells by source span. Row and cell identifiers need not
/// be sequential. Verify the result against the requested table before using it.
fn patch_cells(src: &str, table: &J) -> Option<String> {
    let ast = papillon_expr::parse(src).ok()?;
    let mut edits = Edits::new(src);
    let mut definition = None;
    walk(&ast, &mut |e| {
        if definition.is_none() && call(e, "dd_dd").is_some() { definition = Some(e.clone()) }
        if let Some(key) = call(e, "decisiondesigner_cache").and_then(|a| arg(a, "versionKey")) {
            edits.replace_range(key.span.0, key.span.1, format!("\"{}\"", crate::new::id()));
        }
    });
    let dd = call(definition.as_ref()?, "dd_dd")?;
    let mut patch = |expr: Option<&Expr>, value: &J| {
        if let Some(x) = expr {
            let v = s(value, "expression").trim();
            if !v.is_empty() { edits.replace_range(x.span.0, x.span.1, v.to_string()) }
        }
    };
    for (i, row) in items(arg(dd, "rules")).into_iter().enumerate() {
        let rule = call(row, "dd_dr")?;
        let data = &table["rules"][i];
        for (j, cell) in items(arg(rule, "inputs")).into_iter().enumerate() {
            let op = call(arg(call(cell, "dd_dri")?, "operator")?, "dd_dop")?;
            patch(arg(op, "value1"), &data["inputs"][j]["a"]);
            patch(arg(op, "value2"), &data["inputs"][j]["b"]);
        }
        for (j, cell) in items(arg(rule, "outputs")).into_iter().enumerate() {
            patch(arg(call(cell, "dd_dro")?, "value"), &data["outputs"][j]);
        }
    }
    for (j, cell) in items(arg(dd, "defaultOutputs")).into_iter().enumerate() {
        patch(arg(call(cell, "dd_dro")?, "value"), &table["defaults"][j]);
    }
    let result = edits.done();
    (decision(&result)? == *table).then_some(result)
}

/// Writes a decision table back, with its inputs and outputs. The table gets a new version key, as the key names a cached copy.
pub fn set_decision(o: &Object, t: &J) -> Result<String> {
    let q = |x: &str| format!("\"{}\"", x.replace('"', "\"\""));
    let f = |n: &str| format!("#\"SYSTEM_SYSRULES_{n}\"");
    let (ins, outs) = (t["inputs"].as_array().cloned().unwrap_or_default(), t["outputs"].as_array().cloned().unwrap_or_default());
    if ins.is_empty() || outs.is_empty() { bail!("A decision needs at least one input and one output") }
    for l in [&ins, &outs] { let mut seen = std::collections::HashSet::new(); for i in l { let n = s(i, "name"); if n.is_empty() || !n.chars().all(|c| c.is_alphanumeric() || c == '_') || n.starts_with(|c: char| c.is_ascii_digit()) { bail!("Name inputs and outputs with letters, numbers and _") } if !seen.insert(n.to_lowercase()) { bail!("Two columns are named {n}") } } }
    let policy = s(t, "hitPolicy");
    if !matches!(policy, "UNIQUE" | "FIRST" | "RULE_ORDER") { bail!("Choose how many rows can match") }
    let restriction = |i: &J, k: &str| if s(i, "extra").is_empty() { format!(", 'restrictionType': {}(\"NONE\")", f(k)) } else { s(i, "extra").to_string() };
    let tname = |i: &J| format!("'type!{{{DT}}}{}'", s(i, "type"));
    // Real exports number input cells, output cells and default cells separately
    let (mut ni, mut no, mut nd) = (0, 0, 0);
    let cell = |list: &J, n: &mut i32| -> Result<String> {
        let mut v = vec![];
        for o in &outs {
            let x = list.as_array().into_iter().flatten().find(|x| x["output"] == o["id"]).map_or("", |x| s(x, "expression")).trim().to_string();
            if !x.is_empty() { papillon_expr::parse(&x).with_context(|| format!("{}: {x}", s(o, "name")))?; }
            *n += 1;
            v.push(format!("{}('id': {n}, 'decisionOutputId': {}{})", f("dd_dro"), o["id"], if x.is_empty() { String::new() } else { format!(", 'value': {x}") }));
        }
        Ok(v.join(", "))
    };
    let mut rules = vec![];
    for (k, r) in t["rules"].as_array().into_iter().flatten().enumerate() {
        let mut v = vec![];
        for i in &ins {
            let c = r["inputs"].as_array().into_iter().flatten().find(|x| x["input"] == i["id"]).cloned().unwrap_or(json!({}));
            let op = Some(s(&c, "operator")).filter(|x| !x.is_empty()).unwrap_or("ANY");
            if !op.chars().all(|c| c.is_ascii_uppercase() || c == '_') { bail!("{op} isn't a comparison") }
            let mut args = format!("'operator': {}({})", f("dd_dopt"), q(op));
            for (p, want) in [("a", !matches!(op, "ANY" | "IS_NULL" | "IS_NOT_NULL")), ("b", matches!(op, "BETWEEN" | "FROM"))] {
                if !want { continue }
                let x = s(&c[p], "expression").trim();
                if x.is_empty() { bail!("Row {} needs a value for {}", k + 1, s(i, "name")) }
                papillon_expr::parse(x).with_context(|| format!("Row {}, {}", k + 1, s(i, "name")))?;
                args += &format!(", '{}': {x}", if p == "a" { "value1" } else { "value2" });
            }
            ni += 1;
            v.push(format!("{}('id': {ni}, 'decisionInputId': {}, 'operator': {}({args}))", f("dd_dri"), i["id"], f("dd_dop")));
        }
        rules.push(format!("{}('id': {}, 'inputs': {{{}}}, 'outputs': {{{}}})", f("dd_dr"), k + 1, v.join(", "), cell(&r["outputs"], &mut no)?));
    }
    let def = format!("fn!override_exception_appian_internal(fn!with(local!decisiondefinition: a!decisiondesigner_cache(uuid: \"{}\",versionKey: \"{}\",value: {}('hitPolicy': {}({}), 'inputs': {{{}}}, 'outputs': {{{}}}, 'rules': {{{}}}, 'isUnique': {}, 'defaultOutputs': {{{}}})),{}(decisionDefinition:local!decisiondefinition,executionInputs:{{{}}})))",
        o.uuid, crate::new::id(), f("dd_dd"), f("dd_dhp"), q(policy),
        ins.iter().map(|i| format!("{}('name': {}, 'type': {}, 'id': {}{})", f("dd_di"), q(s(i, "name")), tname(i), i["id"], restriction(i, "dd_dirt"))).collect::<Vec<_>>().join(", "),
        outs.iter().map(|i| format!("{}('id': {}, 'name': {}, 'type': {}{}, 'returnListType': {})", f("dd_do"), i["id"], q(s(i, "name")), tname(i), restriction(i, "dd_dort"), i["list"] == true)).collect::<Vec<_>>().join(", "),
        rules.join(", "), policy == "UNIQUE", cell(&t["defaults"], &mut nd)?, f("dd_exr"),
        ins.iter().map(|i| format!("{}(decisionInputId:{},value:'ri!{}')", f("dd_dei"), i["id"], s(i, "name"))).collect::<Vec<_>>().join(","));
    papillon_expr::parse(&def).context("The table can't be written as an expression")?;
    let d = doc(&o.xml)?;
    let n = d.root_element().child("decision").context("This isn't a decision")?;
    let mut e = Edits::new(&o.xml);
    let x = n.child("definition").context("This decision has no table")?;
    let original = x.all_text();
    if let Some(old) = decision(&original) {
        if old == *t { return Ok(o.xml.clone()) }
        if old["inputs"] == t["inputs"] && old["outputs"] == t["outputs"] && !n.kids("namedTypedValue").is_empty() {
            e.text(x, &patch_cells(&original, t).unwrap_or(def));
            if let Some(h) = n.child("hitPolicy") { e.text(h, policy) }
            return Ok(e.done())
        }
    }
    e.text(x, &def);
    let old = n.kids("namedTypedValue");
    let ps: Vec<String> = ins.iter().map(|i| { let p = Param { name: s(i, "name").into(), ty: s(i, "type").into(), description: String::new() }; old.iter().find(|x| x.txt("name") == p.name && x.child("type").is_some_and(|t| (t.txt("namespace"), t.txt("name")) == split_type(&p.ty))).map_or_else(|| param_xml(&p), |x| o.xml[x.range()].to_string()) }).collect();
    match (old.first(), old.last()) { (Some(a), Some(b)) => e.replace_range(a.range().start, b.range().end, ps.join("\n        ")), _ => e.insert(x.range().end, format!("\n        {}", ps.join("\n        "))) }
    if let Some(m) = n.child("outputMetadataList") { e.content(m, outs.iter().map(|i| format!("\n            <outputMetadata>\n                <outputId>{}</outputId>\n                <nameRef>{}</nameRef>\n                <typeName>{{{DT}}}{}{}</typeName>\n            </outputMetadata>", i["id"], esc(s(i, "name")), esc(s(i, "type")), if i["list"] == true { "?list" } else { "" })).collect::<String>() + "\n        ") }
    if let Some(h) = n.child("hitPolicy") { e.text(h, policy) }
    Ok(e.done())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{new, parse_object};
    fn make(kind: &str) -> Object { let (_, p, x) = new::object(&new::Spec { kind, name: "X_y", description: "", parent: "p", expression: "", ty: "", values: &[], params: &[], url: "", method: "GET" }).unwrap(); parse_object(&p, &x).unwrap() }

    #[test] fn remove_only_the_selected_packaged_subgroup() {
        let xml = r#"<groupHaul><group><name>Desk</name></group>
            <members><users><userUuid>a</userUuid></users><groups keep="yes"><groupUuid>b</groupUuid><!--keep--><groupUuid>a</groupUuid><groupUuid>a</groupUuid></groups></members>
            <admins><groups><groupUuid>a</groupUuid></groups></admins></groupHaul>"#;
        let changed = group(xml, &json!({"removeSubgroup":"a"}), &[]).unwrap();
        assert_eq!(changed, xml.replace("<groupUuid>a</groupUuid><groupUuid>a</groupUuid>", ""));
        for id in [json!("a"), json!(""), json!(true)] {
            assert!(group(&changed, &json!({"removeSubgroup":id}), &[]).is_err());
        }
    }

    #[test] fn swap_and_readd_packaged_subgroups() {
        let original = make("group");
        let one = group(&original.xml, &json!({"addSubgroup":"a"}), &[]).unwrap();
        let two = group(&one, &json!({"removeSubgroup":"a","addSubgroup":"b"}), &[]).unwrap();
        assert_eq!(parse_object(&original.path, &two).unwrap().data["groups"], json!(["b"]));
        let empty = group(&two, &json!({"removeSubgroup":"b"}), &[]).unwrap();
        assert_eq!(parse_object(&original.path, &empty).unwrap().data["groups"], json!([]));
        assert_eq!(group(&empty, &json!({"addSubgroup":"a"}), &[]).unwrap(), one);
    }

    #[test] fn additive_schema_edits_leave_existing_mappings_in_place() {
        let fields = json!([{"name":"id", "type":"Integer", "key":true}]);
        let xml = new::datatype("urn:local", "Parcel", "", &fields, Some("parcel")).unwrap()
            .replace("@Id @GeneratedValue", "@Id @Column(unique=true)");
        let o = parse_object("datatype/parcel.xsd", &xml).unwrap();
        let mut more = fields;
        more.as_array_mut().unwrap().push(json!({"name":"memo","type":"Text"}));
        let x = datatype(&o, "", &more).unwrap();
        let start = x.find("\n      <xsd:element nillable=\"true\" name=\"memo\"").unwrap();
        assert_eq!(format!("{}{}", &x[..start], &x[x.find("\n    </xsd:sequence>").unwrap()..]), xml);
        let mut entities = json!([{"uuid":"a","name":"parcels","type":"{urn:local}Parcel"}]);
        let store = new::data_store("id", "Warehouse", "", &entities).unwrap()
            .replace("jdbc/Papillon", "jdbc/Other").replace("<entities>", "<entities><!--notes-->");
        let o = parse_object("dataStore/id.xml", &store).unwrap();
        entities.as_array_mut().unwrap().push(json!({"uuid":"b","name":"returns","type":"{urn:local}Parcel"}));
        let changed = data_store(&o, "Warehouse", "", &entities).unwrap();
        assert_eq!(changed.replace("\n            <entity>\n                <uuid>b</uuid>\n                <name>returns</name>\n                <type>{urn:local}Parcel</type>\n            </entity>", ""), store);
        assert_eq!(parse_object(&o.path, &changed).unwrap().data["entities"], entities);
    }

    #[test] fn changing_a_cell_keeps_identifiers_and_output_metadata() {
        let o = make("decision");
        let mut t = decision(s(&o.data, "definition")).unwrap();
        t["rules"] = json!([{"inputs":[{"input":1,"operator":"ANY"}],"outputs":[{"output":1,"expression":"17"}]}]);
        let x = set_decision(&o, &t).unwrap().replace("dd_dr\"('id': 1", "dd_dr\"('id': 78")
            .replace("</outputMetadata>", "<extra>keep</extra></outputMetadata>");
        let old = parse_object(&o.path, &x).unwrap();
        let mut t = decision(s(&old.data, "definition")).unwrap();
        t["rules"][0]["outputs"][0]["expression"] = json!("29");
        let y = set_decision(&old, &t).unwrap();
        assert!(y.contains("dd_dr\"('id': 78") && y.contains("<extra>keep</extra>"));
        assert_eq!(decision(s(&parse_object(&o.path, &y).unwrap().data, "definition")), Some(t));
    }

    #[test] fn decision_table_survives_a_round_trip() {
        let o = make("decision");
        let mut t = decision(o.data["definition"].as_str().unwrap()).unwrap();
        assert_eq!((t["hitPolicy"].as_str(), t["inputs"][0]["type"].as_str()), (Some("UNIQUE"), Some("Text")));
        t["inputs"] = json!([{ "id": 1, "name": "cost", "type": "Decimal" }, { "id": 2, "name": "kind", "type": "Text", "extra": ", 'restrictionType': #\"SYSTEM_SYSRULES_dd_dirt\"(\"LIST\")" }]);
        t["rules"] = json!([{ "inputs": [{ "input": 1, "operator": "BETWEEN", "a": { "expression": "1" }, "b": { "expression": "-2.5" } }, { "input": 2, "operator": "EQUALS", "a": { "expression": "\"a \"\"b\"\" <c>\"" } }], "outputs": [{ "output": 1, "expression": "cons!Z" }] }]);
        let x = parse_object(&o.path, &set_decision(&o, &t).unwrap()).unwrap();
        let u = decision(x.data["definition"].as_str().unwrap()).unwrap();
        assert_eq!((&u["rules"][0]["inputs"][1]["a"]["expression"], &u["rules"][0]["inputs"][0]["b"]["expression"], &u["rules"][0]["outputs"][0]["expression"]), (&json!("\"a \"\"b\"\" <c>\""), &json!("-2.5"), &json!("cons!Z")));
        // Restrictions Designer doesn't edit are kept
        assert_eq!(u["inputs"][1]["extra"], t["inputs"][1]["extra"]);
        assert_eq!(x.data["params"].as_array().unwrap().iter().map(|p| p["name"].as_str().unwrap()).collect::<Vec<_>>(), ["cost", "kind"]);
        t["rules"][0]["inputs"][0]["a"]["expression"] = json!("");
        assert!(set_decision(&o, &t).unwrap_err().to_string().contains("Row 1"));
    }
    #[test] fn first_header_keeps_list_metadata_and_comments() {
        let xml = r#"<settings><headers type="NameValue?list" custom="keep"><!--note--></headers></settings>"#;
        let doc = doc(xml).unwrap();
        let mut e = Edits::new(xml);
        let v = json!([{"name":"X-Light","value":"amber"}]);
        put(&mut e, doc.root_element(), "headers", &v, true).unwrap();
        let changed = e.done();
        assert_eq!(changed.replace(&pair_xml(&v[0]), ""), xml);
    }
    #[test] fn integration_settings() {
        let o = make("integration");
        let c = json!({ "url": { "$expr": "\"https://a.example/\" & ri!id" }, "method": "POST", "timeout": 20, "headers": [{ "name": "X-A", "value": "1 < 2" }, { "name": "", "value": "dropped" }], "body": { "$expr": "a!toJson(ri!x)" }, "write": true, "connectedSystem": "cs1" });
        let x = integration(&o.xml, &c).unwrap();
        let p = parse_object(&o.path, &x).unwrap();
        assert_eq!((&p.data["shared"]["url"], &p.data["config"]["headers"], &p.data["config"]["body"]), (&c["url"], &json!([{ "name": "X-A", "value": "1 < 2" }]), &c["body"]));
        assert_eq!((p.data["write"].as_bool(), p.data["connectedSystem"].as_str(), p.data["config"]["timeout"].as_i64()), (Some(true), Some("cs1"), Some(20)));
        assert_eq!(integration(&x, &c).unwrap().len(), x.len(), "saving again changes nothing");
        let marked = x.replace("<item>", "<item keep=\"yes\">");
        let headers = json!({"headers":[{"name":"X-A","value":"1 < 2"},{"name":"X-B","value":"two"}]});
        let added = integration(&marked, &headers).unwrap();
        assert_eq!(added.replace(&pair_xml(&headers["headers"][1]), ""), marked);
        assert!(integration(&x, &json!({ "method": "STEAL" })).is_err());
    }
    #[test] fn connected_system_never_holds_a_secret() {
        let o = make("connectedSystem");
        let x = connected_system(&o.xml, &json!({ "baseUrl": "https://a.example/v1", "authType": "Basic" })).unwrap();
        let p = parse_object(&o.path, &x).unwrap();
        assert_eq!((p.data["shared"]["baseUrl"].as_str(), p.data["shared"]["authType"].as_str()), (Some("https://a.example/v1"), Some("Basic")));
        assert!(x.contains("<a:password xsi:type=\"a:EncryptedText\"/>"));
    }
}
