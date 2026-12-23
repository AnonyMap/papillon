//! XML for objects created in Papillon Designer, written in the package format.
use crate::object::{param_xml, split_type, Param};
use crate::xml::{esc, esc_attr};
use anyhow::{bail, Result};

pub const HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";
const A: &str = "xmlns:a=\"http://www.appian.com/ae/types/2009\"";
const VIS: &str = "<visibility>\n            <advertise>false</advertise>\n            <hierarchy>true</hierarchy>\n            <indexable>true</indexable>\n            <quota>false</quota>\n            <searchable>true</searchable>\n            <system>false</system>\n            <unlogged>false</unlogged>\n        </visibility>";

pub fn id() -> String { uuid::Uuid::new_v4().to_string() }
fn content_roles(inherit: bool) -> String {
    let r = |n: &str, i: bool| format!("\n        <role inherit=\"{i}\" allowForAll=\"false\" name=\"{n}\">\n            <users/>\n            <groups/>\n        </role>");
    format!("<roleMap public=\"true\">{}{}{}{}{}{}\n    </roleMap>", r("readers", inherit), r("authors", inherit), r("administrators", inherit), r("denyReaders", false), r("denyAuthors", false), r("denyAdministrators", false))
}
fn roles(names: &[&str]) -> String { format!("<roleMap>{}\n    </roleMap>", names.iter().map(|n| format!("\n        <role name=\"{n}\">\n            <users/>\n            <groups/>\n        </role>")).collect::<String>()) }

pub struct Spec<'a> { pub kind: &'a str, pub name: &'a str, pub description: &'a str, pub parent: &'a str, pub expression: &'a str, pub ty: &'a str, pub values: &'a [String], pub params: &'a [Param], pub url: &'a str, pub method: &'a str }

