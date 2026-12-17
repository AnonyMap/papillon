//! Decode record-level grants into the same stored filters Designer writes.
//! Only direct children count. Action and view security have their own scope.
use crate::xml::NodeX;
use roxmltree::Node;
use serde_json::{json, Value as J};

/// None means the record must stay restricted. Never apply a partial policy.
pub fn rules(n: Node, fields: &[J]) -> Option<Vec<J>> {
    let mut rules = vec![];
    let mut restricted = false;
    for cfg in n.children().filter(Node::is_element) {
        let tag = cfg.tag_name().name();
        if tag != "securityCfg" && !tag.contains("LevelSecurity") { continue }
        if !matches!(tag, "securityCfg" | "recordRowLevelSecurityCfg") { return None }
        restricted = true;
        match cfg.txt("isActive").as_str() {
            "false" => continue,
            "true" => {}
            "" if tag == "securityCfg" && cfg.child("isActive").is_none() => {}
            _ => return None,
        }
        let id = n.attr("uuid")?;
        let (groups, conditions) = policy(&cfg, &id, fields)?;
        let conditions = conditions.into_iter().map(|c| match c {
            Condition::Owner(f) => join("OR", f.iter().map(|f| format!("a!queryFilter(field: {f}, operator: \"=\", value: loggedInUser())")).collect()),
            Condition::Compare(f, op, v) => Some(format!("a!queryFilter(field: {f}, operator: \"{op}\", value: {v})")),
        }).collect::<Option<Vec<_>>>()?;
        let expr = join("AND", conditions).unwrap_or_default();
        if !expr.is_empty() { papillon_expr::parse(&expr).ok()?; }
        rules.push(json!({"everyone": groups.is_empty(), "groups":groups, "expr":expr}));
    }
    if restricted && rules.is_empty() { return None }
    Some(rules)
}

enum Condition { Owner(Vec<String>), Compare(String, String, String) }

/// The groups and conditions of one guided security rule. None when any part isn't understood.
fn policy(cfg: &Node, id: &str, fields: &[J]) -> Option<(Vec<String>, Vec<Condition>)> {
    if cfg.children().filter(Node::is_element).any(|x| !matches!(x.tag_name().name(),
        "uuid" | "membershipFilter" | "dataFilter" | "isActive" | "orderIdx")) || cfg.kids("isActive").len() > 1 { return None }
    let read = |k| {
        let nodes = cfg.kids(k);
        if nodes.len() != 1 { return None }
        serde_json::from_str::<J>(&cfg.txt(k)).ok()
    };
    let m = read("membershipFilter")?;
    let d = read("dataFilter")?;
    if !known(&m, &["type", "config"]) || !known(&d, &["type", "config"]) { return None }
    if !safe_id(id) { return None }
    let field = |key: &J, user: bool| {
        let key = key.as_str()?;
        if !safe_id(key) { return None }
        let mut matches = fields.iter().filter(|f| f["uuid"] == key);
        let f = matches.next()?;
        if matches.next().is_some() || f["custom"] == true { return None }
        if user && f["type"].as_str()?.rsplit('}').next()? != "User" { return None }
        Some(format!("#\"urn:appian:record-field:v1:{id}/{key}\""))
    };
    let mut groups = vec![];
    let mut conditions = vec![];
    match m["type"].as_str()? {
        "MEMBERSHIP_ALL" if empty_config(&m) => {}
        "GROUPS" if known(&m["config"], &["uuids"]) => {
            for g in m["config"]["uuids"].as_array()? {
                groups.push(g.as_str().filter(|g| safe_id(g))?.to_string());
            }
            if groups.is_empty() { return None }
        }
        "FIELDS" if known(&m["config"], &["fields"]) => {
            let mut owners = vec![];
            for item in m["config"]["fields"].as_array()? {
                if !known(item, &["type", "uuid"]) || item["type"] != "USER" { return None }
                let owner = field(&item["uuid"], true)?;
                owners.push(owner);
            }
            if owners.is_empty() { return None }
                conditions.push(Condition::Owner(owners));
        }
        _ => return None,
    }
    match d["type"].as_str()? {
        "ALLOW_ALL" if empty_config(&d) => {}
        "ALLOW_WHEN" => {
            let cond = &d["config"];
            if !known(cond, &["target", "operator", "value"]) || !known(&cond["value"], &["type", "value"]) { return None }
            let target = field(&cond["target"], false)?;
            let op = cond["operator"].as_str()?;
            if !matches!(op, "=" | "<" | ">" | "<=" | ">=") || cond["value"]["type"] != "LITERAL" { return None }
            let literal = &cond["value"]["value"];
            let val = match literal["#t"].as_str()? {
                "int" | "Integer" => literal["#v"].as_i64()?.to_string(),
                "boolean" | "Boolean" => literal["#v"].as_bool()?.to_string(),
                "string" | "Text" => format!("\"{}\"", literal["#v"].as_str().filter(|s| !s.is_empty())?.replace('"', "\"\"")),
                _ => return None,
            };
            conditions.push(Condition::Compare(target, op.to_string(), val));
        }
        _ => return None,
    }
    Some((groups, conditions))
}

