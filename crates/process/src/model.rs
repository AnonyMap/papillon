use anyhow::{bail, Context, Result};
use papillon_expr::Value;
use papillon_package::object::{localized, scalar, split_type, Cleanup};
use papillon_package::xml::{doc, esc, esc_attr, Edits, NodeX};
use roxmltree::Node as X;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Model { pub cleanup: Option<Cleanup>, pub alerts: Vec<Assignee>, pub uuid: String, pub name: String, pub description: String, pub process_name: String, pub pvs: Vec<Pv>, pub nodes: Vec<Node>, pub start_form: Option<Form>, pub lanes: Vec<Lane>,
    /// Appian's code, or nothing for normal
    pub priority: Option<i64> }
/// A swim lane: a band across the model, top to bottom in order. With `assign` on, tasks in it go to its assignees.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Lane { pub label: String, pub size: i64, pub color: String, pub assign: bool, pub assignees: Vec<Assignee> }
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Pv { pub name: String, #[serde(rename = "type")] pub ty: String, pub parameter: bool, pub required: bool, pub hidden: bool, pub value: serde_json::Value }
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Form { pub expression: String, pub interface: Option<String>, pub inputs: Vec<(String, String)> }
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Param { pub name: String, #[serde(rename = "type")] pub ty: String, pub expr: String, pub value: serde_json::Value, pub save_to: String, pub custom: bool }
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Output { pub target: String, pub expr: String }
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Conn { pub to: i64, pub label: String, pub chained: bool }
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Rule { pub expr: String, pub to: i64 }
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
#[derive(PartialEq)]
pub struct Assignee { pub kind: String, pub value: String }
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Repeat { pub amounts: Vec<(String, String)>, pub end: String, pub value: String }
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Timer { pub amounts: Vec<(String, String)>, pub to: Option<i64>, pub absolute: String }
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Sub { pub model: String, pub asynchronous: bool, pub inputs: Vec<Output>, pub outputs: Vec<Output> }
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Multi { pub kind: i64, pub expr: String, pub sequential: bool,
    /// When the process moves on: empty once every instance is done, `each` after every one, `first`, or `count` of them.
    pub after: String, pub count: String }
/// When a task is due. `amount` is a number or expression in `unit`s (minutes, hours or days) after the task starts,
/// or `absolute` is an expression giving the date and time.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Deadline { pub amount: String, pub unit: String, pub absolute: String }
/// Something that happens to a task left too long: it stays open, but is reassigned or people are emailed, or both.
/// Appian keeps these in `<escalations>`; no export with one was available, so the format is Papillon's own.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SendMessage { pub process_model: String, pub correlation: String, pub body: String }
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Escalation {
    #[serde(skip_serializing_if = "Option::is_none")] pub send: Option<SendMessage>,
    pub amounts: Vec<(String, String)>, pub reassign: Vec<Assignee>, pub email: Vec<Assignee>, pub message: String,
    /// `raise` or `lower` by one level, or `high`, `normal` or `low`
    pub priority: String }

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Join { #[default] Each, All, First }
impl Join {
    fn xml(self) -> &'static str {
        match self { Join::Each => "each", Join::All => "all", Join::First => "first" }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Node {
    pub join: Join,
    pub id: i64, pub uuid: String,
    /// Package id of the node type, e.g. `internal.17` for a user input task.
    pub kind: String,
    pub name: String, pub x: i64, pub y: i64,
    pub params: Vec<Param>, pub outputs: Vec<Output>, pub to: Vec<Conn>,
    pub rules: Vec<Rule>, pub default_to: Option<i64>,
    /// Workbench supplies the original bean position for each surviving rule.
    #[serde(skip_serializing)]
    pub rule_sources: Vec<Option<usize>>,
    pub assignees: Vec<Assignee>, pub form: Option<Form>, pub sub: Option<Sub>, pub multi: Option<Multi>,
    pub timers: Vec<Timer>, pub conditions: Vec<String>, pub exceptions: Vec<Timer>, pub terminate: bool,
    /// Email the assignees when the task is created
    #[serde(default = "notify_default")]
    pub notify: bool,
    /// Papillon extension. Missing in older packages, which allow handoffs.
    pub disable_reassignment: bool,
    /// What is still possible then: "pool" for the people it was first given to, "none" for not even a return
    /// to the group, and "" for a return only. Older nodes know the switch above alone and allow less, not more.
    pub handoff: String,
    pub schedule: Option<crate::schedule::Schedule>,
    pub message_start: bool,
    pub message_filter: String,
    pub run_as_designer: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")] pub quick_task: bool,
    /// Which lane the step is in, and whether its own assignees win over the lane's
    pub lane: Option<i64>, pub own_assignees: bool, pub deadline: Option<Deadline>, pub escalations: Vec<Escalation>,
    /// Appian's code for a task's priority. Nothing means use the process priority
    pub priority: Option<i64>,
    /// What happens when the flow comes back while this step is still open: empty starts it another time, `keep` leaves
    /// the open one alone and `replace` ends it and starts afresh.
    pub reentry: String,
    /// Works the form's starting values out again each time the task is opened, not only when it was assigned
    pub refresh: bool,
    /// Whoever finishes this task and goes straight on to the next one can come back to it from there
    pub allows_back: bool,
    #[serde(skip_serializing_if = "Option::is_none")] pub repeat: Option<Repeat>,
    /// An imported step that starts again on a schedule. How Appian writes the end of it is unknown, so it starts once and warns
    #[serde(skip)] pub recurring: bool,
}
pub const NORMAL: i64 = 1;
/// Papillon takes the codes in the order Appian lists the priorities: high, normal, low. New models carry 1.
fn priority(n: X) -> Option<i64> { n.child("priority").and_then(|p| p.attr("id")).and_then(|v| v.parse().ok()).filter(|p| (0..=2).contains(p)) }
pub fn priority_name(p: i64) -> &'static str { match p { 0 => "High", 2 => "Low", _ => "Normal" } }
impl Node {
    /// Any ordinary step can wait before it starts. In events the timer is what they wait for.
    pub fn delays(&self) -> bool { !self.timers.is_empty() && !self.kind.starts_with("core.") && self.kind != "papillon.receive-message" }
}

fn notify_default() -> bool { true }

/// Friendly names for node types, shown in the modeler palette.
pub fn kind_label(k: &str) -> &str {
    match k {
        "internal3.exec_robotic_process2" => "Execute Robotic Process",
        "papillon.receive-message" => "Receive message", "papillon.send-message" => "Send message",
        "core.0" => "Start", "core.1" => "End", "core.2" => "AND gateway", "core.3" => "OR gateway", "core.4" => "XOR gateway", "core.5" => "Complex gateway", "core.7" => "Timer or rule event",
        "internal.16" => "Script task", "internal.17" => "User input task", "internal.38" => "Subprocess",
        "internal3.integration" => "Call integration", "internal.sendemail" | "internal.sendemail2" | "internal3.sendemail3" => "Send email",
        "internal3.write_records_to_source" | "internal3.write_records_to_source_23r3" => "Write records", "internal3.delete_records_from_source" | "internal3.delete_records_from_source_23r4" => "Delete records",
        "appian.system.smart-services.post-custom-event-to-feed-5" => "Post event to feed", "appian.system.smart-services.post-comment-to-feed-2" => "Post comment to feed",
        "appian.system.smart-services.write-to-data-store" => "Write to data store entity", "appian.system.smart-services.delete-from-data-store" => "Delete from data store entities",
        "appian.system.smart-services.start-process-2" => "Start process", "appian.system.smart-services.constant-update" => "Update constant", "appian.system.smart-services.complete-task-2" => "Complete task",
        "papillon.update-user-profile" => "Update user profile",
        "papillon.change-user-groups" => "Change user group memberships",
        "internal2.lockdocument" => "Lock document",
        "internal2.unlockdocument" => "Unlock document",
        "a!cancelProcess" => "Cancel process", "a!moveFolder" => "Move folder",
        "a!editFolderProperties" => "Edit folder properties (rename)",
        "a!exportProcessReportToExcel" => "Export process report to Excel", "a!exportProcessReportToCSV" => "Export process report to CSV",
        "a!writeToMultipleDataStoreEntities" => "Write to multiple data store entities", "a!syncRecords" => "Sync records",
        "a!exportDataStoreEntityToExcel" => "Export data store entity to Excel", "a!exportDataStoreEntityToCSV" => "Export data store entity to CSV",
        "a!reactivateUser" => "Reactivate user", "a!incrementConstant" => "Increment constant", "a!executeStoredProcedureOnSave" => "Execute stored procedure",
        "a!editGroup" => "Edit group", "a!deleteGroup" => "Delete group",
        "a!addAdminsToGroup" => "Add admins to group", "a!removeGroupAdmins" => "Remove group admins",
        "internal2.setgroupattributes" => "Set group attributes",
        "papillon.edit-document-properties" => "Edit document properties",
        "papillon.create-knowledge-center" => "Create knowledge center",
        "papillon.generate-pdf" => "Generate PDF",
        "papillon.generate-docx" => "Generate Word document", "papillon.generate-text" => "Generate text document",
        "internal.19" => "Add group members", "papillon.remove-group-members" => "Remove group members", "internal3.createGroup" => "Create group", "internal2.deletedocument" => "Delete document", "internal2.movedocument" => "Move document", "internal.9" => "Create folder", "internal2.deletefolder" => "Delete folder", "internal2.deactivateuser" => "Deactivate user", "internal.adduser" => "Create user",
        k => k,
    }
}

/// Child outputs may be bare variable names or pv! references.
pub fn output_name(expr: &str) -> &str {
    let name = expr.trim().trim_start_matches('=').trim();
    match name.split_once('!') { Some((prefix, key)) if prefix.eq_ignore_ascii_case("pv") => key, _ => name }
}

pub fn clean(e: &str) -> String { e.trim().trim_start_matches('=').trim().to_string() }

fn params(ac: X, list: &str, custom: bool) -> Vec<Param> {
    ac.child(list).map(|l| l.kids("acp")).unwrap_or_default().iter().map(|p| {
        let v = p.child("value");
        let ty = type_name(v);
        let val = v.map_or(Value::Null, |v| if ty.ends_with("Bean?list") || ty.ends_with("Bean") { Value::Null } else if ty.ends_with("?list") { Value::list(v.children().filter(|c| c.is_element()).map(|e| scalar(&ty, e)).collect()) } else { scalar(&ty, v) });
        Param { name: p.attr("name").unwrap_or_default(), ty, expr: p.txt("expr"), value: val.to_json(), save_to: p.txt("assign-to-pv"), custom }
    }).collect()
}
fn type_name(v: Option<X>) -> String {
    let Some(v) = v else { return String::new() };
    let t = v.attr("type").unwrap_or_default();
    let (p, n) = t.split_once(':').unwrap_or(("", &t));
    v.lookup_namespace_uri(if p.is_empty() { None } else { Some(p) }).map_or(n.to_string(), |u| format!("{{{u}}}{n}"))
}
fn find<'a, 'i>(ac: X<'a, 'i>, name: &str) -> Option<X<'a, 'i>> { ac.child("acps")?.kids("acp").into_iter().find(|a| a.attr("name").as_deref() == Some(name)) }
fn beans<'a, 'i>(p: Option<X<'a, 'i>>) -> Vec<X<'a, 'i>> { p.and_then(|p| p.path(&["value", "acps"])).map(|a| a.kids("acp")).unwrap_or_default() }
fn bean_field<'a, 'i>(b: X<'a, 'i>, name: &str) -> Option<X<'a, 'i>> { b.path(&["value", "acps"])?.kids("acp").into_iter().find(|a| a.attr("name").as_deref() == Some(name)) }

pub fn form_node<'a, 'i>(fm: Option<X<'a, 'i>>) -> Option<X<'a, 'i>> {
    let forms: Vec<_> = fm?.kids("pair").iter().filter_map(|p| p.path(&["form-config", "form"])).collect();
    let has = |f: &&X| !f.path(&["uiExpressionForm", "expression"]).map(|e| e.all_text()).unwrap_or_default().trim().is_empty() || f.child("interfaceInformation").is_some();
    forms.iter().find(|f| f.txt("enabled") == "true" && has(f)).or_else(|| forms.iter().find(has)).copied()
}
fn form(fm: Option<X>) -> Option<Form> {
    let f = form_node(fm)?;
    let i = f.child("interfaceInformation");
    Some(Form { expression: f.child("uiExpressionForm").map(|u| u.txt("expression")).unwrap_or_default(), interface: i.map(|i| i.txt("uuid")).filter(|s| !s.is_empty()), inputs: i.and_then(|i| i.child("ruleInputs")).map(|r| r.kids("ruleInput").iter().map(|x| (x.txt("name"), x.txt("value"))).collect()).unwrap_or_default() })
}
fn assignees_of(x: Option<X>) -> Vec<Assignee> {
    x.map(|a| a.kids("assignee")).unwrap_or_default().iter().map(|a| {
        let v = a.child("value");
        let expr = v.and_then(|v| v.child("ac")).and_then(|ac| find(ac, "expression")).map(|e| e.txt("expr"));
        match expr { Some(e) => Assignee { kind: "expression".into(), value: e }, None => Assignee { kind: if a.txt("type") == "5" { "group" } else { "user" }.into(), value: v.map(|v| v.txt("string")).unwrap_or_default() } }
    }).collect()
}
fn read_interval(i: Option<X>) -> Vec<(String, String)> {
    i.into_iter().flat_map(|x| x.children()).filter(|c| c.is_element()).map(|c| (c.tag_name().name().trim_end_matches("Expr").to_string(), c.all_text())).collect()
}
fn timer(t: X, to: Option<i64>) -> Timer {
    let amounts = read_interval(t.path(&["schedule", "interval"]));
    Timer { amounts, to, absolute: t.child("schedule").map(|s| [s.txt("dateTimeExpr"), s.txt("startDateExpr"), s.txt("dateExpr")].into_iter().find(|x| !x.is_empty()).unwrap_or_default()).unwrap_or_default() }
}

/// Splits `target: expression` at the first colon that isn't inside quotes or brackets.
fn split_output(t: &str) -> Option<Output> {
    use papillon_expr::lexer::{lex, Tok};
    let mut depth = 0;
    let at = lex(t).ok().and_then(|toks| toks.into_iter().find_map(|k| match k.tok {
        Tok::Op("[" | "(" | "{") => { depth += 1; None }
        Tok::Op("]" | ")" | "}") => { depth -= 1; None }
        Tok::Op(":") if depth == 0 => Some(k.start),
        _ => None,
    })).or_else(|| t.find(':'))?;
    Some(Output { target: t[..at].trim().into(), expr: t[at + 1..].trim().into() })
}

fn o_start(ac: Option<X>) -> bool { ac.is_some_and(|a| a.txt("local-id") == "core.0") }
fn node(n: X) -> Node {
    let ac = n.child("ac");
    let int = |s: String| s.trim().parse::<f64>().unwrap_or(0.0) as i64;
    let mut o = Node { id: int(n.txt("guiId")), uuid: n.attr("uuid").unwrap_or_default(), name: localized(n.child("display")), x: int(n.txt("x")), y: int(n.txt("y")), ..Default::default() };
    o.to = n.child("connections").map(|c| c.kids("connection")).unwrap_or_default().iter().map(|c| Conn { to: int(c.txt("to")), label: c.txt("flowLabel"), chained: c.txt("chained") == "true" }).collect();
    if let Some(a) = ac { o.kind = a.txt("local-id"); }
    o.message_start = n.txt("papillonMessageStart") == "true";
    o.message_filter = n.txt("papillonMessageFilter");
    o.terminate = n.path(&["event-producers", "terminate-producer"]).is_some();
    if let Some(p) = n.child("pre-triggers") {
        let scheduled = |t: X| t.path(&["schedule", "papillonRecurrence"]).is_some();
        if let Some(s) = p.kids("timer-trigger").into_iter().find(|t| scheduled(*t)).and_then(|t| t.child("schedule")) {
            if let Some(r) = s.child("papillonRecurrence") {
                o.schedule = Some(crate::schedule::Schedule {
                    at: s.txt("dateTimeExpr"), zone: s.txt("timeZone"), calendar: s.txt("businessCalendar"),
                    repeat: r.txt("unit"), every: r.txt("every").parse().unwrap_or_default(),
                    day: r.txt("day").parse().unwrap_or_default(),
                    days: r.kids("weekday").iter().filter_map(|w| w.all_text().parse().ok()).collect(),
                });
            }
        }
        o.recurring = !o_start(ac) && p.kids("timer-trigger").iter().any(|t| t.child("schedule").and_then(|s| s.attr("isRecurring")).as_deref() == Some("true"));
        o.timers = p.kids("timer-trigger").iter().filter(|t| !scheduled(**t)).map(|t| timer(*t, None)).collect();
        if o.recurring && o.delays() && o.timers.len() == 1 {
            if let Some(r) = p.kids("timer-trigger")[0].path(&["schedule", "papillonRepeat"]) {
                o.repeat = Some(Repeat { amounts: read_interval(r.child("interval")), end: r.txt("end"), value: r.txt("value") });
            }
        }
        o.conditions = p.kids("rule-trigger").iter().flat_map(|t| t.child("rules").map(|r| r.kids("rule")).unwrap_or_default()).map(|r| r.txt("expression")).filter(|s| !s.is_empty()).collect();
    }
    if let Some(x) = n.child("exception-flow") {
        let conns = x.kids("connection");
        o.exceptions = x.kids("timer-trigger").iter().enumerate().map(|(i, t)| timer(*t, conns.get(i).or(conns.first()).map(|c| int(c.txt("to"))))).collect();
    }
    if let Some(s) = n.path(&["multiple-instance", "spawning", "instances"]) { o.multi = Some(Multi { kind: s.attr("id").and_then(|v| v.parse().ok()).unwrap_or(0), expr: s.txt("expression"), sequential: n.path(&["multiple-instance", "spawning"]).is_some_and(|x| x.txt("execute-in-parallel") == "false"),
        // Codes follow the order of the choices in Appian's documentation. 2, every instance, is the only one seen in an export
        after: n.path(&["multiple-instance", "spawning"]).map_or("", |x| match x.txt("parallel-merge-type").trim() { "0" => "each", "1" => "first", "3" => "count", _ => "" }).into(),
        count: n.path(&["multiple-instance", "spawning"]).map(|x| x.txt("complexnode-merge-expression")).unwrap_or_default() }).filter(|m| !m.expr.trim().is_empty()); }
    o.assignees = assignees_of(n.child("assignments"));
    o.join = match n.txt("papillonJoin").as_str() { "all" => Join::All, "first" => Join::First, _ => Join::Each };
    o.quick_task = o.kind == "internal.17" && n.txt("papillonQuickTask") == "true";
    o.run_as_designer = n.txt("papillonRunAsDesigner") == "true";
    o.disable_reassignment = n.txt("papillonDisableReassignment") == "true";
    o.handoff = Some(n.txt("papillonHandoff")).filter(|h| o.disable_reassignment && matches!(h.as_str(), "pool" | "none")).unwrap_or_default();
    o.notify = n.txt("notify") != "false";
    o.lane = n.txt("lane").trim().parse().ok();
    o.own_assignees = n.txt("overrideLaneAssignment") == "true";
    o.reentry = if n.txt("on-create-ignore-if-active").trim() == "true" { "keep" } else if n.txt("on-create-delete-previous-active").trim() == "true" { "replace" } else { "" }.into();
    o.refresh = n.txt("refreshDefaultValues").trim() == "true";
    o.allows_back = n.txt("allowsBack").trim() == "true";
    o.priority = priority(n);
    if let Some(d) = n.child("deadline").filter(|d| d.txt("enabled") == "true") {
        o.deadline = Some(if d.txt("type") == "1" { Deadline { absolute: d.txt("aex"), ..Default::default() } } else { Deadline { amount: d.txt("rex"), unit: match d.txt("units").as_str() { "1" => "hours", "2" => "days", _ => "minutes" }.into(), absolute: String::new() } });
    }
    o.escalations = n.child("escalations").map(|e| e.kids("escalation")).unwrap_or_default().iter().map(|e| Escalation {
        amounts: e.child("interval").map(|i| i.children().filter(|c| c.is_element()).map(|c| (c.tag_name().name().trim_end_matches("Expr").to_string(), c.all_text())).collect()).unwrap_or_default(),
        send: e.child("papillonSendMessage").map(|m| SendMessage { process_model: m.txt("processModel"), correlation: m.txt("correlation"), body: m.txt("body") }),
        reassign: assignees_of(e.child("reassign")), email: assignees_of(e.child("email")), message: e.txt("message"), priority: e.txt("priority"),
    }).collect();
    let Some(ac) = ac else { return o };
    o.params = params(ac, "acps", false);
    o.params.extend(params(ac, "custom-params", true));
    o.outputs = ac.child("output-exprs").map(|x| x.kids("el")).unwrap_or_default().iter().filter_map(|e| split_output(&e.all_text())).collect();
    o.form = if o.kind == "internal.17" { form(ac.child("form-map")) } else { None };
    if matches!(o.kind.as_str(), "core.3" | "core.4" | "core.5") {
        o.default_to = find(ac, "defaultNode").map(|d| int(d.txt("value"))).filter(|d| *d >= 0);
        o.rules = gateway_rows(find(ac, "rules")).iter().map(|b| Rule { expr: bean_field(*b, "expression").map(|e| { let x = e.txt("expr"); if x.is_empty() { e.txt("value") } else { x } }).unwrap_or_default(), to: bean_field(*b, "node").map_or(-1, |d| int(d.txt("value"))) }).collect();
    }
    if o.kind == "internal.38" {
        let id = find(ac, "pmUUID").map(|p| p.txt("value")).filter(|s| !s.is_empty()).or_else(|| find(ac, "pmID").and_then(|p| p.child("value")).and_then(|v| v.attr("id"))).unwrap_or_default();
        let side = |b: &X, n: &str| bean_field(*b, n).map(|e| { let x = e.txt("expr"); if x.is_empty() { e.child("value").map(|v| match scalar(&type_name(Some(v)), v) { Value::Null => String::new(), Value::Text(t) => format!("\"{}\"", t.replace('"', "\"\"")), v => v.to_text() }).unwrap_or_default() } else { x } }).unwrap_or_default();
        let name = |b: &X, n: &str| bean_field(*b, n).map(|e| e.txt("value")).unwrap_or_default();
        o.sub = Some(Sub { model: id, asynchronous: find(ac, "isAsynchronous").is_some_and(|p| p.txt("value") == "true"), inputs: beans(find(ac, "inMap")).iter().map(|b| Output { target: name(b, "sppn"), expr: side(b, "sppv") }).collect(), outputs: beans(find(ac, "outMap")).iter().map(|b| { let v = bean_field(*b, "spvv"); let to = v.map(|v| v.txt("assign-to-pv")).filter(|x| !x.is_empty()).or_else(|| v.map(|v| { let x = v.txt("value"); if x.is_empty() { clean(&v.txt("expr")) } else { x } })).unwrap_or_default(); Output { target: to.trim_start_matches("pv!").into(), expr: name(b, "spvn") } }).collect() });
    }
    o
}

pub fn parse(xml: &str) -> Result<Model> {
    let d = doc(xml)?;
    let Some(pm) = d.root_element().path(&["process_model_port", "pm"]) else { bail!("This isn't a process model") };
    let Some(meta) = pm.child("meta") else { bail!("This process model has no details section") };
    let process_priority = priority(pm).filter(|p| *p != NORMAL);
    // Older packages treated an omitted task priority as Normal, even on a
    // High or Low process. Show that choice explicitly when editing them.
    let legacy = process_priority.is_some() && pm.child("papillonInheritPriority").is_none();
    Ok(Model {
        cleanup: Cleanup::read(pm)?,
        alerts: assignees_of(pm.child("papillonAlerts")),
        uuid: meta.txt("uuid").trim().into(), name: localized(meta.child("name")), description: localized(meta.child("desc")), process_name: localized(meta.child("process-name")),
        pvs: pm.child("pvs").map(|p| p.kids("pv")).unwrap_or_default().iter().map(|p| { let ty = type_name(p.child("value")); let v = p.child("value").map_or(Value::Null, |v| if ty.ends_with("?list") { Value::list(v.children().filter(|c| c.is_element()).map(|e| scalar(&ty, e)).collect()) } else { scalar(&ty, v) }); Pv { name: p.attr("name").unwrap_or_default(), ty, parameter: p.txt("parameter") == "true", required: p.txt("required") == "true", hidden: p.txt("hidden") == "true", value: v.to_json() } }).collect(),
        nodes: pm.child("nodes").map(|n| n.kids("node")).unwrap_or_default().into_iter().map(node).map(|mut n| {
            if legacy && n.kind == "internal.17" { n.priority.get_or_insert(NORMAL); }
            n
        }).collect(),
        start_form: form(pm.child("form-map")),
        priority: process_priority,
        lanes: pm.child("lanes").map(|l| l.kids("lane")).unwrap_or_default().iter().map(|l| Lane {
            label: l.txt("laneLabel"), size: l.txt("dimension").trim().parse().unwrap_or(200), color: l.txt("color"), assign: l.txt("isLaneAssignment") == "true", assignees: assignees_of(l.child("assignments")),
        }).collect(),
    })
}

impl Model {
    /// Some exports leave a rule destination unset. Only infer a plain
    /// end event, never a write, task or another branch. Keep the XML intact.
    pub fn implicit_end(&self, n: &Node) -> Option<i64> {
        if n.kind != "core.4" || n.rules.len() != 1 || n.rules[0].to != -1 || n.to.len() != 2 { return None }
        let default = n.default_to?;
        if !n.to.iter().any(|c| c.to == default) { return None }
        let other = n.to.iter().find(|c| c.to != default)?.to;
        self.nodes.iter().find(|x| x.id == other && x.kind == "core.1" && x.to.is_empty()).map(|x| x.id)
    }
}

// ---- Writing ----------------------------------------------------------

fn loc(v: &str) -> String { format!("<string-map><pair><locale country=\"US\" lang=\"en\" variant=\"\"/><value>{}</value></pair></string-map>", esc(v)) }
/// `xsi:type` plus the namespace it needs.
fn xtype(t: &str) -> String {
    let (ns, n) = split_type(t);
    match ns.as_str() {
        "http://www.w3.org/2001/XMLSchema" => format!("xsi:type=\"xsd:{n}\""),
        "http://www.appian.com/ae/types/2009" => format!("xsi:type=\"a:{n}\""),
        _ => format!("xmlns:n1=\"{}\" xsi:type=\"n1:{n}\"", esc_attr(&ns)),
    }
}
fn acp(name: &str, ty: &str, value: &str, expr: &str, save: &str, i: usize) -> String {
    let v = if value.is_empty() { format!("<a:value {} xsi:nil=\"true\"/>", xtype(ty)) } else { format!("<a:value xmlns=\"\" {}>{value}</a:value>", xtype(ty)) };
    format!("<acp name=\"{}\">{v}<a:local-id>{i}</a:local-id><a:expr>{}</a:expr><a:required>0</a:required><a:editable>1</a:editable><a:assign-to-pv>{}</a:assign-to-pv><a:input-to-activity-class>true</a:input-to-activity-class><a:hidden-from-designer>false</a:hidden-from-designer><a:generated>false</a:generated><a:enumeration/><a:customDisplayReference/></acp>", esc_attr(name), esc(expr), esc(save))
}
fn bean(name: &str, fields: &str) -> String { format!("<acp name=\"{name}\"><a:value xsi:type=\"a:Bean\"><acps xmlns=\"http://www.appian.com/ae/types/2009\">{fields}</acps></a:value></acp>") }
fn bean_list(name: &str, items: Vec<String>, i: usize) -> String {
    if items.is_empty() { return acp(name, "Bean?list", "", "", "", i) }
    format!("<acp name=\"{name}\"><a:value xsi:type=\"a:Bean?list\"><acps xmlns=\"http://www.appian.com/ae/types/2009\">{}</acps></a:value><a:local-id>{i}</a:local-id><a:expr/><a:required>0</a:required><a:editable>1</a:editable><a:assign-to-pv/></acp>", items.concat())
}
fn rule_xml(r: &Rule) -> String { bean("rule", &(acp("expression", "Boolean", "", &r.expr, "", 0) + &acp("node", "Integer", &r.to.to_string(), "", "", 1) + &acp("label", "Text", "", "", "", 2))) }
fn rules_xml(n: &Node) -> String { bean_list("rules", n.rules.iter().map(rule_xml).collect(), 1) }

fn gateway_rows<'a, 'i>(p: Option<X<'a, 'i>>) -> Vec<X<'a, 'i>> {
    beans(p).into_iter().filter(|b| b.attr("name").as_deref() == Some("rule") || bean_field(*b, "expression").is_some()).collect()
}

// Older editors supply only expressions and destinations. Reserve exact matches
// first so an insertion never steals the settings of a later unchanged rule.
fn rule_sources(n: &Node, old: &Node) -> Result<Vec<Option<usize>>> {
    let mut used = std::collections::HashSet::new();
    if !n.rule_sources.is_empty() {
        if n.rule_sources.len() != n.rules.len() || n.rule_sources.iter().flatten().any(|i| *i >= old.rules.len() || !used.insert(*i)) {
            bail!("Gateway conditions changed. Reload the model before editing them")
        }
        return Ok(n.rule_sources.clone())
    }
    let mut sources = vec![None; n.rules.len()];
    for pass in 0..4 {
        for (i, rule) in n.rules.iter().enumerate() {
            if sources[i].is_some() { continue }
            let found = old.rules.iter().enumerate().position(|(j, prev)| !used.contains(&j) && match pass {
                0 => prev.to == rule.to && prev.expr == rule.expr,
                1 => prev.expr == rule.expr,
                2 => prev.to == rule.to,
                _ => old.rules.len() == n.rules.len() && i == j,
            });
            if let Some(j) = found { used.insert(j); sources[i] = Some(j) }
        }
    }
    Ok(sources)
}

fn edit_rules(xml: &str, e: &mut Edits, ac: X, n: &Node, old: &Node) -> Result<()> {
    let Some(r) = find(ac, "rules") else {
        let list = ac.child("acps").context("Missing gateway parameters")?;
        e.members(list, &[], vec![rules_xml(n)], "");
        return Ok(())
    };
    let rows = gateway_rows(Some(r));
    let mut values = vec![];
    for (after, index) in n.rules.iter().zip(rule_sources(n, old)?) {
        let Some(i) = index else { values.push(rule_xml(after)); continue };
        let (row, before) = (rows[i], &old.rules[i]);
        let mut patch = Edits::new(xml);
        if before.expr != after.expr {
            let field = bean_field(row, "expression").context("Missing gateway expression")?;
            let target = field.child("expr").filter(|x| !x.all_text().is_empty() || before.expr.is_empty())
                .or_else(|| field.child("value")).context("Missing gateway value")?;
            patch.text(target, &after.expr);
        }
        if before.to != after.to {
            let target = bean_field(row, "node").and_then(|x| x.child("value")).context("Missing gateway destination")?;
            patch.text(target, &after.to.to_string());
        }
        values.push(patch.slice(row.range().start, row.range().end));
    }
    let Some(value) = r.child("value") else {
        let body = format!("<a:value xsi:type=\"a:Bean?list\"><acps xmlns=\"http://www.appian.com/ae/types/2009\">{}</acps></a:value>", values.concat());
        e.members(r, &[], vec![body], "");
        return Ok(())
    };
    if !values.is_empty() {
        if let Some(nil) = value.attribute_node(("http://www.w3.org/2001/XMLSchema-instance", "nil")) {
            e.replace_range(nil.range().start, nil.range().end, String::new());
        }
    }
    if let Some(list) = value.child("acps") { e.members(list, &rows, values, "") }
    else {
        let list = format!("<acps xmlns=\"http://www.appian.com/ae/types/2009\">{}</acps>", values.concat());
        e.members(value, &[], vec![list], "");
    }
    Ok(())
}
fn in_map(s: &Sub) -> String { bean_list("inMap", s.inputs.iter().map(|o| bean("oneInputMap", &(acp("sppn", "Text", &esc(&o.target), "", "", 0) + &acp("sppv", "Any Type", "", &o.expr, "", 1)))).collect(), 2) }
fn out_map(s: &Sub) -> String { bean_list("outMap", s.outputs.iter().map(|o| bean("oneOutputMap", &(acp("spvn", "Text", &esc(&o.expr), "", "", 0) + &acp("spvv", "Any Type", "", "", &o.target, 1)))).collect(), 3) }
fn conns(n: &Node) -> String {
    const L: &str = "<label><fontColor>#000000</fontColor><fontFamily>Arial, Helvetica, Sans-Serif</fontFamily><fontSize>12</fontSize><bold>false</bold><italics>false</italics><underline>false</underline></label>";
    n.to.iter().enumerate().map(|(i, c)| format!("\n            <connection><guiId>{}</guiId><to>{}</to><toObjectType>ap.gui.Node</toObjectType><fromAnchor/><toAnchor/><showArrowhead>true</showArrowhead><flowLabel>{}</flowLabel>{L}<associations/><chained>{}</chained><overridesAssignment>true</overridesAssignment><synchronizeData>false</synchronizeData></connection>", n.id * 100 + i as i64, c.to, esc(&c.label), c.chained)).collect()
}
fn assignments(n: &Node) -> String { assignees_xml(&n.assignees) }
fn assignees_xml(l: &[Assignee]) -> String {
    l.iter().map(|a| if a.kind == "expression" { format!("<assignee><type>29</type><privilege>3</privilege><value><ac><local-id>assignee-pool.102</local-id><name>Assign To Expression</name><acps>{}{}{}</acps><custom-params/><output-exprs/><requires-user-interaction>true</requires-user-interaction><run-as><performer id=\"0\"/></run-as><helper-class/></ac></value></assignee>", acp("expression", "UserOrGroup?list", "", &a.value, "", 0), acp("outUsers", "User?list", "", "", "", 1), acp("outGroups", "Group?list", "", "", "", 2)) } else { format!("<assignee><type>{}</type><privilege>3</privilege><value><string>{}</string></value></assignee>", if a.kind == "group" { 5 } else { 4 }, esc(&a.value)) }).collect::<String>() + "<assignment-function/><position>0</position><accept-mode>1</accept-mode>"
}
fn form_xml(f: &Form) -> String {
    let info = f.interface.as_ref().map(|u| format!("<interfaceInformation><name/><uuid>{}</uuid><ruleInputs>{}</ruleInputs></interfaceInformation>", esc(u), f.inputs.iter().map(|(n, v)| format!("<ruleInput><name>{}</name><value>{}</value></ruleInput>", esc(n), esc(v))).collect::<String>())).unwrap_or_default();
    format!("<pair><locale country=\"US\" lang=\"en\" variant=\"\"/><form-config><form><type>3</type><enabled>true</enabled><dynamic-form><form-elements/></dynamic-form><uiExpressionForm><expression>{}</expression></uiExpressionForm>{info}<hiddenSections>16</hiddenSections></form></form-config></pair>", esc(&f.expression))
}
fn schedule(t: &Timer, repeat: Option<&Repeat>) -> String {
    let date = if t.absolute.trim().is_empty() { String::new() } else { format!("<dateTimeExpr>{}</dateTimeExpr>", esc(&t.absolute)) };
    let extra = repeat.map(|r| format!("<papillonRepeat><interval>{}</interval><end>{}</end><value>{}</value></papillonRepeat>", interval(&r.amounts), esc(&r.end), esc(&r.value))).unwrap_or_default();
    format!(r#"<schedule absoluteDelay="{}" isAbsoluteOrRelative="{}" isRecurring="{}">{date}<interval>{}</interval>{extra}</schedule>"#,
        !date.is_empty(), date.is_empty(), repeat.is_some(), interval(&t.amounts))
}
fn timers(n: &Node) -> String {
    let start = n.schedule.as_ref().map(|s| {
        let days: String = s.days.iter().map(|d| format!("<weekday>{d}</weekday>")).collect();
        format!(r#"<timer-trigger index="{}"><persistentId>{}</persistentId><name>Start</name><desc/><rules/><schedule absoluteDelay="true" isAbsoluteOrRelative="false" isRecurring="{}"><dateTimeExpr>{}</dateTimeExpr><timeZone>{}</timeZone><businessCalendar>{}</businessCalendar><papillonRecurrence><unit>{}</unit><every>{}</every><day>{}</day>{days}</papillonRecurrence></schedule></timer-trigger>"#,
            n.timers.len(), papillon_package::new::id(), s.repeat != "once", esc(&s.at), esc(&s.zone), esc(&s.calendar), esc(&s.repeat), s.every, s.day)
    }).unwrap_or_default();
    start + &n.timers.iter().enumerate().map(|(i, t)| format!("<timer-trigger index=\"{i}\"><persistentId>{}</persistentId><name>Timer_{}</name><desc/><rules/>{}</timer-trigger>", papillon_package::new::id(), i + 1, schedule(t, n.repeat.as_ref()))).collect::<String>()
        + &n.conditions.iter().enumerate().map(|(i, c)| format!("<rule-trigger index=\"{i}\"><persistentId>{}</persistentId><name>Rule_{}</name><desc/><rules><rule><type>1</type><leftOperand/><operator/><rightOperand/><expression>{}</expression></rule></rules></rule-trigger>", papillon_package::new::id(), i + 1, esc(c))).collect::<String>()
}
fn interval(amounts: &[(String, String)]) -> String { amounts.iter().map(|(u, v)| if v.trim().parse::<i64>().is_ok() { format!("<{u}>{}</{u}>", v.trim()) } else { format!("<{u}Expr>{}</{u}Expr>", esc(v)) }).collect() }
/// Timers that interrupt a step and send the process down another path, in Appian's form
fn exception_xml(n: &Node) -> String {
    n.exceptions.iter().enumerate().map(|(i, t)| format!("<timer-trigger index=\"{i}\"><persistentId>{}</persistentId><name>Exception_{}</name><desc/><rules/>{}</timer-trigger>", papillon_package::new::id(), i + 1, schedule(t, None))).collect::<String>()
        + &n.exceptions.iter().enumerate().filter_map(|(i, t)| t.to.map(|to| format!("<connection><guiId>{}</guiId><to>{to}</to><toObjectType>ap.gui.Node</toObjectType><fromAnchor/><toAnchor/><showArrowhead>true</showArrowhead><flowLabel/><associations/><chained>false</chained><overridesAssignment>true</overridesAssignment><synchronizeData>false</synchronizeData></connection>", n.id * 100 + 50 + i as i64))).collect::<String>()
}
fn deadline_xml(d: &Option<Deadline>) -> String {
    match d {
        None => "<enabled>false</enabled><type>0</type><units>0</units><rex/><aex/>".into(),
        Some(d) if !d.absolute.is_empty() => format!("<enabled>true</enabled><type>1</type><units>0</units><rex/><aex>{}</aex>", esc(&d.absolute)),
        Some(d) => format!("<enabled>true</enabled><type>0</type><units>{}</units><rex>{}</rex><aex/>", match d.unit.as_str() { "hours" => 1, "days" => 2, _ => 0 }, esc(&d.amount)),
    }
}
fn escalations_xml(n: &Node) -> String {
    n.escalations.iter().map(|e| format!("<escalation><interval>{}</interval><reassign>{}</reassign><email>{}</email><message>{}</message>{}{}</escalation>", interval(&e.amounts), assignees_xml(&e.reassign), assignees_xml(&e.email), esc(&e.message),
        e.send.as_ref().map(|m| format!("<papillonSendMessage><processModel>{}</processModel><correlation>{}</correlation><body>{}</body></papillonSendMessage>", esc(&m.process_model), esc(&m.correlation), esc(&m.body))).unwrap_or_default(),
        if e.priority.is_empty() { String::new() } else { format!("<priority>{}</priority>", esc(&e.priority)) })).collect()
}
fn lanes_xml(m: &Model) -> String {
    m.lanes.iter().map(|l| format!("\n        <lane><laneLabel>{}</laneLabel><dimension>{}</dimension><color>{}</color><isVertical>false</isVertical><isLaneAssignment>{}</isLaneAssignment><assignments><assignment-function/><position>0</position><accept-mode>1</accept-mode>{}</assignments><unattended>0</unattended><runAs>0</runAs><label><fontColor>#000000</fontColor><fontFamily>Arial, Helvetica, Sans-Serif</fontFamily><fontSize>12</fontSize><bold>true</bold><italics>false</italics><underline>false</underline></label></lane>",
        esc(&l.label), l.size.max(40), esc(if l.color.is_empty() { "#E5E7EB" } else { &l.color }), l.assign, assignees_xml(&l.assignees))).collect::<String>() + "\n      "
}
fn outputs(n: &Node) -> String { n.outputs.iter().map(|o| format!("<el typeFlag=\"{}\">{}:{}</el>", o.expr.to_uppercase().starts_with("AC!") as i32, esc(&o.target), esc(&o.expr))).collect() }
fn icon(k: &str) -> i32 { match k { "core.0" => 50, "core.1" => 51, "core.4" => 58, "internal.17" => 21, "internal.38" => 60, "core.7" => 76, _ => 155 } }

fn new_node(n: &Node) -> String {
    let mut a: String = n.params.iter().filter(|p| !p.custom).enumerate().map(|(i, p)| acp(&p.name, &p.ty, &plain(&p.value), &p.expr, &p.save_to, i)).collect();
    if matches!(n.kind.as_str(), "core.3" | "core.4" | "core.5") { a = acp("defaultNode", "Integer", &n.default_to.unwrap_or(-1).to_string(), "", "", 0) + &rules_xml(n) + &acp("fired", "Integer", "0", "", "", 3) + &acp("arrivedNodes", "Integer?list", "", "", "", 4) }
    if let Some(s) = &n.sub { a = acp("pmID", "ProcessModel", "", "", "", 1).replace("<a:value ", &format!("<a:value a:id=\"{}\" ", esc_attr(&s.model))).replace(" xsi:nil=\"true\"", "") + &in_map(s) + &out_map(s) + &acp("pmUUID", "Text", &esc(&s.model), "", "", 6) + &acp("isAsynchronous", "Boolean", &s.asynchronous.to_string(), "", "", 7) }
    let c: String = n.params.iter().filter(|p| p.custom).enumerate().map(|(i, p)| acp(&p.name, &p.ty, &plain(&p.value), &p.expr, &p.save_to, i)).collect();
    let multi = n.multi.as_ref().map(multi_xml).unwrap_or_default();
    let join = if n.join == Join::Each { String::new() } else { format!("<papillonJoin>{}</papillonJoin>", n.join.xml()) };
    let start = if n.message_start { "<papillonMessageStart>true</papillonMessageStart>" } else { "" };
    let filter = if n.message_filter.is_empty() { String::new() } else { format!("<papillonMessageFilter>{}</papillonMessageFilter>", esc(&n.message_filter)) };
    let quick = if n.quick_task { "<papillonQuickTask>true</papillonQuickTask>" } else { "" };
    let actor = if n.run_as_designer { "<papillonRunAsDesigner>true</papillonRunAsDesigner>" } else { "" };
    let handoff = if !n.disable_reassignment { String::new() } else {
        let kind = if n.handoff.is_empty() { String::new() } else { format!("<papillonHandoff>{}</papillonHandoff>", esc(&n.handoff)) };
        format!("<papillonDisableReassignment>true</papillonDisableReassignment>{kind}")
    };
    let priority = n.priority.map(|p| format!("<priority id=\"{p}\"/>")).unwrap_or_default();
    let (refresh, back) = (n.refresh, n.allows_back);
    let (keep, replace) = (n.reentry == "keep", n.reentry == "replace");
    let nm = loc(&n.name);
    format!("<node uuid=\"{}\">\n          <guiId>{}</guiId><owner/><icon id=\"{ic}\"/><picon id=\"{ic}\"/><fname>{nm}</fname><x>{}</x><y>{}</y><display>{nm}</display><desc>{}</desc><notify>{notify}</notify>{join}{handoff}{priority}{actor}{quick}{start}{filter}<confirmation-url/><lane>{lane}</lane><overrideLaneAssignment>{own}</overrideLaneAssignment>{}\n          <ac><local-id>{}</local-id><name>{}</name><acps>{a}</acps><custom-params>{c}</custom-params><output-exprs>{}</output-exprs><requires-user-interaction>{}</requires-user-interaction><run-as><performer id=\"0\"/></run-as><form-map>{}</form-map><helper-class/></ac>\n          <multiple-instance>{multi}</multiple-instance><escalations>{escal}</escalations><connections>{}</connections><associations/><target-completion>5.0</target-completion><target-lag>1.0</target-lag><attachments/><notes/><lingering>false</lingering><on-create-ignore-if-active>{keep}</on-create-ignore-if-active><on-create-delete-previous-active>{replace}</on-create-delete-previous-active><on-complete-delete-previous-completed>false</on-complete-delete-previous-completed><pre-triggers>{}</pre-triggers><post-triggers/><event-producers>{}</event-producers><exception-flow>{excf}</exception-flow><label><fontColor>#000000</fontColor><fontFamily>Arial, Helvetica, Sans-Serif</fontFamily><fontSize>12</fontSize><bold>false</bold><italics>false</italics><underline>false</underline></label><deadline>{dl}</deadline><allowsBack>{back}</allowsBack><refreshDefaultValues>{refresh}</refreshDefaultValues><on-complete-keep-form-data>false</on-complete-keep-form-data><skipNotification>false</skipNotification>\n        </node>",
        if n.uuid.is_empty() { papillon_package::new::id() } else { n.uuid.clone() }, n.id, n.x, n.y, loc(""), if n.kind == "internal.17" { format!("<assignments>{}</assignments>", assignments(n)) } else { String::new() }, esc(&n.kind), esc(kind_label(&n.kind)), outputs(n), n.kind != "internal.16", n.form.as_ref().map(form_xml).unwrap_or_default(), conns(n), timers(n), if n.terminate { "<terminate-producer index=\"0\"/>" } else { "" }, ic = icon(&n.kind), notify = n.notify, escal = escalations_xml(n), excf = exception_xml(n), dl = deadline_xml(&n.deadline), lane = n.lane.map(|l| l.to_string()).unwrap_or_default(), own = n.own_assignees)
}
fn multi_xml(m: &Multi) -> String { format!("<spawning><instances id=\"{}\"><next-spawn-new>false</next-spawn-new><expression>{}</expression></instances><execute-in-parallel>{}</execute-in-parallel><allow-mni-batching>false</allow-mni-batching><parallel-merge-type>{}</parallel-merge-type><complexnode-merge-expression>{}</complexnode-merge-expression></spawning>", m.kind, esc(&m.expr), !m.sequential, match m.after.as_str() { "each" => 0, "first" => 1, "count" => 3, _ => 2 }, if m.after == "count" { esc(&m.count) } else { String::new() }) }
fn plain(j: &serde_json::Value) -> String { match Value::from_json(j) { Value::Null => String::new(), Value::Bool(b) => b.to_string(), v => esc(&v.to_text()) } }
fn same<T: Serialize>(a: &T, b: &T) -> bool { serde_json::to_value(a).ok() == serde_json::to_value(b).ok() }

/// Applies an edited model to existing XML. Nodes that didn't change keep their exact text.
pub fn write(xml: &str, m: &Model) -> Result<String> {
    let old = parse(xml)?;
    let d = doc(xml)?;
    let Some(pm) = d.root_element().path(&["process_model_port", "pm"]) else { bail!("This isn't a process model") };
    let mut e = Edits::new(xml);
    if m.priority.into_iter().chain(m.nodes.iter().filter_map(|n| n.priority)).any(|p| !(0..=2).contains(&p)) {
        bail!("Choose High, Normal or Low priority")
    }
    if m.cleanup != old.cleanup {
        let xml = if let Some(policy) = &m.cleanup {
            policy.validate()?;
            format!("<papillonCleanup><action>{}</action><days>{}</days></papillonCleanup>", policy.action, policy.days)
        } else { String::new() };
        if let Some(x) = pm.child("papillonCleanup") { e.replace(x, xml) }
        else if let Some(x) = pm.child("meta") { e.insert(x.range().end, xml) }
    }
    if m.alerts != old.alerts {
        let body = assignees_xml(&m.alerts);
        if let Some(x) = pm.child("papillonAlerts") { e.content(x, body) }
        else if let Some(x) = pm.child("meta") { e.insert(x.range().end, format!("<papillonAlerts>{body}</papillonAlerts>")) }
    }
    for n in &m.nodes {
        if n.quick_task && (n.kind != "internal.17" || n.multi.is_some() || !n.timers.is_empty()) {
            bail!("Use quick tasks on user input steps without scheduled starts or multiple instances")
        }
        if n.escalations.iter().filter_map(|e| e.send.as_ref()).any(|m| clean(&m.process_model).is_empty() || clean(&m.correlation).is_empty()) {
            bail!("Enter a receiving process model and correlation")
        }
        if let Some(r) = &n.repeat {
            if r.amounts.iter().any(|(u, a)| !matches!(u.as_str(), "seconds" | "minutes" | "hours" | "days" | "weeks") || clean(a).is_empty()) {
                bail!("Enter a repeat interval in seconds, minutes, hours, days or weeks")
            }
            if !n.delays() || n.timers.len() != 1 || r.amounts.is_empty() || !matches!(r.end.as_str(), "" | "count" | "date" | "condition") || (!r.end.is_empty() && r.value.trim().is_empty()) {
                bail!("Choose one start timer, a repeat interval and when to stop")
            }
        }
        if let Some(s) = &n.schedule {
            if n.kind != "core.0" || n.message_start { bail!("Choose a start node without a message trigger") }
            s.next(None, None)?;
        }
    }
    let mut ids = std::collections::HashSet::new();
    if m.nodes.iter().any(|n| !ids.insert(n.id)) { bail!("Two steps have the same id") }
    let local = |x: Option<X>, v: &str, e: &mut Edits| if let Some(x) = x { if localized(Some(x)) != v { let pair = x.child("string-map").and_then(|s| { let p = s.kids("pair"); p.iter().find(|p| !p.txt("value").trim().is_empty()).or(p.first()).copied() }).and_then(|p| p.child("value")); match pair { Some(p) => e.text(p, v), None => e.content(x, loc(v)) } } };
    if let Some(meta) = pm.child("meta") { local(meta.child("name"), &m.name, &mut e); local(meta.child("desc"), &m.description, &mut e); local(meta.child("process-name"), &m.process_name, &mut e); }
    if m.priority != old.priority {
        let tag = format!("<priority id=\"{}\"/>", m.priority.unwrap_or(NORMAL));
        if let Some(c) = pm.child("priority") { e.replace(c, tag) } else if let Some(c) = pm.child("form-map") { e.insert(c.range().start, tag) }
        else if let Some(c) = pm.child("meta") { e.insert(c.range().end, tag) }
    }
    if let Some(p) = pm.child("pvs") {
        if !same(&m.pvs, &old.pvs) {
            let body: String = m.pvs.iter().map(|v| match old.pvs.iter().position(|o| same(o, v)) { Some(i) => xml[p.kids("pv")[i].range()].to_string(), None => { let val = plain(&v.value); format!("<pv name=\"{}\">{}<parameter>{}</parameter><required>{}</required><hidden>{}</hidden></pv>", esc_attr(&v.name), if val.is_empty() { format!("<a:value {} xsi:nil=\"true\"/>", xtype(&v.ty)) } else { format!("<a:value xmlns=\"\" {}>{val}</a:value>", xtype(&v.ty)) }, v.parameter, v.required, v.hidden) } }).map(|s| format!("\n        {s}")).collect();
            e.content(p, body + "\n      ");
        }
    }
    if m.lanes != old.lanes { if let Some(l) = pm.child("lanes") { e.content(l, lanes_xml(m)) } }
    if let (Some(f), false) = (pm.child("form-map"), same(&m.start_form, &old.start_form)) { e.content(f, m.start_form.as_ref().map(form_xml).unwrap_or_default()) }
    let Some(nodes) = pm.child("nodes") else { bail!("This process model has no steps") };
    let enable = pm.child("papillonInheritPriority").is_none() && m.priority.is_some()
        && m.nodes.iter().any(|n| n.kind == "internal.17" && n.priority.is_none());
    if enable { e.insert(nodes.range().end, "<papillonInheritPriority>true</papillonInheritPriority>".into()); }
    let xs = nodes.kids("node");
    for (o, x) in old.nodes.iter().zip(&xs) {
        let Some(n) = m.nodes.iter().find(|n| n.id == o.id) else { e.replace(*x, String::new()); continue };
        let moved = !n.rule_sources.is_empty() && (n.rule_sources.len() != n.rules.len()
            || n.rule_sources.iter().enumerate().any(|(i, source)| *source != Some(i)));
        // Pin remaining legacy tasks when a sibling starts inheriting or the
        // process returns to Normal, so a later priority edit cannot change them.
        let pin = (enable || m.priority != old.priority) && n.kind == "internal.17"
            && n.priority == Some(NORMAL) && x.child("priority").is_none();
        if !pin && !moved && same(n, o) { continue }
        if n.kind != o.kind { e.replace(*x, new_node(n)); continue }
        for (k, v, w) in [("x", n.x, o.x), ("y", n.y, o.y)] { if v != w { if let Some(c) = x.child(k) { e.text(c, &v.to_string()) } } }
        if n.name != o.name { local(x.child("display"), &n.name, &mut e); }
        if !same(&n.to, &o.to) {
            if let Some(c) = x.child("connections") {
                let edges = c.kids("connection");
                if n.to.len() == edges.len() {
                    for ((edge, before), after) in edges.iter().zip(&o.to).zip(&n.to) {
                        for (key, changed, value) in [("to", before.to != after.to, after.to.to_string()), ("flowLabel", before.label != after.label, esc(&after.label)), ("chained", before.chained != after.chained, after.chained.to_string())] {
                            if !changed { continue }
                            if let Some(field) = edge.child(key) { e.content(field, value) }
                            else if let Some(last) = edge.last_element_child() { e.insert(last.range().end, format!("<{key}>{value}</{key}>")) }
                        }
                    }
                } else { e.content(c, conns(n)) }
            }
        }
        // An imported step can lack the element for a setting nobody used yet
        let put = |e: &mut Edits, tag: &str, body: String| if let Some(c) = x.child(tag) { e.content(c, body) } else if let Some(c) = x.child("ac") { e.insert(c.range().start, format!("<{tag}>{body}</{tag}>")) };
        if !same(&n.assignees, &o.assignees) { match x.child("assignments") { Some(c) => e.content(c, assignments(n)), None => if let Some(a) = x.child("ac") { e.insert(a.range().start, format!("<assignments>{}</assignments>", assignments(n))) } } }
        if !same(&n.repeat, &o.repeat) || n.schedule != o.schedule || !same(&n.timers, &o.timers) || !same(&n.conditions, &o.conditions) { if let Some(c) = x.child("pre-triggers") { e.content(c, timers(n)) } else if let Some(c) = x.child("ac") { e.insert(c.range().start, format!("<pre-triggers>{}</pre-triggers>", timers(n))) } }
        if !same(&n.exceptions, &o.exceptions) { put(&mut e, "exception-flow", exception_xml(n)) }
        if !same(&n.escalations, &o.escalations) { put(&mut e, "escalations", escalations_xml(n)) }
        if n.deadline != o.deadline { put(&mut e, "deadline", deadline_xml(&n.deadline)) }
        if n.join != o.join {
            if let Some(c) = x.child("papillonJoin") { e.text(c, n.join.xml()) }
            else if let Some(c) = x.child("ac") { e.insert(c.range().start, format!("<papillonJoin>{}</papillonJoin>", n.join.xml())) }
        }
        if n.message_start != o.message_start {
            if let Some(c) = x.child("papillonMessageStart") { e.text(c, &n.message_start.to_string()) }
            else if let Some(c) = x.child("ac") { e.insert(c.range().start, "<papillonMessageStart>true</papillonMessageStart>".into()) }
        }
        if n.message_filter != o.message_filter {
            if let Some(c) = x.child("papillonMessageFilter") { e.text(c, &n.message_filter) }
            else if let Some(c) = x.child("ac") { e.insert(c.range().start, format!("<papillonMessageFilter>{}</papillonMessageFilter>", esc(&n.message_filter))) }
        }
        if n.quick_task != o.quick_task { put(&mut e, "papillonQuickTask", n.quick_task.to_string()) }
        if n.run_as_designer != o.run_as_designer {
            if let Some(c) = x.child("papillonRunAsDesigner") { e.text(c, &n.run_as_designer.to_string()) }
            else if let Some(c) = x.child("ac") { e.insert(c.range().start, "<papillonRunAsDesigner>true</papillonRunAsDesigner>".into()) }
        }
        if n.disable_reassignment != o.disable_reassignment {
            if let Some(c) = x.child("papillonDisableReassignment") { e.text(c, &n.disable_reassignment.to_string()) }
            else if let Some(c) = x.child("ac") { e.insert(c.range().start, "<papillonDisableReassignment>true</papillonDisableReassignment>".into()) }
        }
        // The tag can be out of step with the switch above after an edit on an older node
        if n.handoff != x.txt("papillonHandoff") {
            if let Some(c) = x.child("papillonHandoff") { e.text(c, &n.handoff) }
            else if let Some(c) = x.child("ac") { e.insert(c.range().start, format!("<papillonHandoff>{}</papillonHandoff>", esc(&n.handoff))) }
        }
        if n.notify != o.notify { if let Some(c) = x.child("notify") { e.text(c, &n.notify.to_string()) } else if let Some(c) = x.child("ac") { e.insert(c.range().start, format!("<notify>{}</notify>", n.notify)) } }
        if n.allows_back != o.allows_back { put(&mut e, "allowsBack", n.allows_back.to_string()) }
        if n.refresh != o.refresh { put(&mut e, "refreshDefaultValues", n.refresh.to_string()) }
        if n.reentry != o.reentry { for (tag, on) in [("on-create-ignore-if-active", "keep"), ("on-create-delete-previous-active", "replace")] { put(&mut e, tag, (n.reentry == on).to_string()) } }
        if pin || n.priority != o.priority {
            let tag = n.priority.map(|p| format!("<priority id=\"{p}\"/>")).unwrap_or_default();
            if let Some(c) = x.child("priority") { e.replace(c, tag) } else if let Some(c) = x.child("ac") { e.insert(c.range().start, tag) }
        }
        if n.lane != o.lane { put(&mut e, "lane", n.lane.map(|l| l.to_string()).unwrap_or_default()) }
        if n.own_assignees != o.own_assignees { put(&mut e, "overrideLaneAssignment", n.own_assignees.to_string()) }
        if !same(&n.multi, &o.multi) { put(&mut e, "multiple-instance", n.multi.as_ref().map(multi_xml).unwrap_or_default()) }
        if n.terminate != o.terminate { put(&mut e, "event-producers", if n.terminate { "<terminate-producer index=\"0\"/>" } else { "" }.into()) }
        let Some(ac) = x.child("ac") else { continue };
        if !same(&n.outputs, &o.outputs) { if let Some(c) = ac.child("output-exprs") { e.content(c, outputs(n)) } }
        if !same(&n.form, &o.form) { if let (Some(c), Some(f)) = (ac.child("form-map"), &n.form) { e.content(c, form_xml(f)) } }
        for (list, custom) in [("acps", false), ("custom-params", true)] {
            let Some(l) = ac.child(list) else { continue };
            let np: Vec<_> = n.params.iter().filter(|p| p.custom == custom).collect();
            let op: Vec<_> = o.params.iter().filter(|p| p.custom == custom).collect();
            let kids = l.kids("acp");
            for (i, p) in op.iter().enumerate() {
                match np.iter().find(|q| q.name == p.name) {
                    None if custom => e.replace(kids[i], String::new()),
                    Some(q) if !same(*q, *p) => e.replace(kids[i], acp(&q.name, &q.ty, &plain(&q.value), &q.expr, &q.save_to, i)),
                    _ => {}
                }
            }
            let add: String = np.iter().filter(|q| !op.iter().any(|p| p.name == q.name)).enumerate().map(|(i, q)| acp(&q.name, &q.ty, &plain(&q.value), &q.expr, &q.save_to, op.len() + i)).collect();
            if !add.is_empty() { match kids.last() { Some(k) => e.insert(k.range().end, add), None => e.content(l, add) } }
        }
        if moved || !same(&n.rules, &o.rules) {
            edit_rules(xml, &mut e, ac, n, o)?;
        }
        if n.default_to != o.default_to { if let Some(v) = find(ac, "defaultNode").and_then(|r| r.child("value")) { e.text(v, &n.default_to.unwrap_or(-1).to_string()) } }
        if let (Some(s), Some(os)) = (&n.sub, &o.sub) {
            if s.model != os.model { for k in ["pmUUID"] { if let Some(p) = find(ac, k) { e.replace(p, acp(k, "Text", &esc(&s.model), "", "", 6)) } } if let Some(p) = find(ac, "pmID") { e.replace(p, acp("pmID", "ProcessModel", "", "", "", 1).replace("<a:value ", &format!("<a:value a:id=\"{}\" ", esc_attr(&s.model))).replace(" xsi:nil=\"true\"", "")) } }
            if !same(&s.inputs, &os.inputs) { if let Some(p) = find(ac, "inMap") { e.replace(p, in_map(s)) } }
            if !same(&s.outputs, &os.outputs) { if let Some(p) = find(ac, "outMap") { e.replace(p, out_map(s)) } }
            if s.asynchronous != os.asynchronous { if let Some(p) = find(ac, "isAsynchronous") { e.replace(p, acp("isAsynchronous", "Boolean", &s.asynchronous.to_string(), "", "", 7)) } }
        }
    }
    let add: String = m.nodes.iter().filter(|n| !old.nodes.iter().any(|o| o.id == n.id)).map(|n| format!("\n        {}", new_node(n))).collect();
    if !add.is_empty() { match xs.last() { Some(l) => e.insert(l.range().end, add), None => e.content(nodes, add) } }
    Ok(e.done())
}

/// A new model with a start, an end and a line between them.
pub fn blank(name: &str, description: &str, folder: &str) -> (String, String) {
    let id = papillon_package::new::id();
    let s = new_node(&Node { id: 0, kind: "core.0".into(), name: "Start".into(), x: 120, y: 200, to: vec![Conn { to: 1, ..Default::default() }], ..Default::default() });
    let t = new_node(&Node { id: 1, kind: "core.1".into(), name: "End".into(), x: 720, y: 200, ..Default::default() });
    let role = ["ADMIN_OWNER", "EDITOR", "EXPLICIT_NONMEMBER", "VIEWER", "MANAGER", "INITIATOR"].map(|r| format!("\n    <role name=\"{r}\"><users/><groups/></role>")).concat();
    let x = format!("{}<processModelHaul>\n  <versionUuid>{}</versionUuid>\n  <folderUuid>{}</folderUuid>\n  <roleMap>{role}\n  </roleMap>\n  <process_model_port schemaVersion=\"007.000.004\" xmlns=\"http://www.appian.com/ae/types/2009\" xmlns:a=\"http://www.appian.com/ae/types/2009\" xmlns:xsd=\"http://www.w3.org/2001/XMLSchema\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">\n    <pm>\n      <meta><uuid>{id}</uuid><name>{}</name><desc>{}</desc><versionStatus>2</versionStatus><process-name>{}</process-name><deadline><enabled>false</enabled><type>0</type><units>0</units><rex/><aex/></deadline><cleanup-action>3</cleanup-action><auto-archive-delay>7</auto-archive-delay><auto-delete-delay>0</auto-delete-delay><timeZoneId>GMT</timeZoneId><useProcessInitiatorTimeZone>true</useProcessInitiatorTimeZone></meta>\n      <pvs>\n      </pvs>\n      <nodes>\n        {s}\n        {t}\n      </nodes>\n      <annotations/><lanes/><attachments/><notes/><priority id=\"1\"/><form-map/><isPublic>false</isPublic><isEPEx>false</isEPEx>\n    </pm>\n  </process_model_port>\n  <isPublished>true</isPublished>\n</processModelHaul>\n", papillon_package::new::HEAD, papillon_package::new::id(), esc(folder), loc(name), loc(description), loc(name));
    (id, x)
}