/// Returns the new object's UUID, package path and XML.
pub fn object(s: &Spec) -> Result<(String, String, String)> {
    let (u, v) = (id(), id());
    let (n, d) = (esc(s.name), esc(s.description));
    let head = format!("<name>{n}</name>\n        <uuid>{u}</uuid>\n        <description>{d}</description>");
    let parent = format!("<parentUuid>{}</parentUuid>", esc(s.parent));
    let hist = format!("<history>\n        <historyInfo versionUuid=\"{v}\"/>\n    </history>");
    let content = |tag: &str, body: String| format!("{HEAD}<contentHaul {A}>\n    <versionUuid>{v}</versionUuid>\n    <{tag}>\n        {head}\n        {parent}\n        {VIS}{body}\n    </{tag}>\n    {}\n    {hist}\n</contentHaul>\n", content_roles(!s.parent.starts_with("SYSTEM_")));
    Ok(match s.kind {
        "rule" | "interface" => {
            let p = s.params.iter().map(|p| format!("\n        {}", param_xml(p))).collect::<String>();
            let (ed, custom) = if s.kind == "interface" { ("interface", "\n        <isCustom>false</isCustom>") } else { ("legacy", "") };
            (u.clone(), format!("content/{u}.xml"), content(s.kind, format!("\n        <definition>{}</definition>{p}\n        <preferredEditor>{ed}</preferredEditor>\n        <offlineEnabled>false</offlineEnabled>{custom}", esc(s.expression))))
        }
        "processReport" => { let body = format!("\n        {}", report_data(&serde_json::json!([{ "id": 0, "name": "Task", "expr": "tp!name" }, { "id": 1, "name": "Process", "expr": "pp!name" }, { "id": 2, "name": "Received", "expr": "tp!starttime" }, { "id": 3, "name": "Due", "expr": "tp!deadline" }, { "id": 4, "name": "Task ID", "expr": "tp!id" }]), true)?); (u.clone(), format!("content/{u}.xml"), content("report", body)) }
        "constant" => {
            let (ns, t) = split_type(s.ty);
            let val = if t.trim_end_matches("?list") == "UserOrGroup" {
                crate::object::people_xml(s.values, t.ends_with("?list"))?
            } else if t.ends_with("?list") { s.values.iter().map(|x| format!("<el>{}</el>", esc(x))).collect() } else { esc(s.values.first().map_or("", |x| x)) };
            let one = s.values.first().map_or("", |x| x);
            let val = if t == "DataStoreEntity" { format!("<value a:id=\"{}\"/>", esc_attr(one)) } else if t == "TempoFeed" { format!("<value a:id=\"{}\"/>", esc_attr(one)) } else if matches!(t.as_str(), "Document" | "Folder" | "Group" | "ProcessReport" | "ProcessModel" | "RecordType") { format!("<value a:uuid=\"{}\"/>", esc_attr(one)) } else { format!("<value>{val}</value>") };
            (u.clone(), format!("content/{u}.xml"), content("constant", format!("\n        <typedValue>\n            <type>\n                <name>{}</name>\n                <namespace>{}</namespace>\n            </type>\n            {val}\n        </typedValue>\n        <isEnvironmentSpecific>false</isEnvironmentSpecific>", esc(&t), esc(&ns))))
        }
        "decision" => {
            let f = |n: &str| format!("#\"SYSTEM_SYSRULES_{n}\"");
            let t = "'type!{http://www.appian.com/ae/types/2009}Text'";
            let def = format!("a!dd(value: {}('hitPolicy': {}(\"UNIQUE\"), 'inputs': {{{}('name': \"input\", 'type': {t}, 'id': 1, 'restrictionType': {}(\"NONE\"))}}, 'outputs': {{{}('id': 1, 'name': \"output\", 'type': {t}, 'restrictionType': {}(\"NONE\"), 'returnListType': false)}}, 'rules': {{}}, 'isUnique': true, 'defaultOutputs': {{}}))", f("dd_dd"), f("dd_dhp"), f("dd_di"), f("dd_dirt"), f("dd_do"), f("dd_dort"));
            let x = content("decision", format!("\n        <definition>{}</definition>\n        <preferredEditor>legacy</preferredEditor>\n        <offlineEnabled>false</offlineEnabled>\n        <outputMetadataList/>\n        <hitPolicy>UNIQUE</hitPolicy>", esc(&def)));
            // Written once more through the editor, so new and edited decisions have the same form
            let path = format!("content/{u}.xml");
            let table = crate::edit::decision(&def).expect("the blank table can be read");
            let x = crate::edit::write_decision(&crate::parse_object(&path, &x)?, &table, true)?;
            (u.clone(), path, x)
        }
        "integration" => {
            let p = s.params.iter().map(|p| format!("\n        {}", param_xml(p))).collect::<String>();
            (u.clone(), format!("content/{u}.xml"), content("outboundIntegration", format!("\n        <definition></definition>{p}\n        <metadataExpr></metadataExpr>\n        <preferredEditor>legacy</preferredEditor>\n        <offlineEnabled>false</offlineEnabled>\n        <sharedConfigParameters>\n            <a:Dictionary xmlns:xsd=\"http://www.w3.org/2001/XMLSchema\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">\n                <url xsi:type=\"xsd:string\"/>\n                <isInheritedUrlOptionSelected xsi:type=\"xsd:boolean\">false</isInheritedUrlOptionSelected>\n                <relativePath xsi:type=\"xsd:string\"/>\n                <authType xsi:type=\"xsd:string\">None</authType>\n                <authDetails xsi:type=\"xsd:string\"/>\n            </a:Dictionary>\n        </sharedConfigParameters>\n        <configParameters>\n            <a:Dictionary xmlns:xsd=\"http://www.w3.org/2001/XMLSchema\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">\n                <contentType xsi:type=\"xsd:string\"/>\n                <automaticallyConvert xsi:type=\"xsd:boolean\">true</automaticallyConvert>\n                <shouldReceiveDocuments xsi:type=\"xsd:boolean\">false</shouldReceiveDocuments>\n                <jsonSchema xsi:nil=\"true\" xsi:type=\"a:NestedChoice?list\"/>\n                <receiveFolderConfig xsi:type=\"a:Dictionary\">\n                    <asExpr xsi:type=\"xsd:boolean\">false</asExpr>\n                    <saveDocOption xsi:type=\"xsd:int\">0</saveDocOption>\n                    <value xsi:type=\"a:Variant?list\"/>\n                </receiveFolderConfig>\n                <bodyParseType xsi:type=\"xsd:string\">application/json+19.3</bodyParseType>\n                <parameters xsi:type=\"a:NameValue?list\"/>\n                <removeNullOrEmptyJsonFields xsi:type=\"xsd:boolean\">true</removeNullOrEmptyJsonFields>\n                <method xsi:type=\"xsd:string\">GET</method>\n                <headers xsi:type=\"a:NameValue?list\"/>\n                <excludeNullHeaders xsi:type=\"xsd:boolean\">true</excludeNullHeaders>\n                <documentConfig xsi:type=\"xsd:string\"/>\n                <excludeNullParams xsi:type=\"xsd:boolean\">true</excludeNullParams>\n                <featureVersion xsi:type=\"xsd:int\">1</featureVersion>\n                <timeout xsi:type=\"xsd:int\">10</timeout>\n                <body xsi:type=\"xsd:string\"/>\n                <flattenedJsonSchema xsi:nil=\"true\" xsi:type=\"a:Text?list\"/>\n            </a:Dictionary>\n        </configParameters>\n        <isWrite>false</isWrite>\n        <integrationType>system.http</integrationType>\n        <connectedSystemUuid></connectedSystemUuid>\n        <isConnectedSystemConnectionOptionSelected>false</isConnectedSystemConnectionOptionSelected>\n        <integrationOutputs>\n            <a:Dictionary xmlns:xsd=\"http://www.w3.org/2001/XMLSchema\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">\n                <outputs xsi:type=\"a:IntegrationOutput?list\"/>\n            </a:Dictionary>\n        </integrationOutputs>\n        <isRequestResponseLoggingEnabled>false</isRequestResponseLoggingEnabled>")))
        }
        "connectedSystem" => (u.clone(), format!("connectedSystem/{u}.xml"), format!("{HEAD}<connectedSystemHaul {A}>\n    <versionUuid>{v}</versionUuid>\n    <connectedSystem>\n        {head}\n        {VIS}\n        <sharedConfigParameters>\n            <a:Dictionary xmlns:xsd=\"http://www.w3.org/2001/XMLSchema\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">\n                <configurationDescriptor xsi:type=\"xsd:string\"/>\n                <url xsi:type=\"xsd:string\"/>\n                <isInheritedUrlOptionSelected xsi:type=\"xsd:boolean\">false</isInheritedUrlOptionSelected>\n                <baseUrl xsi:type=\"xsd:string\">{}</baseUrl>\n                <authType xsi:type=\"xsd:string\">None</authType>\n                <authDetails xsi:type=\"xsd:string\"/>\n            </a:Dictionary>\n        </sharedConfigParameters>\n        <logoChoice></logoChoice>\n        <integrationType>system.http</integrationType>\n    </connectedSystem>\n    {}\n    {hist}\n</connectedSystemHaul>\n", esc(s.url), content_roles(false))),
        "rulesFolder" | "folder" => (u.clone(), format!("content/{u}.xml"), content(s.kind, String::new())),
        // `url` carries the file's extension
        "document" => (u.clone(), format!("content/{u}.xml"), content(s.kind, String::new()).replace("\n    </document>\n", &format!("\n    </document>\n    <file>file.{}</file>\n", esc(s.url)))),
        "communityKnowledgeCenter" => (u.clone(), format!("content/{u}.xml"), content(s.kind, "\n        <expirationDays>0</expirationDays>".into())),
        "processModelFolder" => (u.clone(), format!("processModelFolder/{u}.xml"), format!("{HEAD}<processModelFolderHaul {A}>\n    <versionUuid>{v}</versionUuid>\n    <processModelFolder>\n        {head}\n    </processModelFolder>\n    {}\n    {hist}\n</processModelFolderHaul>\n", roles(&["ADMIN_OWNER", "EDITOR", "EXPLICIT_NONMEMBER", "VIEWER", "MANAGER", "INITIATOR"]))),
        "group" => (u.clone(), format!("group/{u}.xml"), format!("{HEAD}<groupHaul {A}>\n    <group>\n        <name>{n}</name>\n        <securityMap>SECURITYMAP_TEAM</securityMap>\n        <uuid>{u}</uuid>{}\n        <groupTypeUuid>{}</groupTypeUuid>\n        <description>{d}</description>\n        <delegatedCreation>false</delegatedCreation>\n        <memberPolicy>MEMBERPOLICY_CLOSED</memberPolicy>\n        <viewingPolicy>VIEWINGPOLICY_LOW</viewingPolicy>\n        <attributes/>\n    </group>\n    <members>\n        <users/>\n        <groups/>\n    </members>\n    <admins>\n        <users/>\n        <groups/>\n    </admins>\n    <ruleSet/>\n</groupHaul>\n", if s.parent.is_empty() { String::new() } else { format!("\n        <parentUuid>{}</parentUuid>", esc(s.parent)) }, if s.ty.is_empty() { "SYSTEM_GROUP_TYPE_CUSTOM".to_string() } else { esc(s.ty) })),
        "groupType" => (u.clone(), format!("groupType/{u}.xml"), format!("{HEAD}<groupTypeHaul {A}>\n    <groupType>\n        {head}\n        <attributes/>\n    </groupType>\n</groupTypeHaul>\n")),
        "webApi" => (u.clone(), format!("webApi/{u}.xml"), format!("{HEAD}<webApiHaul {A}>\n    <versionUuid>{v}</versionUuid>\n    <webApi a:uuid=\"{u}\" name=\"{}\">\n        <a:description>{d}</a:description>\n        <a:expression>{}</a:expression>\n        <a:urlAlias>{}</a:urlAlias>\n        <a:httpMethod>{}</a:httpMethod>\n        <a:system>false</a:system>\n        <a:requestBodyType>{}</a:requestBodyType>\n        <a:loggingEnabled>false</a:loggingEnabled>\n    </webApi>\n    {}\n    {hist}\n</webApiHaul>\n", esc_attr(s.name), esc(s.expression), esc(s.url), esc(s.method), if s.method == "GET" { "NONE" } else { "TEXT" }, roles(&["web_api_administrator", "web_api_viewer"]))),
        "translationSet" => (u.clone(), format!("translationSet/{u}.xml"), format!("{HEAD}<translationSetHaul {A}><translationSet>{head}<defaultLocale>en_US</defaultLocale><locales><locale>en_US</locale></locales><translationStrings/></translationSet>{}{hist}</translationSetHaul>", content_roles(false))),
        // A report shows an interface on its own page, found under Reports
        "report" => (u.clone(), format!("tempoReport/{u}.xml"), format!("{HEAD}<tempoReportHaul {A}>\n    <tempoReport name=\"{}\" a:uuid=\"{u}\">\n        <a:description>{d}</a:description>\n        <a:uiExpr>{}</a:uiExpr>\n        <a:urlStub>{}</a:urlStub>\n    </tempoReport>\n    {}\n</tempoReportHaul>\n",
            esc_attr(s.name), esc(if s.expression.is_empty() { "a!sectionLayout(label: \"Report\", contents: {a!richTextDisplayField(value: \"Add charts and grids here\")})" } else { s.expression }), &id().replace('-', "")[..8], roles(&["report_administrator", "report_editor", "report_viewer"]))),
        "site" => (u.clone(), format!("site/{u}.xml"), format!("{HEAD}<siteHaul {A} xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">\n    <versionUuid>{v}</versionUuid>\n    <site a:uuid=\"{u}\" name=\"{}\">\n        <description>{d}</description>\n        <urlStub>{}</urlStub>\n        <visibility>268435456</visibility>\n        <headerBackgroundColorExpr/>\n        <selectedTabBackgroundColorExpr/>\n        <accentColorExpr/>\n        <faviconRef a:uuid=\"SYSTEM_CONTENT_SITES_DEFAULT_FAVICON\" xsi:type=\"a:CollaborationDocument\"/>\n        <logoRef a:uuid=\"SYSTEM_CONTENT_SITES_DEFAULT_LOGO\" xsi:type=\"a:CollaborationDocument\"/>\n        <showName>true</showName>\n        <tempoLinkVisibility>HIDDEN</tempoLinkVisibility>\n        <showRecordNews>false</showRecordNews>\n        <tasksInSitesVisibility>HIDDEN</tasksInSitesVisibility>\n        <buttonShape>SQUARED</buttonShape>\n        <navigationBarStyle>STYLE1</navigationBarStyle>\n        <inputShape>SQUARED</inputShape>\n        <isSystem>false</isSystem>\n        <displayName>{n}</displayName>\n        <isStaticDisplayName>true</isStaticDisplayName>\n        <nameExprIsEvaluable>true</nameExprIsEvaluable>\n        <primaryNavLayoutType>TOPBAR</primaryNavLayoutType>\n        <buttonLabelCase>SENTENCE_CASE</buttonLabelCase>\n        <dialogShape>SQUARED</dialogShape>\n    </site>\n    {}\n    {hist}\n</siteHaul>\n", esc_attr(s.name), esc(s.url), roles(&["site_administrator", "site_viewer"]))),
        "application" => (u.clone(), format!("application/{u}.xml"), format!("{HEAD}<applicationHaul {A}>\n    <versionUuid>{v}</versionUuid>\n    <application>\n        <name>{n}</name>\n        <uuid>{u}</uuid>\n        <description>{d}</description>\n        <parentUuid>SYSTEM_APPLICATIONS_ROOT</parentUuid>\n        {VIS}\n        <urlIdentifier>{}</urlIdentifier>\n        <published>true</published>\n        <public>false</public>\n        <associatedObjects>\n            <globalIdMap/>\n        </associatedObjects>\n        <applicationNavigation/>\n        <applicationActions/>\n        <associatedApplications/>\n        <prefix>{}</prefix>\n    </application>\n    <roleMap>\n        {}\n    </roleMap>\n    {hist}\n</applicationHaul>\n", &u[..6], esc(s.url), content_roles(false).replace("roleMap", "contentRoleMap"))),
        k => bail!("Creating a {k} isn't supported yet"),
    })
}