/// Who may use a record action or view whose security was set up without an expression, as an expression over the
/// record. Empty when it isn't guided. Anything not understood closes it rather than opening it to everyone.
pub fn guided(item: Node, id: &str, fields: &[J]) -> String {
    if item.txt("recordUiSecurityType") != "GUIDED" { return String::new() }
    let rule = || -> Option<String> {
        let cfgs: Vec<Node> = item.children().filter(|c| c.is_element() && matches!(c.tag_name().name(), "securityCfg" | "viewSecurityCfg")).collect();
        let [cfg] = cfgs[..] else { return None };
        let (groups, conditions) = policy(&cfg, id, fields)?;
        let mut all = vec![];
        if !groups.is_empty() { all.push(format!("a!isUserMemberOfGroup(loggedInUser(), {{{}}})", groups.iter().map(|g| format!("\"{g}\"")).collect::<Vec<_>>().join(", "))) }
        for c in conditions {
            all.push(match c {
                Condition::Owner(f) => format!("or({})", f.iter().map(|f| format!("rv!record[{f}] = loggedInUser()")).collect::<Vec<_>>().join(", ")),
                // An empty field matches nothing, as in a database filter
                Condition::Compare(f, op, v) => format!("not(isnull(rv!record[{f}])), rv!record[{f}] {op} {v}"),
            });
        }
        let expr = if all.is_empty() { "true()".into() } else { format!("and({})", all.join(", ")) };
        papillon_expr::parse(&expr).ok()?;
        Some(expr)
    };
    rule().unwrap_or_else(|| "false()".into())
}

fn known(v: &J, keys: &[&str]) -> bool {
    v.as_object().is_some_and(|o| o.keys().all(|k| k == "#t" || keys.contains(&k.as_str())))
}

fn safe_id(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
}

fn empty_config(v: &J) -> bool {
    v.get("config").is_none() || v["config"].as_object().is_some_and(|o|
        o.keys().all(|k| k == "#v" || k == "#t") && v["config"]["#v"] == json!([]))
}

fn join(op: &str, parts: Vec<String>) -> Option<String> {
    match parts.len() {
        0 => None,
        1 => parts.into_iter().next(),
        _ => Some(format!("a!queryLogicalExpression(operator: \"{op}\", filters: {{{}}})", parts.join(", "))),
    }
}

