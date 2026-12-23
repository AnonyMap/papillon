//! Record types: creating them, and editing the lists inside record types and sites.
use crate::new::{id, HEAD};
use crate::xml::{doc, esc, esc_attr, Edits, NodeX};
use anyhow::{bail, Context, Result};
use serde_json::{json, Value as J};

fn s<'a>(j: &'a J, k: &str) -> &'a str { j[k].as_str().unwrap_or("") }
fn or<'a>(a: &'a str, b: &'a str) -> &'a str { if a.is_empty() { b } else { a } }

/// A new record type backed by a table, with no fields yet. `update` adds them.
pub fn record_type(name: &str, plural: &str, description: &str, table: &str) -> (String, String, String) {
    record_source(name, plural, description, &format!("{table}@jdbc/Appian"), "RDBMS_TABLE", table)
}

pub const RULE_SOURCE: &str = "urn:appian:record:source:expression:";
pub fn expression_record(name: &str, plural: &str, description: &str, rule: &str, label: &str) -> (String, String, String) {
    record_source(name, plural, description, &format!("{RULE_SOURCE}{rule}"), "EXPRESSION", label)
}

fn record_source(name: &str, plural: &str, description: &str, source: &str, kind: &str, label: &str) -> (String, String, String) {
    let (u, v) = (id(), id());
    let e = esc;
    (u.clone(), format!("recordType/{u}.xml"), format!("{HEAD}<recordTypeHaul xmlns:a=\"http://www.appian.com/ae/types/2009\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">
  <versionUuid>{v}</versionUuid>
  <recordType a:uuid=\"{u}\" name=\"{}\">
    <a:pluralName>{}</a:pluralName>
    <a:description>{}</a:description>
    <a:urlStub>{}</a:urlStub>
    <a:source xsi:type=\"a:RecordsReplica\"/>
    <a:listViewTemplateExpr/>
    <a:isSystem>false</a:isSystem>
    <a:titleExpr/>
    <a:defaultFiltersExpr/>
    <a:layoutType>GRID</a:layoutType>
    <a:isExportable>true</a:isExportable>
    <a:sourceConfiguration>
      <sourceUuid>{}</sourceUuid>
      <sourceType>{kind}</sourceType>
      <sourceSubType>NONE</sourceSubType>
      <friendlyName>{}</friendlyName>
      <sourceFilterExpr/>
      <uuid>{}</uuid>
    </a:sourceConfiguration>
    <a:isVisibleInRecordTypeList>true</a:isVisibleInRecordTypeList>
    <a:showSearchBox>true</a:showSearchBox>
  </recordType>
  <roleMap>
    <role name=\"record_type_administrator\">
      <users/>
      <groups/>
    </role>
    <role name=\"record_type_viewer\">
      <users/>
      <groups/>
    </role>
  </roleMap>
  <history>
    <historyInfo versionUuid=\"{v}\"/>
  </history>
</recordTypeHaul>
", esc_attr(name), e(or(plural, name)), e(description), &u[..6], e(source), e(label), id()))
}

fn field(f: &J) -> String {
    let t = or(s(f, "type"), "Text");
    let t = t.rsplit('}').next().unwrap_or(t);
    let sql = match t { "UUID" => "UUID", "Integer" => "INTEGER", "Decimal" => "DOUBLE", "Boolean" => "BOOLEAN", "Date" => "DATE", "Datetime" | "DateTime" => "TIMESTAMP", "Time" => "TIME", _ => "VARCHAR(255)" };
    let custom = f["custom"] == true;
    let key = f["key"] == true && !custom;
    // A custom record field is worked out from the record when it's written, as Appian's WRITE_TIME fields are
    let (col, sql, expr, calc) = if custom { (String::new(), "", esc(s(f, "expr")), "WRITE_TIME") } else { (esc(or(s(f, "column"), s(f, "name"))), sql, String::new(), "NA") };
    format!("<field>
        <uuid>{}</uuid>
        <type>{{http://www.appian.com/ae/types/2009}}{}</type>{}
        <sourceFieldName>{col}</sourceFieldName>
        <sourceFieldType>{sql}</sourceFieldType>
        <fieldName>{}</fieldName>
        <displayName>{}</displayName>
        <isRecordId>{key}</isRecordId>
        <isUnique>{key}</isUnique>
        <isCustomField>{custom}</isCustomField>
        <customFieldExpr>{expr}</customFieldExpr>
        <fieldCalculationType>{calc}</fieldCalculationType>
        <fieldTemplateType>NA</fieldTemplateType>
        <subType>NA</subType>
        <displayNameSource>STATIC</displayNameSource>
        <descriptionSource>STATIC</descriptionSource>
        <isHidden>false</isHidden>
      </field>", s(f, "uuid"), esc(match t { "DateTime" => "Datetime", "UUID" => "Text", t => t }),
        // Appian has no UUID type for a record field and reads such a column as text
        if t == "UUID" { "<?papillon-type UUID?>" } else { "" }, esc(s(f, "name")), esc(or(s(f, "label"), s(f, "name"))))
}
fn relationship(r: &J) -> String {
    let d = serde_json::json!({ "sourceRecordTypeFieldUuid": r["from"], "targetRecordTypeFieldUuid": r["to"] });
    format!("<a:recordRelationshipCfg>
      <uuid>{}</uuid>
      <relationshipName>{}</relationshipName>
      <targetRecordTypeUuid>{}</targetRecordTypeUuid>
      <relationshipType>{}</relationshipType>
      <relationshipData>{}</relationshipData>
      <updateBehavior>NONE</updateBehavior>
    </a:recordRelationshipCfg>", s(r, "uuid"), esc(s(r, "name")), esc(s(r, "target")), esc(or(s(r, "type"), "MANY_TO_ONE")), esc(&d.to_string()))
}
fn view(v: &J) -> String {
    format!("<a:detailViewCfg>
      <a:nameExpr>{}</a:nameExpr>
      <a:uiExpr>{}</a:uiExpr>
      <a:visibilityExpr>{}</a:visibilityExpr>
      <a:urlStub>{}</a:urlStub>
      <a:headerExpr/>
      <a:recordActionLaunchType>DIALOG</a:recordActionLaunchType>
      <a:recordUiSecurityType>EXPRESSION</a:recordUiSecurityType>
    </a:detailViewCfg>", esc(s(v, "name")), esc(s(v, "ui")), esc(or(s(v, "visible"), "=true()")), esc(s(v, "url")))
}
fn action(a: &J) -> String {
    // Actions on the list keep their names in their own elements
    let (fixed, about) = if a["list"] == true { ("staticTitle", "staticDescription") } else { ("staticTitleString", "staticDescriptionString") };
    let title = if a["titleIsExpr"] == true { "titleExpr" } else { fixed };
    let (u, tag) = (s(a, "uuid"), if a["list"] == true { "recordListActionCfg" } else { "relatedActionCfg" });
    format!("<a:{tag} a:uuid=\"{u}\">
      <a:target a:uuid=\"{}\" xsi:type=\"a:ProcessModel\"/>
      <a:contextExpr>{}</a:contextExpr>
      <a:visibilityExpr>{}</a:visibilityExpr>
      <a:iconId>{}</a:iconId>
      <a:refId>refId-{u}</a:refId>
      <a:{title}>{}</a:{title}>
      <a:{about}>{}</a:{about}>
      <a:referenceKey>{}</a:referenceKey>
      <a:dialogSize>{}</a:dialogSize>
      <a:showInRecordList>false</a:showInRecordList>
      <a:recordUiSecurityType>EXPRESSION</a:recordUiSecurityType>
    </a:{tag}>", esc_attr(s(a, "target")), esc(s(a, "context")), esc(or(s(a, "visible"), "=true()")), esc(or(s(a, "icon"), "f0e7")), esc(s(a, "title")), esc(s(a, "description")), esc(s(a, "key")), esc(or(s(a, "dialogSize"), "MEDIUM")))
}
/// The XML type of what a page shows. Types Papillon doesn't know are kept as they are.
fn ui_type(t: &str) -> &str { match t { "recordType" => "RecordType", "processModel" => "ProcessModel", "report" => "TempoReport", "interface" | "rule" | "" => "Interface", t => t } }
fn page(p: &J) -> String {
    let t = ui_type(s(p, "targetType"));
    let head = format!("<page>
      <staticName>{}</staticName>
      <urlStub>{}</urlStub>", esc(s(p, "name")), esc(s(p, "url")));
    let hidden = if p["hidden"] == true { "<papillonHideFromNav>true</papillonHideFromNav>" } else { "" };
    let tail = format!("{hidden}<iconId>{}</iconId>
      <visibilityExpr>{}</visibilityExpr>", esc(or(s(p, "icon"), "f0e7")), esc(or(s(p, "visible"), "=true()")));
    if is_group(p) { return format!("{head}\n      {tail}\n      <pageWidth>WIDE</pageWidth>\n    </page>") }
    format!("{head}
      <uiObject a:uuid=\"{}\" xsi:type=\"a:{t}\"/>
      {tail}
      <pageWidth>{}</pageWidth>
    </page>", esc_attr(s(p, "target")), esc(or(s(p, "width"), "WIDE")))
}
/// A heading in the navigation bar that holds other pages.
fn is_group(p: &J) -> bool { p["group"] == true || p["children"].as_array().is_some_and(|c| !c.is_empty()) }

/// Site pages and the pages inside page groups. A page keeps its XML wherever it moves to.
fn pages(xml: &str, items: &[&J], old: &[roxmltree::Node]) -> Vec<String> {
    items.iter().map(|it| {
        let Some(n) = old.iter().find(|n| n.txt("urlStub") == s(it, "url")) else {
            let x = page(it);
            let kids: Vec<&J> = it["children"].as_array().into_iter().flatten().collect();
            if kids.is_empty() { return x }
            let body = pages(xml, &kids, old).join("\n      ");
            return x.replacen("<pageWidth>WIDE</pageWidth>\n    </page>", &format!("<pageWidth>WIDE</pageWidth>\n      {body}\n    </page>"), 1);
        };
        let mut e = Edits::new(xml);
        for (j, x) in [("name", "staticName"), ("visible", "visibilityExpr"), ("icon", "iconId"), ("width", "pageWidth")] { if let (Some(v), Some(c)) = (it[j].as_str(), n.child(x)) { e.text(c, v) } }
        if let Some(hide) = it["hidden"].as_bool() {
            if let Some(c) = n.child("papillonHideFromNav") {
                if !hide { e.replace_range(c.range().start, c.range().end, String::new()); }
                else if c.all_text() != "true" { e.text(c, "true"); }
            } else if hide {
                if let Some(c) = n.child("urlStub") { e.insert(c.range().end, "<papillonHideFromNav>true</papillonHideFromNav>".into()); }
            }
        }
        if n.child("visibilityExpr").is_none() && !s(it, "visible").trim().is_empty() {
            let at = n.child("pageWidth").or_else(|| n.child("page")).map(|c| c.range().start)
                .unwrap_or_else(|| n.last_element_child().unwrap_or(*n).range().end);
            e.insert(at, format!("<visibilityExpr>{}</visibilityExpr>", esc(s(it, "visible"))));
        }
        if let Some(u) = n.child("uiObject") {
            if let (Some(v), Some(a)) = (it["target"].as_str(), u.attributes().find(|a| a.name() == "uuid")) { let r = a.range_value(); e.replace_range(r.start, r.end, esc_attr(v)) }
            if let (Some(v), Some(a)) = (it["targetType"].as_str(), u.attributes().find(|a| a.name() == "type")) { let want = format!("a:{}", ui_type(v)); if a.value() != want { let r = a.range_value(); e.replace_range(r.start, r.end, want) } }
        }
        if let Some(k) = it["children"].as_array() {
            let had = n.kids("page");
            e.members(*n, &had, pages(xml, &k.iter().collect::<Vec<_>>(), old), "\n      ");
        }
        e.slice(n.range().start, n.range().end)
    }).collect()
}

/// Makes one list inside an object match `items`: kept items keep their XML
/// apart from the changed values, new ones are added, missing ones are removed.
fn sync(xml: &str, at: &[&str], tag: &'static str, key: &str, items: &[&J], texts: &[(&str, &str)], new: &dyn Fn(&J) -> String, before: &[&str]) -> Result<String> {
    let d = doc(xml)?;
    let Some(p) = d.root_element().path(at) else { bail!("This object has no place for {tag}") };
    let old = p.kids(tag);
    let mut out = vec![];
    for it in items {
        let k = s(it, key);
        // JSON calls it uuid or url; the XML has it as an attribute or element
        let found = old.iter().find(|n| !k.is_empty() && if key == "uuid" { n.attr("uuid").unwrap_or_else(|| n.txt("uuid")) == k } else { n.txt("urlStub") == k });
        let Some(n) = found else { out.push(new(it)); continue };
        let mut e = Edits::new(xml);
        for (j, x) in texts { if let (Some(v), Some(c)) = (it[*j].as_str(), n.child(x)) { e.text(c, v) } }
        // Guided security that couldn't be read hides the item. A designer who writes a new visibility rule replaces it
        if it["guided"] == "false()" && it["visible"].as_str().is_some_and(|v| !v.trim().is_empty() && v != n.txt("visibilityExpr")) {
            if let Some(c) = n.child("recordUiSecurityType") { e.text(c, "EXPRESSION") }
        }
        if matches!(tag, "relatedActionCfg" | "recordListActionCfg") {
            if let Some(title) = it["title"].as_str() {
                let fixed = if n.child("staticTitle").is_some() { "staticTitle" } else { "staticTitleString" };
                let dynamic = it["titleIsExpr"].as_bool().unwrap_or_else(|| n.txt(fixed).is_empty());
                let (wanted, other) = if dynamic { ("titleExpr",fixed) } else { (fixed,"titleExpr") };
                if let Some(child) = n.child(wanted) {
                    e.text(child, title);
                    if dynamic { if let Some(old) = n.child(other) { e.text(old, "") } }
                } else if let Some(old) = n.child(other) {
                    let prefix = old.tag_name().namespace().and_then(|uri| old.lookup_prefix(uri)).map(|p| format!("{p}:")).unwrap_or_default();
                    e.replace(old, format!("<{prefix}{wanted}>{}</{prefix}{wanted}>",esc(title)));
                }
            }
        }
        for c in ["target", "uiObject"] { if let (Some(v), Some(a)) = (it["target"].as_str(), n.child(c).and_then(|c| c.attributes().find(|a| a.name() == "uuid"))) { let r = a.range_value(); e.replace_range(r.start, r.end, esc_attr(v)) } }
        if let (Some(v), Some(a)) = (it["targetType"].as_str(), n.child("uiObject").and_then(|c| c.attributes().find(|a| a.name() == "type"))) { let want = format!("a:{}", ui_type(v)); if a.value() != want { let r = a.range_value(); e.replace_range(r.start, r.end, want) } }
        out.push(e.slice(n.range().start, n.range().end));
    }
    let mut e = Edits::new(xml);
    let indent = if tag == "field" { "\n      " } else { "\n    " };
    if let Some(next) = before.iter().find_map(|b| p.child(b)).filter(|_| old.is_empty() && !out.is_empty()) {
        e.insert(next.range().start, out.join(indent) + indent);
    } else { e.members(p, &old, out, indent) }
    let r = e.done();
    doc(&r)?;
    Ok(r)
}

/// User filters are the `fieldCfg` entries marked as facets. Others hold sort and search settings, and stay.
/// Each filter is on a field (`field`, a field or relationship/field UUID path) or an expression (`expr`, giving a!recordFilterList).
fn filters(xml: &str, items: &[&J]) -> Result<String> {
    let d = doc(xml)?;
    let Some(rt) = d.root_element().path(&["recordType"]) else { bail!("This object has no place for user filters") };
    let old: Vec<_> = rt.kids("fieldCfg").into_iter().filter(|n| n.txt("isFacet") == "true").collect();
    let mut e = Edits::new(xml);
    let mut seen = std::collections::HashSet::new();
    for it in items {
        let name = s(it, "name").trim();
        if name.is_empty() { bail!("Each user filter needs a name") }
        if !seen.insert(name.to_lowercase()) { bail!("Two user filters are named {name}") }
        if s(it, "expr").trim().is_empty() && s(it, "field").is_empty() { bail!("The filter {name} needs a field or an expression") }
    }
    let label = |it: &J| if s(it, "labelExpr").trim().is_empty() { format!("\"{}\"", s(it, "label").trim().replace('"', "\"\"")) } else { s(it, "labelExpr").trim().to_string() };
    let new = |it: &J| -> String {
        let (expr, field) = (s(it, "expr").trim(), s(it, "field"));
        let id = or(s(it, "uuid"), "").to_string(); let id = if id.is_empty() { crate::new::id() } else { id };
        format!("<a:fieldCfg a:uuid=\"{}\" name=\"{}\">
      <a:description/>{}
      <a:isSortable>false</a:isSortable>
      <a:isSearchable>false</a:isSearchable>
      <a:isFacet>true</a:isFacet>
      <a:facetType>{}</a:facetType>
      <a:isExclusiveFacet>true</a:isExclusiveFacet>{}
      <a:facetLabelExpr>{}</a:facetLabelExpr>
      <a:visibilityExpr/>
      {}
      <a:allowMultipleSelections>{}</a:allowMultipleSelections>
    </a:fieldCfg>", esc_attr(&id), esc_attr(s(it, "name").trim()),
            if expr.is_empty() { format!("\n      <a:sourceRef>{}</a:sourceRef>", esc(field)) } else { String::new() },
            if expr.is_empty() { "CUSTOM_BUCKETS_CLOSED" } else { "EXPRESSION" },
            if expr.is_empty() { String::new() } else { format!("\n      <a:facetExpr>{}</a:facetExpr>", esc(expr)) },
            // A label is an expression; plain text is quoted
            esc(&label(it)),
            // What is chosen before anyone chooses: an expression giving one or more choices
            if s(it, "default").trim().is_empty() || !expr.is_empty() { "<a:defaultOptionExpr/>".to_string() } else { format!("<a:defaultOptionExpr>{}</a:defaultOptionExpr>", esc(s(it, "default").trim())) },
            it["multiple"] == true)
    };
    // Filters can have settings the editor doesn't show, such as who sees them. They stay as they are
    let edit = |n: roxmltree::Node, it: &J, e: &mut Edits| -> bool {
        let expr = s(it, "expr").trim();
        let mut set = vec![("facetLabelExpr", label(it)), ("allowMultipleSelections", (it["multiple"] == true).to_string())];
        if expr.is_empty() { set.push(("sourceRef", s(it, "field").into())); set.push(("defaultOptionExpr", s(it, "default").trim().into())) } else { set.push(("facetExpr", expr.into())) }
        // A filter that now works the other way round, or lacks a part that needs a value, is written anew
        if expr.is_empty() != n.txt("facetExpr").trim().is_empty() || set.iter().any(|(k, v)| n.child(k).is_none() && !v.is_empty() && v != "false") { return false }
        let Some(name) = n.attributes().find(|a| a.name() == "name") else { return false };
        if name.value() != s(it, "name").trim() { let x = name.range_value(); e.replace_range(x.start, x.end, esc_attr(s(it, "name").trim())) }
        for (k, v) in set { if let Some(c) = n.child(k).filter(|c| c.all_text().trim() != v) { e.content(c, esc(&v)) } }
        true
    };
    // Kept filters are changed in place; removed ones go; new ones follow the last
    for n in &old {
        let id = n.attr("uuid").unwrap_or_default();
        match items.iter().find(|it| s(it, "uuid") == id) {
            Some(it) => if !edit(*n, it, &mut e) { e.replace(*n, new(it)) },
            None => {
                // Also takes the line break before it
                let r = n.range(); let start = xml[..r.start].trim_end_matches([' ', '\t']).trim_end_matches('\n').len();
                e.replace_range(start, r.end, String::new())
            }
        }
    }
    let added: Vec<String> = items.iter().filter(|it| !old.iter().any(|n| n.attr("uuid").as_deref() == Some(s(it, "uuid")) && !s(it, "uuid").is_empty())).map(|it| new(it)).collect();
    if !added.is_empty() {
        let body = added.join("\n    ");
        let after = rt.kids("fieldCfg").last().copied().or_else(|| rt.kids("listViewTemplateExpr").last().copied());
        match after { Some(n) => e.insert(n.range().end, format!("\n    {body}")), None => match rt.child("detailViewCfg") { Some(n) => e.insert(n.range().start, format!("{body}\n    ")), None => bail!("This record type has no place for user filters") } }
    }
    let r = e.done();
    doc(&r)?;
    Ok(r)
}

/// Applies edited `fields`, `relationships`, `views`, `actions` or `pages` to the object.
pub fn update(kind: &str, xml: &str, c: &J) -> Result<String> {
    let mut x = xml.to_string();
    let get = |k: &str| c[k].as_array().map(|a| a.iter().collect::<Vec<_>>());
    if kind == "site" {
        if let Some(p) = get("pages") {
            if p.len() > 10 { bail!("A navigation bar holds up to ten pages and page groups") }
            let mut seen = std::collections::HashSet::new();
            let mut pending = p.clone();
            while let Some(i) = pending.pop() {
                if let Some(children) = i["children"].as_array() {
                    if children.len() > 10 { bail!("A page group holds up to ten pages") }
                    pending.extend(children);
                }
                let u = s(i, "url");
                if u.is_empty() || !u.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') { bail!("Page addresses can only have letters, numbers, - and _") }
                if !seen.insert(u.to_string()) { bail!("Two pages have the address {u}") }
            }
            let d = doc(&x)?;
            let Some(site) = d.root_element().child("site") else { bail!("This object has no place for pages") };
            let old: Vec<roxmltree::Node> = site.descendants().filter(|n| n.is_element() && n.tag_name().name() == "page").collect();
            let top = site.kids("page");
            let items = pages(&x, &p, &old);
            let mut e = Edits::new(&x);
            if let Some(next) = ["visibility", "headerBackgroundColor"].iter().find_map(|b| site.child(b)).filter(|_| top.is_empty() && !items.is_empty()) {
                e.insert(next.range().start, items.join("\n    ") + "\n    ");
            } else { e.members(site, &top, items, "\n    ") }
            let r = e.done();
            doc(&r)?;
            x = r;
        }
        // Pictures are named by attribute rather than by text
        for (k, tag) in [("logo", "logoRef"), ("favicon", "faviconRef")] {
            let Some(v) = c[k].as_str() else { continue };
            let d = doc(&x)?;
            let site = d.root_element().child("site").context("Missing site")?;
            let Some(a) = site.child(tag).and_then(|n| n.attributes().find(|a| a.name() == "uuid")) else {
                if site.child(tag).is_some() { bail!("Check the site's {k} reference") }
                let mut e = Edits::new(&x);
                let at = site.child("showName").map(|n| n.range().start).unwrap_or(site.last_element_child().context("Empty site")?.range().end);
                e.insert(at, format!("<{tag} a:uuid=\"{}\" xsi:type=\"a:CollaborationDocument\"/>", esc_attr(v)));
                x = e.done();
                continue
            };
            let r = a.range_value();
            let mut e = Edits::new(&x); e.replace_range(r.start, r.end, esc_attr(v)); x = e.done();
        }
        return Ok(x);
    }
    if kind != "recordType" { return Ok(x) }
    // Keep database declarations in the exported XML without adding Appian elements.
    if let Some(rules) = c.get("constraints").filter(|v| !v.is_null()) {
        let d = doc(&x)?;
        let root = d.root_element();
        let mut edits = Edits::new(&x);
        let pi = format!("<?papillon-constraints {}?>", rules.to_string().replace('>', "\\u003e"));
        if let Some(n) = root.children().find(|n| n.pi().is_some_and(|p| p.target == "papillon-constraints")) {
            edits.replace(n, pi);
        } else if let Some(n) = root.child("recordType") { edits.insert(n.range().start, format!("{pi}\n  ")) }
        x = edits.done();
    }
    if let Some(labels) = c.get("eventLabels") {
        use serde_json::json;
        if !labels.is_object() { bail!("Expected record event labels") }
        let mut values = json!({});
        for op in ["Created", "Updated"] {
            let label = labels[op].as_str().unwrap_or("").trim();
            if label.chars().count() > 120 { bail!("Use at most 120 characters for an event label") }
            if !label.is_empty() { values[op] = json!(label); }
        }
        let d = doc(&x)?;
        let root = d.root_element();
        let mut edits = Edits::new(&x);
        for n in root.children().filter(|n| n.pi().is_some_and(|p| p.target == "papillon-event-labels")) { edits.replace(n, String::new()); }
        if values != json!({}) {
            let pi = format!("<?papillon-event-labels {}?>", values.to_string().replace('>', "\\u003e"));
            if let Some(n) = root.child("recordType") { edits.insert(n.range().start, pi); }
        }
        x = edits.done();
    }
    if let Some(color) = c["headerColor"].as_str() {
        let d = doc(&x)?;
        let root = d.root_element();
        let mut edits = Edits::new(&x);
        for n in root.children().filter(|n| n.pi().is_some_and(|p| p.target == "papillon-record-color")) { edits.replace(n, String::new()); }
        if !color.is_empty() {
            if color.len() != 7 || !color.starts_with('#') || !color[1..].bytes().all(|c| c.is_ascii_hexdigit()) { bail!("Use #RRGGBB for the header color") }
            if let Some(n) = root.child("recordType") { edits.insert(n.range().start, format!("<?papillon-record-color {color}?>")); }
        }
        x = edits.done();
    }
    // Field-level security: {field uuid: [group uuids]}. A field with groups is shown only to their members and administrators.
    if let Some(m) = c["fieldSecurity"].as_object() {
        let d = doc(&x)?;
        let root = d.root_element();
        let mut keep = serde_json::Map::new();
        for (f, g) in m {
            let groups: Vec<&str> = g.as_array().into_iter().flatten().filter_map(J::as_str).filter(|g| !g.is_empty()).collect();
            if f.is_empty() || f.len() > 100 || groups.len() > 50 || groups.iter().any(|g| g.len() > 100 || g.contains("?>")) || f.contains("?>") { bail!("Field security lists up to 50 groups per field") }
            if !groups.is_empty() { keep.insert(f.clone(), json!(groups)); }
        }
        let mut edits = Edits::new(&x);
        for n in root.children().filter(|n| n.pi().is_some_and(|p| p.target == "papillon-field-security")) { edits.replace(n, String::new()); }
        if !keep.is_empty() { if let Some(n) = root.child("recordType") { edits.insert(n.range().start, format!("<?papillon-field-security {}?>", J::Object(keep))); } }
        x = edits.done();
    }
    if let Some(on) = c["events"].as_bool() {
        let d = doc(&x)?;
        let root = d.root_element();
        let mut edits = Edits::new(&x);
        for n in root.children().filter(|n| n.pi().is_some_and(|p| p.target == "papillon-record-events")) { edits.replace(n, String::new()); }
        if on {
            if let Some(n) = root.child("recordType") { edits.insert(n.range().start, "<?papillon-record-events?>".into()); }
        }
        x = edits.done();
    }
    // Designer overrides leave imported security XML intact. Clearing them restores that policy.
    if let Some(rules) = c.get("rowSecurity").filter(|v| v.is_array()) {
        for r in rules.as_array().into_iter().flatten() {
            if r["everyone"] != true && r["groups"].as_array().is_none_or(|g| g.is_empty()) { bail!("Each security rule needs a group, or everyone") }
        }
        let d = doc(&x)?;
        let root = d.root_element();
        let mut edits = Edits::new(&x);
        let pi = format!("<?papillon-row-security {}?>", rules.to_string().replace('>', "\\u003e"));
        match root.children().find(|n| n.pi().is_some_and(|p| p.target == "papillon-row-security")) {
            Some(n) if rules.as_array().is_some_and(|a| a.is_empty()) => edits.replace(n, String::new()),
            Some(n) => edits.replace(n, pi),
            None if rules.as_array().is_some_and(|a| a.is_empty()) => {}
            None => if let Some(n) = root.child("recordType") { edits.insert(n.range().start, format!("{pi}\n  ")) },
        }
        x = edits.done();
    }
    if let Some(f) = get("fields") {
        let mut seen = std::collections::HashSet::new();
        for i in &f { let n = s(i, "name"); if n.is_empty() { bail!("Every field needs a name") } if !seen.insert(n.to_lowercase()) { bail!("Two fields are named {n}") } }
        for i in f.iter().filter(|i| i["custom"] == true) { if s(i, "expr").trim().is_empty() { bail!("The custom field {} needs an expression", s(i, "name")) } }
        // An unknown type would quietly become a text column
        for i in &f {
            let t = or(s(i, "type"), "Text"); let t = t.rsplit('}').next().unwrap_or(t);
            if !matches!(t, "UUID" | "Text" | "Integer" | "Decimal" | "Boolean" | "Date" | "Datetime" | "DateTime" | "Time" | "User" | "Group" | "Document" | "Any Type" | "string" | "int" | "double" | "boolean" | "date" | "dateTime" | "time")
                { bail!("The field {} has a type Papillon doesn't know: {t}. Use Text, UUID, Integer, Decimal, Boolean, Date, DateTime, Time, User, Group or Document", s(i, "name")) }
        }
        if f.iter().filter(|i| i["key"] == true && i["custom"] != true).count() != 1 { bail!("Choose exactly one field as the primary key") }
        x = sync(&x, &["recordType", "sourceConfiguration"], "field", "uuid", &f, &[("name", "fieldName"), ("label", "displayName"), ("expr", "customFieldExpr")], &field, &["uuid"])?;
    }
    if let Some(r) = get("relationships") { x = sync(&x, &["recordType"], "recordRelationshipCfg", "uuid", &r, &[("name", "relationshipName")], &relationship, &["recordTypeSearchCfg", "sourceConfiguration"])?; }
    if let Some(v) = get("views") { x = sync(&x, &["recordType"], "detailViewCfg", "url", &v, &[("name", "nameExpr"), ("ui", "uiExpr"), ("visible", "visibilityExpr")], &view, &["isSystem", "titleExpr"])?; }
    if let Some(f) = get("filters") { x = filters(&x, &f)?; }
    if let Some(a) = get("actions") {
        let t = &[("context", "contextExpr"), ("visible", "visibilityExpr"), ("icon", "iconId"), ("description", "staticDescriptionString"), ("description", "staticDescription"), ("dialogSize", "dialogSize")];
        let (l, r): (Vec<&J>, Vec<&J>) = a.into_iter().partition(|a| a["list"] == true);
        x = sync(&x, &["recordType"], "relatedActionCfg", "uuid", &r, t, &action, &["titleExpr"])?;
        x = sync(&x, &["recordType"], "recordListActionCfg", "uuid", &l, t, &action, &["titleExpr"])?;
    }
    Ok(x)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test] fn pages_and_groups() {
        let (_, p, x) = crate::new::object(&crate::new::Spec { kind: "site", name: "S", description: "", parent: "", expression: "", ty: "", values: &[], params: &[], url: "s", method: "" }).unwrap();
        let pg = |u: &str| json!({ "name": u, "url": u, "target": format!("t-{u}"), "targetType": "interface" });
        let x = update("site", &x, &json!({ "pages": [pg("a"), { "name": "More", "url": "more", "group": true, "children": [pg("b"), pg("c")] }] })).unwrap();
        let o = crate::parse_object(&p, &x).unwrap();
        assert_eq!((o.data["pages"][0]["target"].as_str(), o.data["pages"][1]["children"][1]["url"].as_str(), o.data["pages"][1]["group"].as_bool()), (Some("t-a"), Some("c"), Some(true)));
        assert_eq!(update("site", &x, &o.data).unwrap(), x);
        // Imported sites may omit the visibility tag on both pages and groups.
        let legacy = x.replace("<visibilityExpr>=true()</visibilityExpr>", "");
        let mut rules = o.data.clone();
        rules["pages"][1]["visible"] = json!("false()");
        rules["pages"][1]["children"][0]["visible"] = json!("2 < 3");
        let saved = update("site", &legacy, &rules).unwrap();
        let read = crate::parse_object(&p, &saved).unwrap();
        assert_eq!(read.data["pages"][1]["visible"], "false()");
        assert_eq!(read.data["pages"][1]["children"][0]["visible"], "2 < 3");
        // A page moves out of its group, and the group gets a new name
        let y = update("site", &x, &json!({ "pages": [{ "url": "c" }, { "url": "more", "name": "Other", "children": [{ "url": "b" }, { "url": "a" }] }] })).unwrap();
        let o = crate::parse_object(&p, &y).unwrap();
        assert_eq!((o.data["pages"][0]["target"].as_str(), o.data["pages"][1]["name"].as_str(), o.data["pages"][1]["children"][1]["target"].as_str()), (Some("t-c"), Some("Other"), Some("t-a")));
        assert!(update("site", &x, &json!({ "pages": [pg("a"), { "url": "g", "children": [pg("a")] }] })).is_err());
        let z = crate::object::apply(&crate::parse_object(&p, &x.replace("        <navigationBarStyle>STYLE1</navigationBarStyle>\n", "")).unwrap(), &crate::object::Change { fields: [("navigationBarStyle".to_string(), "STYLE2".to_string())].into(), ..Default::default() }).unwrap();
        assert!(z.contains("</buttonShape><navigationBarStyle>STYLE2</navigationBarStyle>"), "{z}");
    }
    #[test] fn nested_pages_preserve_links_and_site_icon() {
        let (_, path, xml) = crate::new::object(&crate::new::Spec { kind: "site", name: "Shop", description: "", parent: "", expression: "", ty: "", values: &[], params: &[], url: "shop", method: "" }).unwrap();
        let xml = xml.lines().filter(|l| !l.contains("faviconRef")).collect::<Vec<_>>().join("\n");
        let mut data = json!({"favicon":"icon", "pages":[{"url":"a","children":[{"url":"b","children":[{"url":"c","target":"i","hidden":true}]}]}]});
        let xml = update("site", &xml, &data).unwrap();
        let o = crate::parse_object(&path, &xml).unwrap();
        assert_eq!(o.data["favicon"], "icon");
        assert_eq!(o.data["pages"][0]["children"][0]["children"][0]["hidden"], true);
        data["pages"][0]["children"][0]["children"][0]["hidden"] = json!(false);
        let shown = update("site", &xml, &data).unwrap();
        assert!(!shown.contains("papillonHideFromNav"));
        assert_eq!(crate::parse_object(&path, &shown).unwrap().data["pages"][0]["children"][0]["children"][0]["target"], "i");
        data["pages"][0]["children"][0]["children"][0]["url"] = json!("a");
        assert!(update("site", &xml, &data).is_err());
    }
    #[test] fn event_labels() {
        let (_, p, x) = record_type("Task", "Tasks", "", "task");
        let labels = json!({"Created":"Opened", "Updated":"Reviewed ?> <ok>"});
        let x = update("recordType", &x, &json!({"events":true, "eventLabels":labels})).unwrap();
        let x = update("recordType", &x, &json!({"events":false})).unwrap();
        let data = crate::parse_object(&p, &x).unwrap().data;
        assert_eq!(data["eventLabels"], labels);
        assert_eq!(data["events"], false);
        assert!(update("recordType", &x, &json!({"eventLabels":{"Updated":"x".repeat(121)}})).is_err());
        assert!(!update("recordType", &x, &json!({"eventLabels":{}})).unwrap().contains("papillon-event-labels"));
    }
    #[test] fn short_list_action_tags() {
        let (_, path, base) = record_type("Ticket", "Tickets", "", "ticket");
        let xml = update("recordType", &base, &json!({"actions":[{"list":true,"uuid":"open","title":"Open","description":"Details","target":"flow"}]})).unwrap()
            .replace("staticTitleString","staticTitle").replace("staticDescriptionString","staticDescription");
        let mut data = crate::parse_object(&path, &xml).unwrap().data;
        assert_eq!(data["actions"][0]["title"], "Open");
        assert_eq!(data["actions"][0]["titleIsExpr"], false);
        assert_eq!(data["actions"][0]["description"], "Details");
        assert_eq!(update("recordType",&xml,&json!({"actions":data["actions"]})).unwrap(), xml);
        data["actions"][0]["title"] = json!("Start");
        let edit = update("recordType",&xml,&json!({"actions":data["actions"]})).unwrap();
        assert_eq!(edit, xml.replace(">Open<",">Start<"));
    }
    #[test] fn build_and_edit_a_record_type() {
        let (u, p, x) = record_type("Task & co", "Tasks", "d", "task");
        let f = |u: &str, n: &str, k: bool| json!({ "uuid": u, "name": n, "type": "Integer", "key": k });
        let x = update("recordType", &x, &json!({ "fields": [f("f1", "id", true), f("f2", "owner", false)], "relationships": [{ "uuid": "r1", "name": "who", "target": "t2", "type": "MANY_TO_ONE", "from": "f2", "to": "z" }], "views": [{ "name": "\"Summary\"", "ui": "1 < 2", "url": "summary" }], "actions": [{ "uuid": "a1", "key": "go", "title": "Go", "target": "pm" }, { "uuid": "a2", "key": "new", "title": "New", "target": "pm", "list": true }] })).unwrap();
        let o = crate::parse_object(&p, &x).unwrap();
        assert_eq!((o.uuid.as_str(), o.name.as_str(), o.data["fields"].as_array().unwrap().len()), (u.as_str(), "Task & co", 2));
        assert_eq!((o.data["relationships"][0]["from"].as_str(), o.data["views"][0]["ui"].as_str(), o.data["actions"].as_array().unwrap().len()), (Some("f2"), Some("1 < 2"), 2));
        // Saving what was read changes nothing
        assert_eq!(update("recordType", &x, &o.data).unwrap(), x);
        let mut edits = o.data.clone();
        edits["actions"][0]["titleIsExpr"] = json!(true);
        edits["actions"][0]["title"] = json!(r#"rv!identifier & "!""#);
        let dynamic = update("recordType", &x, &edits).unwrap();
        let actions = crate::parse_object(&p, &dynamic).unwrap().data;
        assert_eq!(actions["actions"][0]["titleIsExpr"], true);
        assert_eq!(actions["actions"][0]["title"], edits["actions"][0]["title"]);
        assert_eq!(update("recordType", &dynamic, &o.data).unwrap(), x);
        // Reorder, rename and remove
        let y = update("recordType", &x, &json!({ "fields": [f("f2", "owner2", false), f("f1", "id", true)], "views": [] })).unwrap();
        let o = crate::parse_object(&p, &y).unwrap();
        assert_eq!((o.data["fields"][0]["name"].as_str(), o.data["views"].as_array().unwrap().len()), (Some("owner2"), 0));
        // User filters: added, changed and removed, leaving other field settings alone
        let y = update("recordType", &y, &json!({ "filters": [{ "name": "Owner", "field": "f2", "label": "Owner", "multiple": true }, { "name": "Mine", "expr": "a!recordFilterList(name: \"Mine\", options: {})" }] })).unwrap();
        let o = crate::parse_object("recordType/t.xml", &y).unwrap();
        let fs = o.data["filters"].as_array().unwrap();
        assert_eq!((fs.len(), fs[0]["field"].as_str(), fs[0]["multiple"].as_bool(), fs[1]["expr"].as_str().map(|e| e.starts_with("a!recordFilterList")), fs[0]["label"].as_str()), (2, Some("f2"), Some(true), Some(true), Some("\"Owner\"")));
        let keep = fs[1]["uuid"].as_str().unwrap().to_string();
        let z = update("recordType", &y, &json!({ "filters": [{ "uuid": keep, "name": "Just mine", "expr": "a!recordFilterList(name: \"Mine\", options: {})" }] })).unwrap();
        let o = crate::parse_object("recordType/t.xml", &z).unwrap();
        assert_eq!((o.data["filters"].as_array().unwrap().len(), o.data["filters"][0]["uuid"].as_str(), o.data["filters"][0]["name"].as_str()), (1, Some(keep.as_str()), Some("Just mine")));
        // Settings of an imported filter that the editor doesn't show survive edits to it and to its neighbours
        let kept = y.replacen("<a:visibilityExpr/>", "<a:visibilityExpr>true</a:visibilityExpr>", 1).replacen("<a:isExclusiveFacet>true<", "<a:isExclusiveFacet>false<", 1);
        let mut fs = crate::parse_object("recordType/t.xml", &kept).unwrap().data["filters"].clone();
        for f in fs.as_array_mut().unwrap() { f["labelExpr"] = f["label"].clone(); }
        assert_eq!(update("recordType", &kept, &json!({ "filters": fs })).unwrap(), kept);
        fs[0]["name"] = json!("Owned & \"by\""); fs[0]["default"] = json!("\"ana\""); fs[1]["name"] = json!("Other");
        let z = update("recordType", &kept, &json!({ "filters": fs })).unwrap();
        let o = crate::parse_object("recordType/t.xml", &z).unwrap();
        assert!(z.contains("<a:visibilityExpr>true</a:visibilityExpr>") && z.contains("<a:isExclusiveFacet>false<"), "{z}");
        assert_eq!((o.data["filters"][0]["name"].as_str(), o.data["filters"][0]["default"].as_str(), o.data["filters"][1]["name"].as_str()), (Some("Owned & \"by\""), Some("\"ana\""), Some("Other")));
        assert!(update("recordType", &x, &json!({ "fields": [f("f1", "id", false)] })).unwrap_err().to_string().contains("primary key"));
    }
    #[test] fn a_uuid_field_reads_as_text_in_appian() {
        let fields = json!([{ "uuid": "f1", "name": "token", "type": "UUID", "key": true }, { "uuid": "f2", "name": "title", "type": "Text" }]);
        let xml = field(&fields[0]) + &field(&fields[1]);
        assert!(xml.contains("}Text</type><?papillon-type UUID?>") && !xml.contains("}UUID<"), "{xml}");
        let (_, p, x) = record_type("Token", "Tokens", "", "token");
        let x = update("recordType", &x, &json!({ "fields": fields })).unwrap();
        let o = crate::parse_object(&p, &x).unwrap();
        assert_eq!((o.data["fields"][0]["type"].as_str(), o.data["fields"][1]["type"].as_str().map(|t| t.ends_with("}Text"))), (Some("UUID"), Some(true)));
        // Saving what was read keeps it
        let y = update("recordType", &x, &json!({ "fields": o.data["fields"] })).unwrap();
        assert_eq!(crate::parse_object(&p, &y).unwrap().data["fields"], o.data["fields"]);
    }
}