/// Folder name used for an object kind in the application's object list.
pub fn member_type(kind: &str) -> &str {
    match kind { "rule" | "interface" | "constant" | "decision" | "integration" | "rulesFolder" | "folder" | "document" | "report_content" | "communityKnowledgeCenter" => "content", "report" => "tempoReport", k => k }
}
/// Rewrites the application's list of member objects.
pub fn set_members(app: &crate::Object, members: &[(String, String)]) -> Result<String> {
    let d = crate::xml::doc(&app.xml)?;
    use crate::xml::NodeX;
    let Some(m) = d.root_element().path(&["application", "associatedObjects", "globalIdMap"]) else { bail!("This application has no object list") };
    let mut by: std::collections::BTreeMap<&str, Vec<&str>> = Default::default();
    for (k, u) in members { by.entry(member_type(k)).or_default().push(u) }
    let body = by.iter().map(|(k, us)| format!("\n                <item>\n                    <type>{k}</type>\n                    <uuids>{}\n                    </uuids>\n                </item>", us.iter().map(|u| format!("\n                        <uuid>{}</uuid>", esc(u))).collect::<String>())).collect::<String>();
    let mut e = crate::xml::Edits::new(&app.xml);
    e.content(m, format!("{body}\n            "));
    Ok(e.done())
}