#[test]
fn refuse_unknown_or_inactive_policies() {
    let (_, path, xml) = crate::lists::record_type("Jobs", "Jobs", "", "jobs");
    let cfg = r#"<recordRowLevelSecurityCfg><isActive>true</isActive><membershipFilter>{"type":"GROUPS","config":{"uuids":["_e-123"]}}</membershipFilter><dataFilter>{"type":"ALLOW_ALL"}</dataFilter></recordRowLevelSecurityCfg>"#;
    let read = |body: &str| crate::parse_object(&path, &xml.replace("</recordType>", &format!("{body}</recordType>"))).unwrap().data;
    assert_eq!(read(cfg)["rowSecurity"][0]["groups"][0], "_e-123");
    for bad in [cfg.replace("true", "false"), cfg.replace("GROUPS", "UNKNOWN"), cfg.replace("ALLOW_ALL", "ALLOW_WHEN"), format!("{cfg}<recordRowLevelSecurityV2/>")] {
        let data = read(&bad);
        assert_eq!(data["recordSecurity"], true);
        assert_eq!(data["rowSecurity"], json!([]));
    }
    assert_eq!(read(&format!("<relatedActionCfg>{cfg}</relatedActionCfg>"))["recordSecurity"], false);
}

#[test]
fn guided_actions_and_views_keep_their_limits() {
    let (_, path, xml) = crate::lists::record_type("Jobs", "Jobs", "", "jobs");
    let item = |tag: &str, cfg: &str, members: &str, data: &str| format!("<{tag} uuid=\"a1\"><staticTitle>Add job</staticTitle><staticDescription>Opens a form</staticDescription><recordUiSecurityType>GUIDED</recordUiSecurityType><{cfg}><membershipFilter>{members}</membershipFilter><dataFilter>{data}</dataFilter></{cfg}></{tag}>");
    let read = |body: &str| crate::parse_object(&path, &xml.replace("</recordType>", &format!("{body}</recordType>"))).unwrap().data;
    let (all, any) = (r##"{"type":"MEMBERSHIP_ALL","config":{"#v":[],"#t":"Variant?list"}}"##, r##"{"type":"ALLOW_ALL","config":{"#v":[],"#t":"Variant?list"}}"##);
    let groups = r##"{"type":"GROUPS","config":{"uuids":["_e-1","_e-2"]}}"##;
    let a = &read(&item("recordListActionCfg", "securityCfg", all, any))["actions"][0];
    assert_eq!((&a["title"], &a["titleIsExpr"], &a["description"], &a["guided"]), (&json!("Add job"), &json!(false), &json!("Opens a form"), &json!("true()")));
    assert_eq!(read(&item("relatedActionCfg", "securityCfg", groups, any))["actions"][0]["guided"], r##"and(a!isUserMemberOfGroup(loggedInUser(), {"_e-1", "_e-2"}))"##);
    let views = read(&item("detailViewCfg", "viewSecurityCfg", groups, any))["views"].clone();
    assert_eq!(views.as_array().unwrap().last().unwrap()["guided"], r##"and(a!isUserMemberOfGroup(loggedInUser(), {"_e-1", "_e-2"}))"##);
    // Anything unreadable closes the action
    for (members, data) in [(r##"{"type":"NEW_KIND"}"##, any), (groups, r##"{"type":"ALLOW_WHEN","config":{}}"##), ("", any)] {
        assert_eq!(read(&item("relatedActionCfg", "securityCfg", members, data))["actions"][0]["guided"], "false()");
    }
    assert_eq!(read("<relatedActionCfg uuid=\"a1\"><recordUiSecurityType>GUIDED</recordUiSecurityType></relatedActionCfg>")["actions"][0]["guided"], "false()");
    assert_eq!(read("<relatedActionCfg uuid=\"a1\"><recordUiSecurityType>EXPRESSION</recordUiSecurityType></relatedActionCfg>")["actions"][0]["guided"], "");
    // Until a designer writes a visibility rule of their own
    let closed = xml.replace("</recordType>", "<relatedActionCfg uuid=\"a1\"><visibilityExpr/><recordUiSecurityType>GUIDED</recordUiSecurityType></relatedActionCfg></recordType>");
    let o = crate::parse_object(&path, &closed).unwrap();
    let mut actions = o.data["actions"].clone();
    actions[0]["visible"] = json!("=true()");
    let x = crate::lists::update("recordType", &closed, &json!({"actions": actions})).unwrap();
    let a = &crate::parse_object(&path, &x).unwrap().data["actions"][0];
    assert_eq!((&a["guided"], &a["visible"]), (&json!(""), &json!("=true()")));
}
