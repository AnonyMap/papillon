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
        let id = n.attr("uuid")?;
        if !safe_id(&id) { return None }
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
                    groups.push(g.as_str().filter(|g| safe_id(g))?);
                }
                if groups.is_empty() { return None }
            }
            "FIELDS" if known(&m["config"], &["fields"]) => {
                let mut owners = vec![];
                for item in m["config"]["fields"].as_array()? {
                    if !known(item, &["type", "uuid"]) || item["type"] != "USER" { return None }
                    let owner = field(&item["uuid"], true)?;
                    owners.push(format!("a!queryFilter(field: {owner}, operator: \"=\", value: loggedInUser())"));
                }
                conditions.push(join("OR", owners)?);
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
                conditions.push(format!("a!queryFilter(field: {target}, operator: \"{op}\", value: {val})"));
            }
            _ => return None,
        }
        let expr = join("AND", conditions).unwrap_or_default();
        if !expr.is_empty() { papillon_expr::parse(&expr).ok()?; }
        rules.push(json!({"everyone": groups.is_empty(), "groups":groups, "expr":expr}));
    }
    if restricted && rules.is_empty() { return None }
    Some(rules)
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