/// Writes a data type (an XSD, as Appian exports them) from its fields.
/// Each field has a name, a type (a simple type such as Text, or another data type as {namespace}Name), and may be a list or the key.
pub fn datatype(ns: &str, name: &str, description: &str, fields: &serde_json::Value, table: Option<&str>) -> Result<String> {
    let ident = |s: &str| s.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && s.len() <= 100;
    if !ident(name) { bail!("Names of data types can have up to 100 letters (A-Z, a-z), numbers and _. Start with a letter or _") }
    let fields = fields.as_array().map(|a| a.as_slice()).unwrap_or_default();
    if fields.is_empty() { bail!("A data type needs at least one field") }
    if fields.len() > 500 { bail!("A data type can have at most 500 fields") }
    if fields.iter().filter(|f| f["key"] == true).count() > 1 { bail!("Only one field can be the key") }
    let mut seen = std::collections::HashSet::new();
    let (mut spaces, mut includes, mut body) = (vec![], vec![], String::new());
    for f in fields {
        let n = f["name"].as_str().unwrap_or("").trim();
        if !ident(n) { bail!("Use up to 100 letters, numbers and _ for the field name {n:?}. Start with a letter or _") }
        if !seen.insert(n.to_lowercase()) { bail!("Two fields are named {n}") }
        let list = f["list"] == true;
        let key = f["key"] == true;
        let t = norm(f["type"].as_str().unwrap_or("Text").trim_end_matches("?list"));
        let t = t.as_str();
        let ty = match t {
            "Text" => "xsd:string".to_string(), "Integer" => "xsd:int".into(), "Decimal" => "xsd:double".into(), "Boolean" => "xsd:boolean".into(),
            "Date" => "xsd:date".into(), "DateTime" => "xsd:dateTime".into(), "Time" => "xsd:time".into(),
            "User" => "a:User".into(), "Group" => "a:Group".into(), "Document" => "a:CollaborationDocument".into(),
            t => {
                let Some((tns, tn)) = t.strip_prefix('{').and_then(|r| r.split_once('}')) else { bail!("Unknown type {t} for the field {n}. Choose a type such as Text or Integer") };
                if !ident(tn) || tns.is_empty() || tns.contains(['"', '<', '>', '&']) { bail!("Unknown type {t} for the field {n}. Choose a type such as Text or Integer") }
                if tns.contains("recordtype") { bail!("{n}: data types can't hold record types. Use a data type, or the record's key") }
                if tns == ns {
                    if tn == name && !list { bail!("{n} can't hold a {name} inside a {name}; make it a list") }
                    let loc = format!("%7B{}%7D{tn}.xsd", enc(ns));
                    if tn != name && !includes.contains(&loc) { includes.push(loc) }
                    format!("tns:{tn}")
                } else {
                    let i = spaces.iter().position(|s| s == tns).unwrap_or_else(|| { spaces.push(tns.to_string()); spaces.len() - 1 });
                    format!("n{i}:{tn}")
                }
            }
        };
        if key && (list || !matches!(t, "Integer" | "Text")) { bail!("The key must be a single Integer or Text field") }
        // Keeps the column an imported data type was mapped to
        let col = f["column"].as_str().filter(|c| ident(c)).map(|c| format!("name=\"{c}\""));
        let column = |len: bool| { let a: Vec<String> = col.iter().cloned().chain(len.then(|| "length=255".to_string())).collect(); if a.is_empty() { String::new() } else { format!("@Column({})", a.join(", ")) } };
        let jpa = if key { if t == "Integer" { format!("@Id @GeneratedValue {}", column(false)) } else { format!("@Id {}", column(true)) } } else { column(t == "Text" && !list) };
        let jpa = jpa.trim();
        let occurs = if list { " maxOccurs=\"unbounded\" minOccurs=\"0\"" } else { " nillable=\"true\"" };
        let note = if jpa.is_empty() { "/>".to_string() } else { format!(">\n        <xsd:annotation>\n          <xsd:appinfo source=\"appian.jpa\">{jpa}</xsd:appinfo>\n        </xsd:annotation>\n      </xsd:element>") };
        body.push_str(&format!("\n      <xsd:element{occurs} name=\"{n}\" type=\"{ty}\"{note}"));
    }
    let xmlns: String = spaces.iter().enumerate().map(|(i, s)| format!(" xmlns:n{i}=\"{}\"", esc_attr(s))).collect();
    let imports: String = spaces.iter().map(|s| format!("\n  <xsd:import namespace=\"{}\"/>", esc_attr(s))).collect();
    let incl: String = includes.iter().map(|l| format!("\n  <xsd:include schemaLocation=\"{l}\"/>")).collect();
    let table = table.filter(|t| ident(t)).map_or(String::new(), |t| format!("\n      <xsd:appinfo source=\"appian.jpa\">@Table(name=\"{t}\")</xsd:appinfo>"));
    let doc = if description.is_empty() { String::new() } else { format!("\n      <xsd:documentation><![CDATA[{}]]></xsd:documentation>", description.replace("]]>", "]] >")) };
    Ok(format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<xsd:schema targetNamespace=\"{ns}\"\n  xmlns:a=\"http://www.appian.com/ae/types/2009\"\n  xmlns:tns=\"{ns}\" xmlns:xsd=\"http://www.w3.org/2001/XMLSchema\"{xmlns}>{imports}{incl}\n  <xsd:complexType name=\"{name}\">\n    <xsd:annotation>{doc}\n      <xsd:appinfo source=\"http://www.appian.com/ae/types/2009\">\n        <ns2:Metadata xmlns:ns2=\"http://www.appian.com/ae/types/2009\">\n          <ns2:versionUuid>{}</ns2:versionUuid>\n        </ns2:Metadata>\n      </xsd:appinfo>{table}\n    </xsd:annotation>\n    <xsd:sequence>{body}\n    </xsd:sequence>\n  </xsd:complexType>\n</xsd:schema>\n", id(), ns = esc_attr(ns)))
}
/// Field types as the reader gives them ({namespace}name) become the names Designer uses.
pub(crate) fn norm(t: &str) -> String {
    match t.strip_prefix("{http://www.w3.org/2001/XMLSchema}").or_else(|| t.strip_prefix("{http://www.appian.com/ae/types/2009}")) {
        Some("string") => "Text".into(), Some("int" | "long" | "integer" | "short") => "Integer".into(), Some("double" | "decimal" | "float") => "Decimal".into(),
        Some("boolean") => "Boolean".into(), Some("date") => "Date".into(), Some("dateTime") => "DateTime".into(), Some("time") => "Time".into(),
        Some("User") => "User".into(), Some("Group") => "Group".into(), Some("CollaborationDocument") => "Document".into(), _ => t.into(),
    }
}
/// The package path of a data type.
/// A data store: entities, each a name and the data type stored in its table. Entities keep their UUIDs,
/// because constants and expressions point at them. New ones get one.
pub fn data_store(uuid: &str, name: &str, description: &str, entities: &serde_json::Value) -> Result<String> {
    let mut seen = std::collections::HashSet::new();
    let mut body = String::new();
    for e in entities.as_array().into_iter().flatten() {
        let n = e["name"].as_str().unwrap_or("").trim();
        if n.is_empty() || n.len() > 60 || !n.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) || !n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') { anyhow::bail!("An entity name must start with a letter and have only letters, numbers and _ (up to 60)") }
        if !seen.insert(n.to_lowercase()) { anyhow::bail!("Two entities are named {n}") }
        let ty = e["type"].as_str().unwrap_or("").trim();
        if !ty.starts_with('{') || !ty.contains('}') { anyhow::bail!("Choose the data type {n} stores") }
        let u = e["uuid"].as_str().map(str::trim).filter(|u| !u.is_empty()).map(String::from).unwrap_or_else(id);
        body.push_str(&format!("\n            <entity>\n                <uuid>{}</uuid>\n                <name>{}</name>\n                <type>{}</type>\n            </entity>", esc(&u), esc(n), esc(ty)));
    }
    let ents = if body.is_empty() { "<entities/>".to_string() } else { format!("<entities>{body}\n        </entities>") };
    Ok(format!("{HEAD}<dataStoreHaul {A}>\n    <dataStore>\n        <uuid>{}</uuid>\n        <name>{}</name>\n        <description>{}</description>\n        <dataSourceKey>jdbc/Papillon</dataSourceKey>\n        <adaptingExplicitSqlNames>false</adaptingExplicitSqlNames>\n        {ents}\n    </dataStore>\n    <isPublished>true</isPublished>\n    {}\n</dataStoreHaul>\n",
        esc(uuid), esc(name), esc(description), roles(&["administrators", "authors", "denyAdministrators", "denyAuthors", "denyReaders", "readers"])))
}
/// A feed processes post news to.
pub fn feed(name: &str, description: &str, catalog: bool) -> (String, String, String) {
    let (u, v) = (id(), id());
    (u.clone(), format!("tempoFeed/{u}.xml"), format!("{HEAD}<tempoFeedHaul {A}>\n    <versionUuid>{v}</versionUuid>\n    <tempoFeed>\n        <uuid>{u}</uuid>\n        <name>{}</name>\n        <description>{}</description>\n        <showInCatalog>{catalog}</showInCatalog>\n        <systemFeed>false</systemFeed>\n    </tempoFeed>\n    {}\n    <history>\n        <historyInfo versionUuid=\"{v}\"/>\n    </history>\n</tempoFeedHaul>\n", esc(name), esc(description), roles(&["administrator", "viewer"])))
}
/// A portal: public pages that run as one service account. `p` holds urlStub, serviceAccount, published and pages.
pub fn portal(uuid: &str, name: &str, description: &str, p: &serde_json::Value) -> Result<String> {
    let slug = |s: &str| !s.is_empty() && s.len() <= 60 && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    let url = p["urlStub"].as_str().unwrap_or("").trim();
    if !slug(url) { anyhow::bail!("Use up to 60 lower-case letters, numbers and hyphens for the portal's web address") }
    let mut seen = std::collections::HashSet::new();
    let mut pages = String::new();
    for x in p["pages"].as_array().into_iter().flatten() {
        let (n, u, t) = (x["name"].as_str().unwrap_or("").trim(), x["url"].as_str().unwrap_or("").trim(), x["target"].as_str().unwrap_or("").trim());
        if n.is_empty() { anyhow::bail!("Each page needs a name") }
        if !slug(u) { anyhow::bail!("The address of {n} has only lower-case letters, numbers and -") }
        if !seen.insert(u.to_string()) { anyhow::bail!("Two pages have the address {u}") }
        if t.is_empty() { anyhow::bail!("Choose the interface {n} shows") }
        let mut options = String::new();
        for key in ["hidden", "fullWidth"] {
            if x[key] == true { options.push_str(&format!("\n                <a:{key}>true</a:{key}>")); }
        }
        let mut names = std::collections::HashSet::new();
        for v in x["parameters"].as_array().into_iter().flatten() {
            let name = v.as_str().unwrap_or("");
            if name.is_empty() || !names.insert(name.to_lowercase()) { bail!("Choose each URL parameter once on {n}") }
            options.push_str(&format!("\n                <a:parameter>{}</a:parameter>", esc(name)));
        }
        pages.push_str(&format!("\n            <a:page>\n                <a:name>{}</a:name>\n                <a:url>{}</a:url>\n                <a:interface a:uuid=\"{}\"/>{options}\n            </a:page>", esc(n), esc(u), esc_attr(t)));
    }
    let pages = if pages.is_empty() { "<a:pages/>".to_string() } else { format!("<a:pages>{pages}\n        </a:pages>") };
    let mut look = String::new();
    if p["uploads"] == true { look.push_str("\n        <a:uploads>true</a:uploads>"); }
    let site = p["captchaSite"].as_str().unwrap_or("").trim();
    if !site.is_empty() {
        if site.len() > 128 || !site.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') { bail!("Check the hCaptcha site key") }
        look.push_str(&format!("\n        <a:captchaSite>{site}</a:captchaSite>"));
    }
    for key in ["accentColor", "headerBackgroundColor", "backgroundColor", "logoUrl", "cssProfile"] {
        let value = p[key].as_str().unwrap_or("").trim();
        if value.is_empty() { continue }
        if key == "cssProfile" {
            if value.len() > 64 || value.chars().any(char::is_control) { bail!("Use a short CSS profile name") }
        } else if key == "logoUrl" {
            if !value.starts_with("https://") { bail!("Use an HTTPS address for the portal logo") }
        } else if !(value.len() == 7 && value.starts_with('#') && value[1..].bytes().all(|b| b.is_ascii_hexdigit())) {
            bail!("Use six-digit colours such as #46708C")
        }
        look.push_str(&format!("\n        <a:{key}>{}</a:{key}>", esc(value)));
    }
    Ok(format!("{HEAD}<portalHaul {A}>\n    <portal a:uuid=\"{}\" name=\"{}\">\n        <a:description>{}</a:description>\n        <a:urlStub>{}</a:urlStub>\n        <a:serviceAccount>{}</a:serviceAccount>\n        <a:published>{}</a:published>{look}\n        {pages}\n    </portal>\n    {}\n</portalHaul>\n",
        esc_attr(uuid), esc_attr(name), esc(description), esc(url), esc(p["serviceAccount"].as_str().unwrap_or("").trim()), p["published"] == true, roles(&["portal_administrator", "portal_editor", "portal_viewer"])))
}

