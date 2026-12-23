use crate::xml::{doc, Edits, NodeX};
use anyhow::{bail, Result};
use papillon_expr::value::{Fields, Value};
use roxmltree::Node;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value as J};

/// An absent policy inherits the environment default. Native cleanup-action
/// codes are preserved until their meaning can be verified against exports.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Cleanup { pub action: String, pub days: u32 }

impl Cleanup {
    pub fn validate(&self) -> Result<()> {
        if !matches!(self.action.as_str(), "archive" | "delete") || !(1..=365000).contains(&self.days) {
            bail!("Choose Archive or Delete after 1 to 365000 days")
        }
        Ok(())
    }
    pub fn read(pm: Node) -> Result<Option<Self>> {
        let Some(node) = pm.child("papillonCleanup") else { return Ok(None) };
        let policy = Self { action: node.txt("action"), days: node.txt("days").parse()? };
        policy.validate()?;
        Ok(Some(policy))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Object {
    pub uuid: String,
    pub kind: String,
    pub name: String,
    pub description: String,
    pub parent: Option<String>,
    /// Path inside the package, e.g. `content/<uuid>.xml`.
    pub path: String,
    pub xml: String,
    /// What Papillon understood from the XML.
    pub data: J,
    pub version: String,
}

/// Type names appear as `name` + `namespace` elements or `{ns}name`.
fn type_of(n: Option<Node>) -> String { n.map(|t| { let (name, ns) = (t.txt("name"), t.txt("namespace")); if ns.is_empty() { name } else { format!("{{{ns}}}{name}") } }).unwrap_or_default() }
fn params(n: Node) -> J { n.kids("namedTypedValue").iter().map(|p| json!({ "name": p.txt("name"), "type": type_of(p.child("type")), "description": p.txt("description") })).collect() }

/// A typed XML value (`xsi:type`) as JSON; expressions become `{"$expr": ".."}`.
pub fn typed(n: Node) -> J {
    let t = n.attr("type").unwrap_or_default();
    let t = t.split(':').next_back().unwrap_or("").to_string();
    if n.attr("nil").as_deref() == Some("true") { return J::Null }
    let text = n.all_text();
    if t == "Expression" { return json!({ "$expr": text }) }
    let kids: Vec<_> = n.children().filter(|c| c.is_element()).collect();
    if t.ends_with("?list") { return kids.iter().map(|c| typed(*c)).collect() }
    if !kids.is_empty() { let mut m = Map::new(); for c in kids { m.insert(c.tag_name().name().to_string(), typed(c)); } return J::Object(m) }
    match t.as_str() {
        "boolean" => json!(text == "true"),
        "int" | "long" | "integer" => text.trim().parse::<i64>().map(|i| json!(i)).unwrap_or(J::Null),
        "double" | "decimal" => text.trim().parse::<f64>().map(|i| json!(i)).unwrap_or(J::Null),
        _ => json!(text),
    }
}

/// A constant or process value as an expression value.
pub fn scalar(ty: &str, n: Node) -> Value {
    let base = ty.trim_end_matches("?list");
    let text = n.attr("uuid").or_else(|| n.attr("id")).unwrap_or_else(|| n.all_text());
    if n.attr("nil").as_deref() == Some("true") { return Value::Null }
    if base.rsplit('}').next() == Some("UserOrGroup") {
        if let Some(child) = n.child("value") {
            return match n.txt("type").trim() {
                "4" => scalar("User", child),
                "5" => scalar("Group", child),
                _ => Value::Null,
            }
        }
    }
    if text.is_empty() { return Value::Null }
    // Encrypted Text is runtime-only. Never fall back to a plaintext literal
    // when reading an older model, even without a configured server key.
    if Value::encrypted_type(ty) { return Value::Null }
    let short = base.rsplit('}').next().unwrap_or(base);
    match short {
        "Document" | "Folder" | "Group" | "User" | "ProcessModel" | "RecordType" | "DataStoreEntity" | "ConnectedSystem" | "CollaborationDocument" | "CollaborationFolder" | "CollaborationKnowledgeCenter" | "ProcessReport" | "TaskReport" | "TempoReport" | "TempoFeed" => {
            let k = match short { "TempoFeed" => "tempoFeed", "CollaborationDocument" => "document", "CollaborationFolder" => "folder", "CollaborationKnowledgeCenter" => "folder", "ProcessModel" => "processModel", "RecordType" => "recordType", "DataStoreEntity" => "entity", "ConnectedSystem" => "connectedSystem", "ProcessReport" => "processReport", "TaskReport" => "report", "TempoReport" => "report", x => return Value::obj(&x.to_lowercase(), text) };
            Value::obj(k, text)
        }
        "Dictionary" | "Map" => { let mut f = Fields::new(); for c in n.children().filter(|c| c.is_element()) { f.insert(c.tag_name().name().into(), Value::from_json(&typed(c))); } Value::map(f) }
        "time" | "date" | "dateTime" => Value::text(text.trim_end_matches('Z')).cast(short).unwrap_or(Value::Null),
        "UserOrGroup" => if text.trim().is_empty() { Value::Null } else { Value::text(text) },
        _ => Value::text(text.clone()).cast(short).unwrap_or(Value::text(text)),
    }
}

fn roles(root: Node) -> J {
    let Some(rm) = root.child("roleMap") else { return J::Null };
    let rm = rm.child("contentRoleMap").unwrap_or(rm);
    let mut m = Map::new();
    for r in rm.kids("role") {
        let list = |g: &str, k: &'static str| -> Vec<String> { r.child(g).map(|n| n.kids(k).iter().map(|x| x.all_text()).collect()).unwrap_or_default() };
        m.insert(r.attr("name").unwrap_or_default(), json!({ "users": list("users", "userUuid"), "groups": list("groups", "groupUuid"), "inherit": r.attr("inherit").as_deref() == Some("true"), "all": r.attr("allowForAll").as_deref() == Some("true") }));
    }
    if rm.attr("public").as_deref() == Some("true") { m.insert("public".into(), json!(true)); }
    J::Object(m)
}

/// Text of the first non-empty translation of a localized value.
pub fn localized(n: Option<Node>) -> String {
    let Some(m) = n.and_then(|n| n.child("string-map")) else { return String::new() };
    m.kids("pair").iter().map(|p| p.txt("value")).find(|v| !v.trim().is_empty()).unwrap_or_default()
}

fn has_literal(v: Node) -> bool {
    v.descendants().any(|n| n.is_text() && !n.text().unwrap_or_default().is_empty()
        || n.is_element() && n.attributes().any(|a| matches!(a.name(), "uuid" | "id") && !a.value().is_empty()))
}

pub fn parse_object(path: &str, text: &str) -> Result<Object> {
    let d = doc(text)?;
    let root = d.root_element();
    let mk = |uuid: String, kind: &str, name: String, description: String, parent: String, mut data: J| {
        if uuid.eq_ignore_ascii_case("papillon-user") { bail!("{path} uses the reserved User record ID") }
        if uuid.is_empty() { bail!("{path} has no UUID") }
        if let J::Object(m) = &mut data { m.insert("roles".into(), roles(root)); }
        Ok(Object { uuid, kind: kind.into(), name, description, parent: (!parent.is_empty()).then_some(parent), path: path.into(), xml: text.into(), data, version: root.txt("versionUuid") })
    };
    match root.tag_name().name() {
        "schema" => {
            let ns = root.attr("targetNamespace").unwrap_or_default();
            let Some(ct) = root.child("complexType") else { bail!("{path} defines no data type") };
            let name = ct.attr("name").unwrap_or_default();
            let note = |n: Node, src: &str| n.child("annotation").map(|a| a.kids("appinfo").iter().filter(|x| x.attr("source").as_deref() == Some(src)).map(|x| x.all_text()).collect::<String>()).unwrap_or_default();
            let fields: Vec<J> = ct.child("sequence").map(|s| s.kids("element").iter().map(|e| {
                let t = e.attr("type").unwrap_or_default();
                let (pre, short) = t.split_once(':').unwrap_or(("", &t));
                let full = e.lookup_namespace_uri(if pre.is_empty() { None } else { Some(pre) }).map_or(short.to_string(), |u| format!("{{{u}}}{short}"));
                let jpa = note(*e, "appian.jpa");
                let col = jpa.split("name=\"").nth(1).and_then(|s| s.split('"').next()).map(str::to_string);
                json!({ "name": e.attr("name"), "type": full, "list": e.attr("maxOccurs").is_some_and(|m| m != "1"), "key": jpa.contains("@Id"), "generated": jpa.contains("@GeneratedValue"), "column": col })
            }).collect()).unwrap_or_default();
            let table = note(ct, "appian.jpa").split("name=\"").nth(1).and_then(|s| s.split('"').next()).map(str::to_string);
            let desc = ct.child("annotation").map(|a| a.txt("documentation")).unwrap_or_default();
            mk(format!("{{{ns}}}{name}"), "datatype", name, desc, String::new(), json!({ "fields": fields, "table": table, "namespace": ns }))
        }
        "contentHaul" => {
            let Some(n) = root.children().find(|c| c.is_element() && !matches!(c.tag_name().name(), "versionUuid" | "roleMap" | "history" | "typedValue" | "file" | "mcpEnabled")) else { bail!("{path} is empty") };
            let kind = n.tag_name().name();
            let data = match kind {
                "rule" | "interface" | "decision" | "expressionRule" => json!({ "definition": n.txt("definition"), "params": params(n), "outputs": n.child("outputMetadataList").map(|o| o.kids("outputMetadata").iter().map(|x| x.txt("nameRef")).collect::<Vec<_>>()) }),
                "constant" => {
                    let tv = n.child("typedValue");
                    let ty = type_of(tv.and_then(|t| t.child("type")));
                    let v = tv.and_then(|t| t.child("value"));
                    if Value::encrypted_type(&ty) && v.is_some_and(has_literal) {
                        bail!("Leave Encrypted Text constants empty")
                    }
                    let value = match v { Some(v) if ty.ends_with("?list") => Value::list(v.kids("el").iter().map(|e| scalar(&ty, *e)).collect()), Some(v) => scalar(&ty, v.child("el").unwrap_or(v)), None => Value::Null };
                    json!({ "type": ty, "value": value.to_json(), "environmentSpecific": n.txt("isEnvironmentSpecific") == "true" })
                }
                "outboundIntegration" => {
                    let dict = |k: &str| n.child(k).and_then(|x| x.child("Dictionary")).map(|d| d.children().filter(|c| c.is_element()).map(|c| (c.tag_name().name().to_string(), typed(c))).collect::<Map<_, _>>()).unwrap_or_default();
                    json!({ "params": params(n), "connectedSystem": n.txt("connectedSystemUuid"), "type": n.txt("integrationType"), "shared": dict("sharedConfigParameters"), "config": dict("configParameters"), "write": n.txt("isWrite") == "true" })
                }
                "document" => json!({ "file": root.txt("file") }),
                // A process report: columns worked out for each task or process
                "report" => {
                    let md = n.path(&["reportData", "metadata"]);
                    let cols: Vec<J> = md.and_then(|m| m.child("columns")).map(|c| c.kids("column").iter().map(|c| json!({ "id": c.txt("localId").trim().parse::<i64>().unwrap_or(0), "name": c.txt("name"), "expr": c.txt("expression").trim().trim_start_matches('=').to_string(), "show": c.txt("show") != "false" })).collect()).unwrap_or_default();
                    let open = md.and_then(|m| m.path(&["baseFilters", "runningFilter", "apply"])).is_none_or(|a| a.all_text().trim() == "true");
                    let filters: Vec<J> = md.map(|m| m.kids("papillonFilter").iter().map(|f| json!({"field": f.txt("field"), "operator": f.txt("operator"), "value": f.txt("value")})).collect()).unwrap_or_default();
                    let mut dates = Map::new();
                    if let Some(d) = md.and_then(|m| m.child("papillonDates")) {
                        for key in ["startedFrom", "startedTo", "completedFrom", "completedTo"] {
                            if let Some(v) = d.child(key) { dates.insert(key.to_string(), J::String(v.all_text())); }
                        }
                    }
                    json!({ "dates": dates, "processes": md.is_some_and(|m| m.txt("papillonProcesses") == "true"), "filters": filters, "columns": cols, "openOnly": open, "reportType": md.map(|m| m.txt("type")).unwrap_or_default(), "sortColumn": md.map(|m| m.txt("sortColumnLocalId")).unwrap_or_default(), "ascending": md.is_some_and(|m| m.txt("sortOrder") != "1") })
                }
                _ => json!({}),
            };
            // Older packages store interfaces as plain rules
            let k = match kind { "rule" if n.txt("preferredEditor") == "interface" => "interface", "expressionRule" => "rule", "outboundIntegration" => "integration", "report" => "processReport", k => k };
            mk(n.txt("uuid"), k, n.txt("name"), n.txt("description"), n.txt("parentUuid"), data)
        }
        "connectedSystemHaul" => {
            let Some(n) = root.child("connectedSystem") else { bail!("{path} is empty") };
            let shared: Map<_, _> = n.child("sharedConfigParameters").and_then(|x| x.child("Dictionary")).map(|d| d.children().filter(|c| c.is_element()).map(|c| (c.tag_name().name().to_string(), typed(c))).collect()).unwrap_or_default();
            mk(n.txt("uuid"), "connectedSystem", n.txt("name"), n.txt("description"), String::new(), json!({ "shared": shared, "type": n.txt("integrationType") }))
        }
        "groupHaul" => {
            let Some(n) = root.child("group") else { bail!("{path} is empty") };
            let l = |a: &str, g: &str, k: &'static str| -> Vec<String> { root.child(a).and_then(|m| m.child(g)).map(|u| u.kids(k).iter().map(|x| x.all_text()).collect()).unwrap_or_default() };
            // Attribute values for the group's type: <attributes><attribute><name>..</name><value>..</value></attribute></attributes>
            let attrs: serde_json::Map<String, J> = n.child("attributes").map(|a| a.kids("attribute").iter().filter(|x| !x.txt("name").is_empty()).map(|x| (x.txt("name"), json!(x.txt("value")))).collect()).unwrap_or_default();
            let ty = n.txt("groupTypeUuid");
            mk(n.txt("uuid"), "group", n.txt("name"), n.txt("description"), n.txt("parentUuid"), json!({ "users": l("members", "users", "userUuid"), "groups": l("members", "groups", "groupUuid"), "adminUsers": l("admins", "users", "userUuid"), "adminGroups": l("admins", "groups", "groupUuid"), "groupType": if ty == "SYSTEM_GROUP_TYPE_CUSTOM" { String::new() } else { ty }, "attributes": attrs }))
        }
        "groupTypeHaul" => {
            let Some(n) = root.child("groupType") else { bail!("{path} is empty") };
            // Attributes every group of this type has: <attributes><attribute><name>..</name><type>..</type></attribute></attributes>
            let attrs: Vec<J> = n.child("attributes").map(|a| a.kids("attribute").iter().filter(|x| !x.txt("name").is_empty()).map(|x| json!({ "name": x.txt("name"), "type": if x.txt("type").is_empty() { "Text".to_string() } else { x.txt("type") } })).collect()).unwrap_or_default();
            mk(n.txt("uuid"), "groupType", n.txt("name"), n.txt("description"), String::new(), json!({ "attributes": attrs }))
        }
        "processModelHaul" => {
            for v in root.descendants().filter(|n| n.has_tag_name("value")) {
                if v.attr("type").is_some_and(|ty| Value::encrypted_type(&ty)) && has_literal(v) {
                    bail!("Leave Encrypted Text process defaults and task input values empty")
                }
            }
            let Some(pm) = root.path(&["process_model_port", "pm"]) else { bail!("{path} has no process model in it") };
            let Some(meta) = pm.child("meta") else { bail!("{path} has no details section") };
            let cleanup = Cleanup::read(pm)?;
            mk(meta.txt("uuid").trim().to_string(), "processModel", localized(meta.child("name")), localized(meta.child("desc")), root.txt("folderUuid"), json!({ "cleanup": cleanup, "published": root.txt("isPublished") != "false", "nodes": pm.child("nodes").map_or(0, |n| n.kids("node").len()) }))
        }
        "recordTypeHaul" => {
            let Some(n) = root.child("recordType") else { bail!("{path} is empty") };
            let src = n.child("sourceConfiguration");
            let mut constraints = J::Null;
            let labels: J = root.children().filter_map(|n| n.pi()).find(|p| p.target == "papillon-event-labels")
                .and_then(|p| serde_json::from_str(p.value.unwrap_or_default()).ok()).filter(J::is_object).unwrap_or(json!({}));
            let row: J = root.children().filter_map(|n| n.pi()).find(|p| p.target == "papillon-row-security").and_then(|p| serde_json::from_str(p.value.unwrap_or_default()).ok()).unwrap_or(json!([]));
            for pi in root.children().filter_map(|n| n.pi()).filter(|p| p.target == "papillon-constraints") {
                if !constraints.is_null() { bail!("Duplicate record constraints") }
                constraints = serde_json::from_str(pi.value.unwrap_or_default())?;
                if !constraints.is_object() { bail!("Expected a record constraints object") }
            }
            let fields: Vec<J> = src.map(|s| s.kids("field").iter().map(|f| json!({ "uuid": f.txt("uuid"), "name": f.txt("fieldName"), "label": f.txt("displayName"), "type": if f.children().any(|x| x.pi().is_some_and(|p| p.target == "papillon-type" && p.value == Some("UUID"))) { "UUID".into() } else { f.txt("type") }, "column": f.txt("sourceFieldName"), "columnType": f.txt("sourceFieldType"), "key": f.txt("isRecordId") == "true", "custom": f.txt("isCustomField") == "true", "expr": f.txt("customFieldExpr") })).collect()).unwrap_or_default();
            let native = crate::row_security::rules(n, &fields);
            let restricted = native.is_none();
            let row = if row.as_array().is_some_and(|a| !a.is_empty()) { row } else { J::Array(native.unwrap_or_default()) };
            let rels: Vec<J> = n.kids("recordRelationshipCfg").iter().map(|r| { let d: J = serde_json::from_str(&r.txt("relationshipData")).unwrap_or(J::Null); json!({ "uuid": r.txt("uuid"), "name": r.txt("relationshipName"), "target": r.txt("targetRecordTypeUuid"), "type": r.txt("relationshipType"), "from": d["sourceRecordTypeFieldUuid"], "to": d["targetRecordTypeFieldUuid"] }) }).collect();
            let views: Vec<J> = n.kids("detailViewCfg").iter().map(|v| json!({ "name": v.txt("nameExpr"), "ui": v.txt("uiExpr"), "visible": v.txt("visibilityExpr"), "guided": crate::row_security::guided(*v, &n.attr("uuid").unwrap_or_default(), &fields), "url": v.txt("urlStub"), "header": v.txt("headerExpr") })).collect();
            let action = |a: &Node, list: bool| json!({ "uuid": a.attr("uuid"), "target": a.child("target").and_then(|t| t.attr("uuid")), "context": a.txt("contextExpr"), "visible": a.txt("visibilityExpr"), "guided": crate::row_security::guided(*a, &n.attr("uuid").unwrap_or_default(), &fields), "title": first(&[a.txt("staticTitleString"), a.txt("staticTitle"), a.txt("titleExpr")]), "titleIsExpr": a.txt("staticTitleString").is_empty() && a.txt("staticTitle").is_empty() && !a.txt("titleExpr").is_empty(), "key": a.txt("referenceKey"), "icon": a.txt("iconId"), "list": list, "description": first(&[a.txt("staticDescriptionString"), a.txt("staticDescription")]), "dialogSize": a.txt("dialogSize") });
            let mut actions: Vec<J> = n.kids("relatedActionCfg").iter().filter(|a| a.attr("uuid").is_some()).map(|a| action(a, false)).collect();
            actions.extend(n.kids("recordListActionCfg").iter().map(|a| action(a, true)));
            let filters: Vec<J> = n.kids("fieldCfg").iter().filter(|f| f.txt("isFacet") == "true").map(|f| json!({ "uuid": f.attr("uuid"), "name": f.attr("name"), "field": f.txt("sourceRef"), "expr": f.txt("facetExpr"), "label": f.txt("facetLabelExpr"), "default": f.txt("defaultOptionExpr"), "multiple": f.txt("allowMultipleSelections") == "true" })).collect();
            mk(n.attr("uuid").unwrap_or_default(), "recordType", n.attr("name").unwrap_or_default(), n.txt("description"), String::new(), json!({
                "eventRelationship": n.child("recordEventsConfig").map(|c| c.txt("eventRelationshipUuid")),
                "plural": n.txt("pluralName"), "urlStub": n.txt("urlStub"), "entity": n.child("source").and_then(|s| s.attr("uuid")), "source": src.map(|s| s.txt("sourceUuid")), "sourceType": src.map(|s| s.txt("sourceType")),
                "headerColor": root.children().filter_map(|n| n.pi()).find(|p| p.target == "papillon-record-color").and_then(|p| p.value).unwrap_or(""), "fieldSecurity": root.children().filter_map(|n| n.pi()).find(|p| p.target == "papillon-field-security").and_then(|p| serde_json::from_str::<J>(p.value?).ok()).filter(J::is_object).unwrap_or_else(|| json!({})), "eventLabels": labels, "events": root.children().any(|n| n.pi().is_some_and(|p| p.target == "papillon-record-events")), "fields": fields, "constraints": constraints, "rowSecurity": row, "relationships": rels, "views": views, "actions": actions, "filters": filters, "listExpr": n.txt("listViewTemplateExpr"), "titleExpr": n.txt("titleExpr"), "filterExpr": n.txt("defaultFiltersExpr"), "recordSecurity": restricted,
            }))
        }
        "siteHaul" => {
            let Some(n) = root.child("site") else { bail!("{path} is empty") };
            fn page(p: Node) -> J { json!({ "uuid": p.attr("uuid"), "name": first(&[p.txt("staticName"), p.txt("nameExpr")]), "url": p.txt("urlStub"), "target": p.child("uiObject").and_then(|u| u.attr("uuid")), "targetType": p.child("uiObject").and_then(|u| u.attr("type")).map(|t| t.split(':').next_back().unwrap_or("").to_string()), "icon": p.txt("iconId"), "visible": p.txt("visibilityExpr"), "width": p.txt("pageWidth"), "hidden": p.txt("papillonHideFromNav") == "true", "group": p.child("uiObject").is_none(), "children": p.kids("page").into_iter().map(page).collect::<Vec<_>>() }) }
            mk(n.attr("uuid").unwrap_or_default(), "site", n.attr("name").unwrap_or_default(), n.txt("description"), String::new(), json!({ "urlStub": n.txt("urlStub"), "displayName": first(&[n.txt("displayName"), n.attr("name").unwrap_or_default()]), "pages": n.kids("page").into_iter().map(page).collect::<Vec<_>>(), "accentColor": first(&[n.txt("accentColor"), n.txt("accentColorExpr")]), "headerBackgroundColor": n.txt("headerBackgroundColor"), "nav": n.txt("primaryNavLayoutType"), "logo": n.child("logoRef").and_then(|u| u.attr("uuid")), "favicon": n.child("faviconRef").and_then(|u| u.attr("uuid")), "settings": n.children().filter(|c| c.is_element() && c.tag_name().name() != "page" && !c.has_children() || c.first_child().is_some_and(|x| x.is_text()) && c.first_element_child().is_none()).map(|c| (c.tag_name().name().to_string(), json!(c.all_text()))).collect::<Map<_, _>>() }))
        }
        "webApiHaul" => {
            let Some(n) = root.child("webApi") else { bail!("{path} is empty") };
            let limit = n.txt("papillonRequestsPerMinute");
            let caller = n.txt("papillonCallerRequestsPerMinute");
            if [&limit, &caller].iter().any(|s| !s.is_empty() && !s.parse::<u32>().is_ok_and(|n| (1..=1_000_000).contains(&n))) {
                bail!("Enter a whole number from 1 to 1000000 requests per minute or leave blank for the default")
            }
            mk(n.attr("uuid").unwrap_or_default(), "webApi", n.attr("name").unwrap_or_default(), n.txt("description"), String::new(), json!({ "requestsPerMinute": limit, "callerRequestsPerMinute": caller, "expression": n.txt("expression"), "path": n.txt("urlAlias"), "method": n.txt("httpMethod"), "bodyType": n.txt("requestBodyType") }))
        }
        "dataStoreHaul" => {
            let Some(n) = root.child("dataStore") else { bail!("{path} is empty") };
            let ent: Vec<J> = n.child("entities").map(|e| e.kids("entity").iter().map(|x| json!({ "uuid": x.txt("uuid"), "name": x.txt("name"), "type": x.txt("type") })).collect()).unwrap_or_default();
            mk(n.txt("uuid"), "dataStore", n.txt("name"), n.txt("description"), String::new(), json!({ "entities": ent, "source": n.txt("dataSourceKey") }))
        }
        "tempoReportHaul" | "taskReportHaul" => {
            let Some(n) = root.children().find(|c| matches!(c.tag_name().name(), "tempoReport" | "taskReport")) else { bail!("{path} is empty") };
            mk(n.attr("uuid").unwrap_or_default(), "report", n.attr("name").unwrap_or_default(), n.txt("description"), String::new(), json!({ "definition": n.txt("uiExpr"), "urlStub": n.txt("urlStub"), "task": n.tag_name().name() == "taskReport" }))
        }
        "translationSetHaul" | "translationStringHaul" => {
            let k = root.tag_name().name().trim_end_matches("Haul");
            let Some(n) = root.child(k) else { bail!("{path} is empty") };
            let f = |key| crate::translations::field(n,key);
            mk(f("uuid"), k, first(&[f("name"), f("key")]), f("description"), f("translationSetUuid"), crate::translations::read(n))
        }
        "applicationHaul" => {
            let Some(n) = root.child("application") else { bail!("{path} is empty") };
            let mut objs = vec![];
            for i in n.path(&["associatedObjects", "globalIdMap"]).map(|m| m.kids("item")).unwrap_or_default() { for u in i.child("uuids").map(|u| u.kids("uuid")).unwrap_or_default() { objs.push(json!({ "type": i.txt("type"), "uuid": u.all_text() })) } }
            mk(n.txt("uuid"), "application", n.txt("name"), n.txt("description"), String::new(), json!({ "objects": objs, "prefix": n.txt("prefix"), "urlIdentifier": n.txt("urlIdentifier") }))
        }
        // Papillon's own format: no Appian portal export was available to follow
        "portalHaul" => {
            let Some(n) = root.child("portal") else { bail!("{path} is empty") };
            let pages: Vec<J> = n.child("pages").map(|p| p.kids("page").iter().map(|x| {
                let mut page = json!({ "name": x.txt("name"), "url": x.txt("url"), "target": x.child("interface").and_then(|i| i.attr("uuid")) });
                let names: Vec<_> = x.kids("parameter").iter().map(|v| v.all_text()).collect();
                if !names.is_empty() { page["parameters"] = json!(names) }
                for k in ["hidden", "fullWidth"] { if x.txt(k) == "true" { page[k] = json!(true) } }
                page
            }).collect()).unwrap_or_default();
            let mut data = json!({ "urlStub": n.txt("urlStub"), "serviceAccount": n.txt("serviceAccount"), "uploads": n.txt("uploads") == "true", "captchaSite": n.txt("captchaSite"), "published": n.txt("published") == "true", "pages": pages });
            for k in ["accentColor", "headerBackgroundColor", "backgroundColor", "logoUrl", "cssProfile"] { data[k] = json!(n.txt(k)) }
            mk(n.attr("uuid").unwrap_or_default(), "portal", n.attr("name").unwrap_or_default(), n.txt("description"), String::new(), data)
        }
        "tempoFeedHaul" => {
            let Some(n) = root.child("tempoFeed") else { bail!("{path} is empty") };
            mk(n.txt("uuid"), "tempoFeed", n.txt("name"), n.txt("description"), String::new(), json!({ "showInCatalog": n.txt("showInCatalog") != "false", "system": n.txt("systemFeed") == "true" }))
        }
        t if t.ends_with("Haul") => {
            let Some(n) = root.children().find(|c| c.is_element() && !matches!(c.tag_name().name(), "versionUuid" | "roleMap" | "history")) else { bail!("{path} is empty") };
            let uuid = first(&[n.txt("uuid"), n.attr("uuid").unwrap_or_default(), path.rsplit('/').next().unwrap_or("").trim_end_matches(".xml").to_string()]);
            mk(uuid, if t == "aiSkillRemoteHaul" && n.tag_name().name() == "remoteDesignObject" { "aiSkill" } else { n.tag_name().name() }, first(&[n.txt("name"), n.attr("name").unwrap_or_default()]), n.txt("description"), n.txt("parentUuid"), json!({}))
        }
        t => bail!("{path} holds “{t}”, which isn't an object Papillon knows"),
    }
}
fn first(v: &[String]) -> String { v.iter().find(|s| !s.is_empty()).cloned().unwrap_or_default() }

/// Replaces the people and groups in an object's role map. Roles keep their other attributes.
pub fn set_roles(xml: &str, roles: &J) -> Result<String> {
    let d = doc(xml)?;
    let Some(rm) = d.root_element().child("roleMap") else { bail!("This object has no security settings of its own") };
    let rm = rm.child("contentRoleMap").unwrap_or(rm);
    let mut e = Edits::new(xml);
    for (name, v) in roles.as_object().into_iter().flatten() {
        let Some(r) = rm.kids("role").into_iter().find(|r| r.attr("name").as_deref() == Some(name)) else { bail!("This object has no role named {name}") };
        for (k, tag) in [("users", "userUuid"), ("groups", "groupUuid")] {
            let Some(l) = v[k].as_array() else { continue };
            let list: String = l.iter().filter_map(|x| x.as_str()).map(|x| format!("<{tag}>{}</{tag}>", crate::xml::esc(x))).collect();
            if let Some(n) = r.child(k) { e.content(n, list) }
            else if !list.is_empty() {
                // Some exports leave out an empty list. An access change must never look saved without being there
                let Some(other) = r.children().filter(|c| c.is_element()).last() else { bail!("The role {name} has no list of {k} to change") };
                e.insert(other.range().end, format!("<{k}>{list}</{k}>"));
            }
        }
        // Everyone (allowForAll) and inheriting from the folder: changed where they are, added where they aren't yet
        for (k, attr) in [("all", "allowForAll"), ("inherit", "inherit")] {
            let Some(b) = v[k].as_bool() else { continue };
            match r.attributes().find(|a| a.name() == attr) {
                Some(a) => { let x = a.range_value(); e.replace_range(x.start, x.end, b.to_string()) }
                None if b => e.insert(r.range().start + "<role".len(), format!(" {attr}=\"true\"")),
                None => {}
            }
        }
    }
    Ok(e.done())
}

/// Changes to apply to an object's XML. Unset fields are left alone.
#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Change {
    pub name: Option<String>,
    pub description: Option<String>,
    /// Main expression: rule definition, Web API body, report interface.
    pub expression: Option<String>,
    pub params: Option<Vec<Param>>,
    /// Constant value or values, as text.
    pub value: Option<Vec<String>>,
    /// Other elements directly under the object, by tag name.
    pub fields: std::collections::BTreeMap<String, String>,
}
#[derive(Debug, Clone, Deserialize)]
pub struct Param { pub name: String, #[serde(rename = "type")] pub ty: String, #[serde(default)] pub description: String }

pub fn split_type(t: &str) -> (String, String) {
    if let Some((ns, n)) = t.strip_prefix('{').and_then(|r| r.split_once('}')) { return (ns.into(), n.into()) }
    const X: &str = "http://www.w3.org/2001/XMLSchema"; const A: &str = "http://www.appian.com/ae/types/2009";
    let (b, l) = t.strip_suffix("?list").map_or((t, ""), |b| (b, "?list"));
    let (ns, n) = match b { "Text" => (X, "string"), "Integer" => (X, "int"), "Decimal" => (X, "double"), "Boolean" => (X, "boolean"), "Date" => (X, "date"), "DateTime" => (A, "dateTime"), "Time" => (X, "time"), "" | "Any Type" => (A, "Variant"), x => (A, x) };
    // Lists of simple types use the platform namespace
    if l.is_empty() { (ns.into(), n.into()) } else { (A.into(), format!("{b}{l}")) }
}
pub fn param_xml(p: &Param) -> String {
    let (ns, n) = split_type(&p.ty);
    let d = if p.description.is_empty() { String::new() } else { format!("\n            <description>{}</description>", crate::xml::esc(&p.description)) };
    format!("<namedTypedValue>\n            <name>{}</name>{d}\n            <type>\n                <name>{}</name>\n                <namespace>{}</namespace>\n            </type>\n        </namedTypedValue>", crate::xml::esc(&p.name), crate::xml::esc(&n), crate::xml::esc(&ns))
}

pub(crate) fn people_xml(vals: &[String], list: bool) -> Result<String> {
    if !list && vals.len() > 1 { bail!("Choose one user or group") }
    let mut xml = String::new();
    for item in vals.iter().filter(|x| !x.is_empty()) {
        let (ty, id) = match item.split_once(':') {
            Some(("user", id)) => (4, id),
            Some(("group", id)) => (5, id),
            _ => bail!("Choose a user or group for each value"),
        };
        if id.trim().is_empty() { bail!("Choose a user or group") }
        if list { xml.push_str("<el>") }
        xml.push_str(&format!("<type>{ty}</type><value>{}</value>", crate::xml::esc(id)));
        if list { xml.push_str("</el>") }
    }
    Ok(xml)
}

/// A value marked as null stays null whatever its text says, so the mark goes when a value is set.
fn filled(v: Node, e: &mut Edits) {
    if let Some(nil) = v.attributes().find(|a| a.name() == "nil" && a.value() == "true") {
        let r = nil.range_value();
        e.replace_range(r.start, r.end, "false".into());
    }
}
/// `new` with the value the same constant has in this environment. None when the value can't move, as when the type changed.
pub fn keep_value(new: &Object, here: &Object) -> Option<Object> {
    if new.kind != "constant" || here.kind != "constant" || new.data["type"] != here.data["type"] { return None }
    if new.data["value"] == here.data["value"] { return Some(new.clone()) }
    let (a, b) = (doc(&new.xml).ok()?, doc(&here.xml).ok()?);
    let find = |d: Node| d.descendants().find(|n| n.tag_name().name() == "typedValue").and_then(|n| n.child("value")).map(|n| n.range());
    let (at, from) = (find(a.root_element())?, find(b.root_element())?);
    let xml = format!("{}{}{}", &new.xml[..at.start], &here.xml[from], &new.xml[at.end..]);
    crate::parse_object(&new.path, &xml).ok().filter(|o| o.data["value"] == here.data["value"])
}

/// Site settings, in the order exports write them.
const SITE: &[&str] = &["description", "urlStub", "page", "visibility", "headerBackgroundColorExpr", "selectedTabBackgroundColorExpr", "accentColorExpr", "faviconRef", "logoRef", "showName", "tempoLinkVisibility", "showRecordNews", "tasksInSitesVisibility", "buttonShape", "navigationBarStyle", "inputShape", "isSystem", "displayName", "isStaticDisplayName", "nameExprIsEvaluable", "primaryNavLayoutType", "buttonLabelCase", "dialogShape", "pageLabelCase", "showProfile", "showSettings", "loadingBarColorExpr", "pageBackgroundColorExpr", "cssProfile"];
pub fn apply(o: &Object, c: &Change) -> Result<String> {
    let d = doc(&o.xml)?;
    let root = d.root_element();
    let mut e = Edits::new(&o.xml);
    if o.kind == "datatype" { bail!("Data types can't be edited yet") }
    let n = if o.kind == "processModel" { root.path(&["process_model_port", "pm", "meta"]) } else { root.children().find(|c| c.is_element() && !matches!(c.tag_name().name(), "versionUuid" | "roleMap" | "history" | "typedValue" | "file" | "mcpEnabled" | "folderUuid")) };
    let Some(n) = n else { bail!("This object's XML is incomplete") };
    if let Some(name) = &c.name {
        if let Some(x) = n.child("name").filter(|_| o.kind != "processModel") { e.text(x, name) }
        else if let Some(a) = n.attributes().find(|a| a.name() == "name") { let r = a.range_value(); e.replace_range(r.start, r.end, crate::xml::esc_attr(name)) }
    }
    let set = |k: &str, v: &str, e: &mut Edits| { if let Some(x) = n.child(k) { e.text(x, v) } };
    if let Some(v) = c.description.as_ref().filter(|_| o.kind != "processModel") {
        if n.child("description").is_some() { set("description", v, &mut e) }
        else if !v.is_empty() {
            // Some exports leave out an empty description. It follows the name, or comes first where the name is an attribute
            let name = n.child("name");
            let Some(by) = name.or_else(|| n.first_element_child()) else { bail!("This object's XML has no place for a description") };
            let tag = o.xml[by.range().start + 1..].split(|c: char| c.is_whitespace() || matches!(c, '>' | '/')).next().unwrap_or("");
            let prefix = tag.split_once(':').map_or(String::new(), |(p, _)| format!("{p}:"));
            e.insert(if name.is_some() { by.range().end } else { by.range().start }, format!("<{prefix}description>{}</{prefix}description>", crate::xml::esc(v)));
        }
    }
    if let Some(v) = &c.expression { for k in ["definition", "expression", "uiExpr"] { if n.child(k).is_some() { set(k, v, &mut e); break } } }
    for (k, v) in &c.fields {
        if o.kind == "webApi" && matches!(k.as_str(), "papillonRequestsPerMinute" | "papillonCallerRequestsPerMinute") {
            let xml = if v.is_empty() { String::new() } else { format!("<{k}>{}</{k}>", crate::xml::esc(v)) };
            if let Some(x) = n.child(k) { e.replace(x, xml) }
            else if let Some(x) = n.child("httpMethod") { e.insert(x.range().end, xml) }
            else { bail!("Missing Web API method") }
            continue
        }
        if n.child(k).is_none() && o.kind == "site" { if let Some(i) = SITE.iter().position(|x| x == k) {
            // Older exports leave out settings that were added later
            let Some(after) = SITE[..i].iter().rev().find_map(|x| n.kids(x).pop()) else { bail!("This site's XML is incomplete") };
            e.insert(after.range().end, format!("<{k}>{}</{k}>", crate::xml::esc(v))); continue
        } }
        if n.child(k).is_none() { bail!("This object has no setting named {k}") } set(k, v, &mut e) }
    if let Some(ps) = &c.params {
        let old = n.kids("namedTypedValue");
        // Unchanged inputs keep their original XML, including details we don't read
        let body: Vec<String> = ps.iter().map(|p| { let want = split_type(&p.ty); old.iter().find(|x| x.txt("name") == p.name && split_type(&type_of(x.child("type"))) == want).map_or_else(|| param_xml(p), |x| {
            if x.txt("description") == p.description { return o.xml[x.range()].to_string() }
            let mut edit = Edits::new(&o.xml);
            if let Some(d) = x.child("description") { edit.text(d, &p.description) }
            else if let Some(name) = x.child("name") { edit.insert(name.range().end, format!("<description>{}</description>", crate::xml::esc(&p.description))) }
            edit.slice(x.range().start, x.range().end)
        }) }).collect();
        let joined = body.join("\n        ");
        match (old.first(), old.last()) {
            (Some(a), Some(b)) => e.replace_range(a.range().start, b.range().end, joined),
            _ => if !ps.is_empty() { if let Some(x) = n.child("definition") { e.insert(x.range().end, format!("\n        {joined}")) } },
        }
    }
    if let Some(vals) = &c.value {
        let Some(v) = n.path(&["typedValue", "value"]) else { bail!("This constant has no value to change") };
        let obj = v.child("el").unwrap_or(v).attributes().any(|a| matches!(a.name(), "uuid" | "id"));
        let list = o.data["type"].as_str().is_some_and(|t| t.ends_with("?list"));
        if o.data["type"].as_str().is_some_and(|t| t.trim_end_matches("?list").rsplit('}').next() == Some("UserOrGroup")) {
            let xml = people_xml(vals, list)?;
            let old = Value::from_json(&o.data["value"]).items().iter().map(|x| match x {
                Value::Obj(o) => format!("{}:{}", o.kind, o.id),
                _ => String::new(),
            }).collect::<Vec<_>>();
            if &old != vals {
                filled(v, &mut e);
                e.content(v, xml);
            }
        } else if list {
            if !vals.is_empty() { filled(v, &mut e) }
            let old = v.kids("el");
            let items = vals.iter().enumerate().map(|(i, value)| {
                if let Some(&item) = old.get(i) {
                    let mut edit = Edits::new(&o.xml);
                    if let Some(a) = item.attributes().find(|a| matches!(a.name(), "uuid" | "id")) {
                        if a.value() != value {
                            let r = a.range_value();
                            edit.replace_range(r.start, r.end, crate::xml::esc_attr(value));
                        }
                    } else { edit.text(item, value) }
                    edit.slice(item.range().start, item.range().end)
                } else if obj { format!("<el a:uuid=\"{}\"/>", crate::xml::esc_attr(value)) }
                else { format!("<el>{}</el>", crate::xml::esc(value)) }
            }).collect();
            e.members(v, &old, items, "\n                ");
        }
        else if let Some(a) = v.attributes().find(|a| matches!(a.name(), "uuid" | "id")) { filled(v, &mut e); let r = a.range_value(); e.replace_range(r.start, r.end, crate::xml::esc_attr(vals.first().map_or("", |s| s))) }
        else { if vals.first().is_some_and(|x| !x.is_empty()) { filled(v, &mut e) } e.text(v, vals.first().map_or("", |s| s)) }
    }
    Ok(e.done())
}

#[test]
fn edits_reach_parts_an_export_left_out() {
    let role = set_roles(r#"<tempoFeedHaul><tempoFeed><uuid>f</uuid><name>N</name></tempoFeed><roleMap><role name="viewer"><users/></role></roleMap></tempoFeedHaul>"#, &serde_json::json!({ "viewer": { "groups": ["g&1"] } })).unwrap();
    assert_eq!(crate::parse_object("tempoFeed/f.xml", &role).unwrap().data["roles"]["viewer"]["groups"][0], "g&1");
    let head = |rest: &str| format!(r#"<contentHaul xmlns:a="http://www.appian.com/ae/types/2009" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance" xmlns:xsd="http://www.w3.org/2001/XMLSchema">{rest}</contentHaul>"#);
    let rule = crate::parse_object("content/r.xml", &head(r#"<rule><name>R</name><uuid>r</uuid><definition>1</definition><namedTypedValue><name>n</name><type><name>int</name><namespace>http://www.w3.org/2001/XMLSchema</namespace></type><extra>keep</extra></namedTypedValue></rule>"#)).unwrap();
    let ty = rule.data["params"][0]["type"].as_str().unwrap().to_string();
    let out = apply(&rule, &Change { description: Some("What it does".into()), params: Some(vec![Param { name: "n".into(), ty, description: "How many".into() }]), ..Default::default() }).unwrap();
    let now = crate::parse_object("content/r.xml", &out).unwrap();
    assert_eq!((now.description.as_str(), now.data["params"][0]["description"].as_str()), ("What it does", Some("How many")));
    assert!(out.contains("<extra>keep</extra>"));
}

#[test]
fn constants_take_a_value_after_null_and_keep_it_across_environments() {
    let c = |v: &str, name: &str| crate::parse_object("content/c.xml", &format!(r#"<contentHaul xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance"><constant><name>{name}</name><uuid>c</uuid><description/><typedValue><type><name>int</name><namespace>http://www.w3.org/2001/XMLSchema</namespace></type>{v}</typedValue></constant></contentHaul>"#)).unwrap();
    let none = c(r#"<value xsi:nil="true"/>"#, "C");
    let set = crate::parse_object("content/c.xml", &apply(&none, &Change { value: Some(vec!["5".into()]), ..Default::default() }).unwrap()).unwrap();
    assert_eq!(set.data["value"], 5);
    let kept = keep_value(&c("<value>1</value>", "Renamed"), &set).unwrap();
    assert_eq!((kept.name.as_str(), &kept.data["value"]), ("Renamed", &serde_json::json!(5)));
    assert_eq!(keep_value(&c("<value>1</value>", "C"), &none).unwrap().data["value"], serde_json::Value::Null);
    let icf = |t: &str| crate::icf::check(&crate::icf::parse(t).unwrap(), std::slice::from_ref(&set));
    assert_eq!(icf("content.c.VALUE=7"), (vec![], vec![]));
    assert_eq!((icf("content.c.VALUE=abc").0.len(), icf("content.c.value=7").1.len(), icf("content.other.VALUE=7").1.len()), (1, 1, 1));
}

#[test]
fn roles_can_open_to_everyone() {
    let x = "<?xml version=\"1.0\"?>\n<tempoFeedHaul><tempoFeed><uuid>f</uuid><name>N</name></tempoFeed><roleMap>\n<role name=\"viewer\">\n<users/>\n<groups/>\n</role>\n<role allowForAll=\"true\" inherit=\"false\" name=\"administrator\"><users/><groups/></role></roleMap></tempoFeedHaul>";
    let y = set_roles(x, &serde_json::json!({ "viewer": { "all": true, "users": ["ana"] }, "administrator": { "all": false, "inherit": true } })).unwrap();
    let o = crate::parse_object("tempoFeed/f.xml", &y).unwrap();
    assert_eq!(o.data["roles"]["viewer"]["all"], true);
    assert_eq!(o.data["roles"]["viewer"]["users"][0], "ana");
    assert_eq!((&o.data["roles"]["administrator"]["all"], &o.data["roles"]["administrator"]["inherit"]), (&serde_json::json!(false), &serde_json::json!(true)));
}

#[test]
fn reserve_user_record() {
    let xml = r#"<recordTypeHaul><recordType uuid="papillon-user" name="Other"/></recordTypeHaul>"#;
    assert!(parse_object("other.xml", xml).err().unwrap().to_string().contains("reserved"));
    assert!(parse_object("other.xml", &xml.replace("papillon-user", "other")).is_ok());
}

#[test]
fn encrypted_literals_never_become_plain_scalar_values() {
    let d = doc("<value>test input</value>").unwrap();
    assert!(scalar("EncryptedText", d.root_element()).is_null());
    let xml = "<contentHaul><constant><uuid>example</uuid><typedValue><type><name>EncryptedText?list</name></type><value><el>test input</el></value></typedValue></constant></contentHaul>";
    assert!(parse_object("constant.xml", xml).err().unwrap().to_string().contains("Encrypted Text"));
}

#[test]
fn people_constants_keep_their_runtime_types() {
    for (suffix, values) in [("", vec!["user:ana"]), ("", vec!["group:team"]), ("?list", vec!["group:team", "user:ana"])] {
        let body = values.iter().map(|v| {
            let item = if v.starts_with("user") { "<type>4</type><value>ana</value>" } else { "<type>5</type><value>team</value>" };
            if suffix.is_empty() { item.to_string() } else { format!("<el>{item}</el>") }
        }).collect::<String>();
        let xml = format!("<contentHaul><constant><uuid>example</uuid><typedValue><type><name>UserOrGroup{suffix}</name></type><value>{body}</value></typedValue></constant></contentHaul>");
        let read = |s: &str| parse_object("content/example.xml", s).unwrap();
        let o = read(&xml);
        assert_eq!(apply(&o, &Change::default()).unwrap(), xml);
        for (i, v) in values.iter().enumerate() {
            let (kind, id) = v.split_once(':').unwrap();
            let val = &o.data["value"];
            assert_eq!(if suffix.is_empty() { val } else { &val[i] }, &json!({"$obj":kind,"id":id}));
        }
        let change = Change { value: Some(vec!["user:b&o".into()]), ..Default::default() };
        let changed = read(&apply(&o, &change).unwrap());
        let user = json!({"$obj":"user","id":"b&o"});
        assert_eq!(changed.data["value"], if suffix.is_empty() { user } else { json!([user]) });
    }
}

/// Explicit deployment mapping for an unannotated type. Preserve the original
/// schema, including annotations that the field editor doesn't understand.
pub fn map_table(o: &Object, table: &str) -> Result<Object> {
    if o.data["table"] == table { return Ok(o.clone()) }
    if o.kind != "datatype" || !o.data["table"].is_null() || table.is_empty() || table.len() > 63 ||
        !table.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_') {
        bail!("Choose a data type without a table mapping and a lowercase table name of up to 63 characters")
    }
    let d = doc(&o.xml)?;
    let Some(ct) = d.root_element().child("complexType") else { bail!("Missing complex type") };
    let mut e = Edits::new(&o.xml);
    let tag = format!(r#"<appinfo xmlns="http://www.w3.org/2001/XMLSchema" source="appian.jpa">@Table(name="{table}")</appinfo>"#);
    if let Some(a) = ct.child("annotation") {
        if a.kids("appinfo").iter().any(|x| x.attr("source").as_deref() == Some("appian.jpa") && x.all_text().contains("@Table")) {
            bail!("This type already specifies a table")
        }
        if let Some(child) = a.first_child() { e.insert(child.range().start, tag) } else { e.content(a, tag) }
    } else if let Some(child) = ct.first_child() {
        e.insert(child.range().start, format!(r#"<annotation xmlns="http://www.w3.org/2001/XMLSchema">{tag}</annotation>"#));
    } else { bail!("Missing type definition") }
    parse_object(&o.path, &e.done())
}

#[test]
fn explicit_table_mapping_retains_schema_metadata() {
    let xml = r#"<schema targetNamespace="urn:test"><complexType name="Work_Item"><annotation><documentation>Preserve this</documentation></annotation><sequence><element name="id" type="int"/></sequence></complexType></schema>"#;
    let o = parse_object("datatype/item.xsd", xml).unwrap();
    let mapped = map_table(&o, "workitem").unwrap();
    assert!(mapped.xml.contains("<documentation>Preserve this</documentation>"));
    assert_eq!(mapped.data["fields"], o.data["fields"]);
    assert_eq!(mapped.data["table"], "workitem");
    assert!(map_table(&mapped, "other").is_err());
    assert!(map_table(&o, "outside.orders").is_err());
}

#[test]
fn list_value_edit_preserves_siblings_and_item_attributes() {
    let xml = "<contentHaul><constant><uuid>example</uuid><typedValue><type><name>Text?list</name></type><value><el note='a'>one</el><!--keep--><el note='b'>two</el></value></typedValue></constant></contentHaul>";
    let o = parse_object("constant.xml", xml).unwrap();
    let c = Change { value: Some(vec!["one".into(), "three".into()]), ..Default::default() };
    assert_eq!(apply(&o, &c).unwrap(), xml.replace(">two<", ">three<"));
}
