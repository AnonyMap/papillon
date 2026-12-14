//! XML for objects created in Papillon Studio, written in the package format.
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
    let content = |tag: &str, body: String| format!("{HEAD}<contentHaul {A}>\n    <versionUuid>{v}</versionUuid>\n    <{tag}>\n        {head}\n        {parent}\n        {VIS}{body}\n    </{tag}>\n    {}\n    {hist}\n</contentHaul>\n", content_roles(tag != "rulesFolder" || s.parent != "SYSTEM_RULES_ROOT"));
    Ok(match s.kind {
        "rule" | "interface" => {
            let p = s.params.iter().map(|p| format!("\n        {}", param_xml(p))).collect::<String>();
            let (ed, custom) = if s.kind == "interface" { ("interface", "\n        <isCustom>false</isCustom>") } else { ("legacy", "") };
            (u.clone(), format!("content/{u}.xml"), content(s.kind, format!("\n        <definition>{}</definition>{p}\n        <preferredEditor>{ed}</preferredEditor>\n        <offlineEnabled>false</offlineEnabled>{custom}", esc(s.expression))))
        }
        "constant" => {
            let (ns, t) = split_type(s.ty);
            let val = if t.ends_with("?list") { s.values.iter().map(|x| format!("<el>{}</el>", esc(x))).collect() } else { esc(s.values.first().map_or("", |x| x)) };
            let one = s.values.first().map_or("", |x| x);
            let val = if matches!(t.as_str(), "Document" | "Folder" | "Group" | "ProcessModel" | "RecordType" | "DataStoreEntity") { format!("<value a:uuid=\"{}\"/>", esc_attr(one)) } else { format!("<value>{val}</value>") };
            (u.clone(), format!("content/{u}.xml"), content("constant", format!("\n        <typedValue>\n            <type>\n                <name>{}</name>\n                <namespace>{}</namespace>\n            </type>\n            {val}\n        </typedValue>\n        <isEnvironmentSpecific>false</isEnvironmentSpecific>", esc(&t), esc(&ns))))
        }
        "rulesFolder" | "folder" => (u.clone(), format!("content/{u}.xml"), content(s.kind, String::new())),
        "group" => (u.clone(), format!("group/{u}.xml"), format!("{HEAD}<groupHaul {A}>\n    <group>\n        <name>{n}</name>\n        <securityMap>SECURITYMAP_TEAM</securityMap>\n        <uuid>{u}</uuid>\n        <groupTypeUuid>SYSTEM_GROUP_TYPE_CUSTOM</groupTypeUuid>\n        <description>{d}</description>\n        <delegatedCreation>false</delegatedCreation>\n        <memberPolicy>MEMBERPOLICY_CLOSED</memberPolicy>\n        <viewingPolicy>VIEWINGPOLICY_LOW</viewingPolicy>\n        <attributes/>\n    </group>\n    <members>\n        <users/>\n        <groups/>\n    </members>\n    <admins>\n        <users/>\n        <groups/>\n    </admins>\n    <ruleSet/>\n</groupHaul>\n")),
        "webApi" => (u.clone(), format!("webApi/{u}.xml"), format!("{HEAD}<webApiHaul {A}>\n    <versionUuid>{v}</versionUuid>\n    <webApi a:uuid=\"{u}\" name=\"{}\">\n        <a:description>{d}</a:description>\n        <a:expression>{}</a:expression>\n        <a:urlAlias>{}</a:urlAlias>\n        <a:httpMethod>{}</a:httpMethod>\n        <a:system>false</a:system>\n        <a:requestBodyType>{}</a:requestBodyType>\n        <a:loggingEnabled>false</a:loggingEnabled>\n    </webApi>\n    {}\n    {hist}\n</webApiHaul>\n", esc_attr(s.name), esc(s.expression), esc(s.url), esc(s.method), if s.method == "GET" { "NONE" } else { "TEXT" }, roles(&["web_api_administrator", "web_api_viewer"]))),
        "site" => (u.clone(), format!("site/{u}.xml"), format!("{HEAD}<siteHaul {A} xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">\n    <versionUuid>{v}</versionUuid>\n    <site a:uuid=\"{u}\" name=\"{}\">\n        <description>{d}</description>\n        <urlStub>{}</urlStub>\n        <visibility>268435456</visibility>\n        <showName>true</showName>\n        <tempoLinkVisibility>HIDDEN</tempoLinkVisibility>\n        <showRecordNews>false</showRecordNews>\n        <tasksInSitesVisibility>HIDDEN</tasksInSitesVisibility>\n        <buttonShape>SQUARED</buttonShape>\n        <inputShape>SQUARED</inputShape>\n        <isSystem>false</isSystem>\n        <displayName>{n}</displayName>\n        <isStaticDisplayName>true</isStaticDisplayName>\n        <primaryNavLayoutType>TOPBAR</primaryNavLayoutType>\n    </site>\n    {}\n    {hist}\n</siteHaul>\n", esc_attr(s.name), esc(s.url), roles(&["site_administrator", "site_viewer"]))),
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