#[test]
fn portals_round_trip() {
    let p = serde_json::json!({ "urlStub": "apply", "serviceAccount": "svc", "published": true, "pages": [{ "name": "Apply & go", "url": "form", "target": "i-1" }] });
    let x = portal("p-1", "Jobs", "For applicants", &p).unwrap();
    let o = crate::parse_object("portal/p-1.xml", &x).unwrap();
    assert_eq!((o.kind.as_str(), o.data["urlStub"].as_str(), o.data["serviceAccount"].as_str(), &o.data["published"]), ("portal", Some("apply"), Some("svc"), &serde_json::json!(true)));
    assert_eq!(o.data["pages"][0], serde_json::json!({ "name": "Apply & go", "url": "form", "target": "i-1" }));
    let mut multi = p.clone();
    multi["pages"].as_array_mut().unwrap().push(serde_json::json!({"name":"Details", "url":"details", "target":"i-2", "parameters":["topic", "id"], "hidden":true, "fullWidth":true}));
    multi["accentColor"] = serde_json::json!("#123456");
    let xml = portal("p-1", "Jobs", "", &multi).unwrap();
    let data = crate::parse_object("portal/p-1.xml", &xml).unwrap().data;
    assert_eq!(data["pages"], multi["pages"]);
    assert_eq!(data["accentColor"], "#123456");
    assert!(portal("p", "J", "", &serde_json::json!({ "urlStub": "Bad Url" })).is_err());
    assert!(portal("p", "J", "", &serde_json::json!({ "urlStub": "ok", "pages": [{ "name": "A", "url": "a", "target": "x" }, { "name": "B", "url": "a", "target": "y" }] })).is_err());
}

/// New reports default to open tasks.
/// Columns are `{ id, name, expr }`; they're read back as c0, c1 and so on by their id.
pub fn report_data(cols: &serde_json::Value, open: bool) -> Result<String> {
    report_settings(cols, open, false, &serde_json::json!([]), &serde_json::Value::Null)
}

pub fn report_settings(cols: &serde_json::Value, open: bool, processes: bool, filters: &serde_json::Value, dates: &serde_json::Value) -> Result<String> {
    let mut seen = std::collections::HashSet::new();
    let mut body = String::new();
    for c in cols.as_array().into_iter().flatten() {
        let id = c["id"].as_i64().unwrap_or(-1);
        if id < 0 || !seen.insert(id) { bail!("Each column needs its own number") }
        let (n, e) = (c["name"].as_str().unwrap_or("").trim(), c["expr"].as_str().unwrap_or("").trim());
        if n.is_empty() { bail!("Each column needs a name") }
        if e.is_empty() { bail!("Column {n} needs an expression") }
        body.push_str(&format!("\n                    <column><drillPath><enabled>false</enabled></drillPath><expression>={}</expression><formatToken>string</formatToken><group>false</group><lastFormatToken>string</lastFormatToken><localId>{id}</localId><name>{}</name><show>{}</show></column>", esc(e), esc(n), c["show"] != false));
    }
    if body.is_empty() { bail!("A report needs a column") }
    let mut options = String::new();
    if processes { options.push_str("<papillonProcesses>true</papillonProcesses>") }
    let mut bounds = String::new();
    for (from, to) in [("startedFrom", "startedTo"), ("completedFrom", "completedTo")] {
        let mut lower = None;
        for key in [from, to] {
            let Some(s) = dates[key].as_str().filter(|s| !s.is_empty()) else { continue };
            let date = s.parse::<chrono::NaiveDate>().map_err(|_| anyhow::anyhow!("Use YYYY-MM-DD for {key}"))?;
            if lower.is_some_and(|d| date < d) { bail!("The end of a date range must be on or after its start") }
            if open && key.starts_with("completed") { bail!("Include closed rows to filter by completion date") }
            lower = Some(date);
            bounds.push_str(&format!("<{key}>{date}</{key}>"));
        }
    }
    if !bounds.is_empty() { options.push_str(&format!("<papillonDates>{bounds}</papillonDates>")); }
    for f in filters.as_array().ok_or_else(|| anyhow::anyhow!("Expected report filters"))? {
        let field = f["field"].as_str().unwrap_or("");
        let op = f["operator"].as_str().unwrap_or("");
        let value = f["value"].as_str().unwrap_or("");
        if !seen.iter().any(|id| field == format!("c{id}")) { bail!("Choose a report column for each filter") }
        if !matches!(op, "=" | "<>" | ">" | ">=" | "<" | "<=" | "includes" | "starts with" | "is null" | "not null") { bail!("Choose a filter operator") }
        options.push_str(&format!("<papillonFilter><field>{field}</field><operator>{}</operator><value>{}</value></papillonFilter>", esc(op), esc(value)));
    }
    Ok(format!("<reportData>\n            <metadata>{options}\n                <baseFilters><runningFilter><apply>{open}</apply></runningFilter></baseFilters>\n                <batchSize>25</batchSize>\n                <columns>{body}\n                </columns>\n                <contextType>0</contextType><quickFilters/><recursive>false</recursive><sortColumnLocalId>0</sortColumnLocalId><sortOrder>1</sortOrder><startIndex>0</startIndex><type>2</type>\n            </metadata>\n            <display><displayType>0</displayType></display>\n        </reportData>"))
}

#[test]
fn process_reports_round_trip() {
    let (u, p, x) = object(&Spec { kind: "processReport", name: "My Tasks", description: "", parent: "", expression: "", ty: "", values: &[], params: &[], url: "", method: "" }).unwrap();
    let o = crate::parse_object(&p, &x).unwrap();
    assert_eq!((o.uuid.as_str(), o.kind.as_str(), o.data["columns"][1]["expr"].as_str(), &o.data["openOnly"]), (u.as_str(), "processReport", Some("pp!name"), &serde_json::json!(true)));
    assert!(report_data(&serde_json::json!([{ "id": 0, "name": "A", "expr": "1" }, { "id": 0, "name": "B", "expr": "2" }]), true).is_err());
}

pub fn data_store_path(uuid: &str) -> String { format!("dataStore/{uuid}.xml") }

#[test]
fn data_stores_round_trip() {
    let x = data_store("_a-1", "EQ DS", "Orders & more", &serde_json::json!([{ "name": "orders", "type": "{urn:com:appian:types:EQ}EQ_Order" }, { "uuid": "keep-me", "name": "lines", "type": "{urn:com:appian:types:EQ}EQ_Line" }])).unwrap();
    let o = crate::parse_object(&data_store_path("_a-1"), &x).unwrap();
    assert_eq!((o.kind.as_str(), o.name.as_str(), o.description.as_str()), ("dataStore", "EQ DS", "Orders & more"));
    assert_eq!(o.data["entities"][1]["uuid"], "keep-me");
    assert_eq!(o.data["entities"][0]["type"], "{urn:com:appian:types:EQ}EQ_Order");
    assert!(data_store("_a-1", "X", "", &serde_json::json!([{ "name": "a", "type": "{u}T" }, { "name": "A", "type": "{u}T" }])).is_err());
    assert!(data_store("_a-1", "X", "", &serde_json::json!([{ "name": "1a", "type": "{u}T" }])).is_err());
}

pub fn datatype_path(ns: &str, name: &str) -> String { format!("datatype/%7B{}%7D{name}.xsd", enc(ns)) }
fn enc(s: &str) -> String { s.chars().map(|c| match c { 'A'..='Z' | 'a'..='z' | '0'..='9' | '-' | '_' | '.' => c.to_string(), c => c.to_string().bytes().map(|b| format!("%{b:02X}")).collect() }).collect() }

#[test]
fn datatypes_round_trip() {
    let f = serde_json::json!([{ "name": "id", "type": "Integer", "key": true }, { "name": "title", "type": "Text" }, { "name": "tags", "type": "Text", "list": true },
        { "name": "lines", "type": "{urn:com:appian:types:EQ}EQ_Line", "list": true }, { "name": "owner", "type": "User" }, { "name": "other", "type": "{urn:x}Thing" }]);
    let x = datatype("urn:com:appian:types:EQ", "EQ_Order", "An order & more", &f, Some("eq_order")).unwrap();
    let o = crate::parse_object(&datatype_path("urn:com:appian:types:EQ", "EQ_Order"), &x).unwrap();
    assert_eq!(o.uuid, "{urn:com:appian:types:EQ}EQ_Order");
    assert_eq!(o.description, "An order & more");
    let fs = o.data["fields"].as_array().unwrap();
    assert_eq!(fs.len(), 6);
    assert_eq!(fs[0]["key"], true); assert_eq!(fs[0]["generated"], true);
    assert_eq!(fs[1]["type"], "{http://www.w3.org/2001/XMLSchema}string");
    assert_eq!(fs[2]["list"], true);
    assert_eq!(fs[3]["type"], "{urn:com:appian:types:EQ}EQ_Line");
    assert_eq!(fs[4]["type"], "{http://www.appian.com/ae/types/2009}User");
    assert_eq!(fs[5]["type"], "{urn:x}Thing");
    assert_eq!(o.data["table"], "eq_order");
    // What the reader gives can be written back unchanged
    let again = datatype("urn:com:appian:types:EQ", "EQ_Order", &o.description, &o.data["fields"], o.data["table"].as_str()).unwrap();
    assert_eq!(crate::parse_object("x.xsd", &again).unwrap().data, o.data);
    for bad in [serde_json::json!([]), serde_json::json!([{ "name": "a b" }]), serde_json::json!([{ "name": "a" }, { "name": "A" }]), serde_json::json!([{ "name": "me", "type": "{urn:com:appian:types:EQ}EQ_Order" }])] {
        assert!(datatype("urn:com:appian:types:EQ", "EQ_Order", "", &bad, None).is_err(), "{bad}");
    }
}
