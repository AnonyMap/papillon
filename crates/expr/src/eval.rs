use crate::functions;
use crate::screen_state::{hash_dependency, Tables};
use crate::parser::{walk, Arg, Expr, ExprKind};
use crate::value::{compare, Fields, Value};
use crate::{ExprError, Result};
use serde_json::{json, Value as J};
use std::cell::{Cell, RefCell};
use std::cmp::Ordering;
use std::collections::{BTreeSet, HashMap};
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex};

/// Rows available for new selections in record-backed choice fields.
const CHOICE_LIST: usize = 5000;

/// Something callable, or an expression held back to run later.
#[derive(Debug, Clone)]
pub enum Closure {
    Rule(String),
    Builtin(String),
    Partial(Value, Vec<Option<Value>>),
    Lazy(Arc<Expr>, Env),
}

/// Where a save lands: a variable and a path inside it.
#[derive(Debug, Clone)]
pub struct Target { pub scope: String, pub name: String, pub path: Vec<Value>, /** Record type or custom data type for saves into an empty value, or an EncryptedText declaration to seal on assignment. */ pub ty: Option<Arc<str>> }

#[derive(Debug, Clone)]
pub struct Binding {
    pub value: Value,
    pub target: Option<Target>,
    /// The expression a rule input was given, so saves can pass through rules.
    pub origin: Option<(Arc<Expr>, Env)>,
}

#[derive(Debug)]
pub struct EnvInner {
    parent: Option<Env>,
    // Legacy field context, read-only and unavailable to unqualified names.
    rf: Option<Value>,
    vars: Mutex<HashMap<(String, String), Binding>>,
    /// Identifies this point in the interface between evaluations.
    pub path: String,
}
#[derive(Clone)]
pub struct Env(pub Arc<EnvInner>);
/// Only the scope's place, not its variables: a variable can hold a save that
/// holds an earlier scope, so printing them would recurse without limit.
impl std::fmt::Debug for Env {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.debug_tuple("Env").field(&self.0.path).finish() }
}

// A save kept for later holds its scope, and that scope can hold the previous
// result, so chains of scopes can grow without limit. Freeing them recursively
// would overflow the stack: each scope hands its contents to a queue instead.
thread_local! {
    static RELEASE: std::cell::RefCell<Vec<(Option<Env>, Option<Value>, HashMap<(String, String), Binding>)>> = const { std::cell::RefCell::new(Vec::new()) };
    static RELEASING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
impl Drop for EnvInner {
    fn drop(&mut self) {
        let vars = std::mem::take(self.vars.get_mut().unwrap_or_else(|e| e.into_inner()));
        let item = (self.parent.take(), self.rf.take(), vars);
        // During thread shutdown the queue may be gone: the item is then freed in place
        if RELEASE.try_with(move |q| q.borrow_mut().push(item)).is_err() { return }
        // Only the outermost release empties the queue
        if RELEASING.try_with(|r| r.replace(true)).unwrap_or(true) { return }
        // Reset even if freeing something panics, or later scopes would wait in the queue forever
        struct Done;
        impl Drop for Done { fn drop(&mut self) { let _ = RELEASING.try_with(|r| r.set(false)); } }
        let _done = Done;
        while let Some(next) = RELEASE.with(|q| q.borrow_mut().pop()) { drop(next) }
    }
}

impl Env {
    pub fn root() -> Env { Self::with_fields(None) }
    pub fn with_fields(rf: Option<Value>) -> Env { Env(Arc::new(EnvInner { parent: None, rf, vars: Default::default(), path: String::new() })) }
    pub fn child(&self, seg: &str) -> Env {
        let path = if seg.is_empty() { self.0.path.clone() } else { format!("{}/{}", self.0.path, seg) };
        Env(Arc::new(EnvInner { parent: Some(self.clone()), rf: self.0.rf.clone(), vars: Default::default(), path }))
    }
    /// A scope that cannot see the caller's variables, for rule bodies.
    pub fn isolated(&self, seg: &str) -> Env {
        let rf = self.record_context();
        Env(Arc::new(EnvInner { parent: None, rf, vars: Default::default(), path: format!("{}/{}", self.0.path, seg) }))
    }
    fn record_context(&self) -> Option<Value> {
        self.get("rv", "record").map(|b| b.value).or_else(|| self.0.rf.clone())
    }
    pub fn set(&self, domain: &str, name: &str, value: Value) { self.bind(domain, name, Binding { value, target: None, origin: None }) }
    pub fn bind(&self, domain: &str, name: &str, b: Binding) { self.0.vars.lock().unwrap().insert((domain.into(), name.to_lowercase()), b); }
    pub fn get(&self, domain: &str, name: &str) -> Option<Binding> {
        let key = (domain.to_string(), name.to_lowercase());
        let mut e = Some(self.clone());
        while let Some(x) = e {
            {
                let v = x.0.vars.lock().unwrap();
                if domain.is_empty() {
                    if let Some((_, b)) = v.iter().filter(|((_, n), _)| *n == key.1).min_by_key(|((d, _), _)| d.clone()) { return Some(b.clone()); }
                } else if let Some(b) = v.get(&key) { return Some(b.clone()); }
            }
            e = x.0.parent.clone();
        }
        if domain == "rf" {
            let value = self.record_context()?.field(name)?.clone();
            return Some(Binding { value, target: None, origin: None })
        }
        None
    }
    fn update_target(&self, t: &Target, new: &Value) {
        let mut e = Some(self.clone());
        while let Some(x) = e {
            for ((domain, name), b) in x.0.vars.lock().unwrap().iter_mut() {
                let Some(bt) = &b.target else { continue };
                if bt.scope != t.scope || bt.name != t.name { continue }
                if bt.path.is_empty() { b.value = new.clone() }
                // A later save in this list can read the item just edited. Keep
                // the loop snapshot when a save replaces or removes whole rows.
                else if domain == "fv" && name == "item" && t.path.starts_with(&bt.path) {
                    let item = bt.path.iter().try_fold(new, |v, key| match (v, key) {
                        (_, Value::Text(k)) => v.field(k),
                        (Value::List(rows), Value::Int(i)) => rows.get(usize::try_from(*i).ok()?.checked_sub(1)?),
                        _ => None,
                    });
                    if let Some(item) = item { b.value = item.clone() }
                }
            }
            e = x.0.parent.clone();
        }
    }
}

/// Values of local variables and rule inputs kept between interface evaluations.
#[derive(Debug, Clone, Default)]
pub struct UiState {
    /// Private downloads recheck queries even when the screen cached their results.
    pub recheck_queries: bool,
    pub vars: HashMap<String, HashMap<String, (Value, u64)>>,
    // (period, absolute deadline) in milliseconds, by local scope and name.
    timers: HashMap<(String, String), (i64, i64)>,
}
impl UiState {
    pub fn to_json(&self) -> J {
        let mut tables = Tables::default();
        let mut state = json!({});
        // Stable traversal keeps references identical across unchanged refreshes.
        let mut scopes = self.vars.iter().collect::<Vec<_>>();
        scopes.sort_by_key(|(key, _)| *key);
        for (scope, vars) in scopes {
            let mut vars = vars.iter().collect::<Vec<_>>();
            vars.sort_by_key(|(key, _)| *key);
            let mut entries = serde_json::Map::new();
            for (name, (v, hash)) in vars {
                let packed = tables.pack(v);
                let mut slot = vec![if packed.is_some() { J::Null } else { v.to_storage() }, J::String(hash.to_string())];
                let timer = self.timers.get(&(scope.clone(), name.clone()));
                if timer.is_some() || packed.is_some() { slot.push(json!(timer)); }
                if let Some(table) = packed { slot.push(table); }
                entries.insert(name.clone(), J::Array(slot));
            }
            state[scope] = J::Object(entries);
        }
        if !tables.data.is_empty() { state["#tables"] = J::Array(tables.data); }
        state
    }
    pub fn from_json(j: &J) -> Self {
        let mut s = UiState::default();
        let tables = Tables::read(&j["#tables"]);
        for (scope, vars) in j.as_object().into_iter().flatten() {
            for (n, v) in vars.as_object().into_iter().flatten() {
                if let (Some(period), Some(due)) = (v[2][0].as_i64(), v[2][1].as_i64()) {
                    s.timers.insert((scope.clone(), n.clone()), (period, due));
                }
                s.vars.entry(scope.clone()).or_default().insert(n.clone(), (Tables::unpack(&v[3], &tables).unwrap_or_else(|| Value::from_storage(&v[0])), v[1].as_str().and_then(|h| h.parse().ok()).unwrap_or(0)));
            }
        }
        s
    }
}

#[derive(Debug, Clone)]
pub enum Body { Expr(Arc<Expr>), Const(Value), Native }

#[derive(Debug, Clone)]
pub struct RuleDef { pub uuid: String, pub name: String, pub kind: String, pub params: Vec<(String, String)>, pub body: Body }

#[derive(Debug, Clone, Default)]
pub struct QueryResult { pub columns: Vec<Value>, pub rows: Vec<Value>, pub total: i64, pub start: i64, pub batch: i64, pub ids: Vec<Value>, pub sort: Value }

/// Everything the engine needs from the platform around it.
pub trait Host {
    fn eval_rule(&self, _id: &str, eval: &mut dyn FnMut() -> Result<Value>) -> Result<Value> { eval() }
    fn rule_time(&self, _id: &str, _elapsed: std::time::Duration) {}
    fn calendar(&self, name: &str) -> Result<Arc<crate::calendar::Calendar>> {
        if name.is_empty() || name.eq_ignore_ascii_case("default") { Ok(Arc::new(Default::default())) }
        else { Err(ExprError::new("Only the Default calendar is available")) }
    }
    fn rule_by_id(&self, _id: &str) -> Option<Arc<RuleDef>> { None }
    fn rule_by_name(&self, _name: &str) -> Option<Arc<RuleDef>> { None }
    /// A record type's user filters, or only those named: each {id, label, multiple, options: [{id, label, filter}]}.
    fn user_filters(&self, _record_type: &str, _only: &[String]) -> Result<Vec<Value>> { Ok(vec![]) }
    /// Resolves `recordType!X.fields.y`, `type!..`, `site!..` and similar.
    fn name_ref(&self, _domain: &str, _rest: &str) -> Option<Value> { None }
    /// Field order and types for custom data type constructors.
    fn type_fields(&self, _id: &str) -> Vec<(String, String)> { vec![] }
    /// Resolves a `#"uuid"` reference that is not a rule.
    fn stored_ref(&self, _id: &str) -> Option<Value> { None }
    /// Turns a record field or relationship reference into field names to follow.
    fn field_path(&self, _id: &str) -> Option<Vec<String>> { None }
    fn query(&self, _kind: &str, _args: &Fields) -> Result<QueryResult> { Err(ExprError::new("Queries aren't available here")) }
    /// Runs an integration. `saving` is false while only displaying something.
    fn native(&self, rule: &RuleDef, _args: &Fields, _saving: bool) -> Result<Value> { Err(ExprError::new(format!("{} can't run here", rule.name))) }
    /// Runs a smart service such as a!writeRecords or a!startProcess.
    fn service(&self, name: &str, _args: &Fields) -> Result<Value> { Err(ExprError::new(format!("a!{name}() isn't supported yet"))) }
    /// The installed revision and parameter categories of an uploaded component.
    fn component_plugin(&self, _name: &str) -> Result<Option<(String, J)>> { Ok(None) }
    /// The expression rule standing in for a plug-in function, by lower-case name.
    fn plugin_rule(&self, _name: &str) -> Option<String> { None }
    /// Platform functions such as user() and isusermemberofgroup(). None means unknown.
    fn system(&self, _name: &str, _args: &[Value]) -> Option<Result<Value>> { None }
    fn report_counts(&self, people: &[String], _total: bool) -> Result<Vec<Value>> {
        Ok(vec![Value::Int(0); people.len()])
    }
    fn organization(&self, user: &str, _all: bool) -> Result<(Vec<Value>, Vec<Value>)> {
        Ok((vec![Value::obj("user", user)], vec![]))
    }
    /// What a folder or group holds that this person may see, with names, in display order. The flag says there was more.
    fn browse(&self, _parent: &Value, _kinds: &[&str]) -> Result<(Vec<(Value, String)>, bool)> { Ok((vec![], false)) }
    /// The folders from just below `root` down to `folder`, or None when it isn't inside.
    fn folder_path(&self, _root: &Value, _folder: &Value) -> Result<Option<Vec<Value>>> { Ok(None) }
    fn user(&self) -> String { "system".into() }
    fn zone(&self) -> &str { "GMT" }
    fn now(&self) -> chrono::NaiveDateTime { chrono::Utc::now().naive_utc() }
    fn decision(&self, _id: &str) -> bool { false }
}
pub struct NullHost;
impl Host for NullHost {}

#[derive(Default)]
struct Profile {
    depth: usize,
    calls: Vec<J>,
    truncated: bool,
}

pub struct Ctx<'h> {
    profile: Option<RefCell<Profile>>,
    pub host: &'h dyn Host,
    pub ui: RefCell<UiState>,
    depth: Cell<u32>,
    steps: Cell<u64>,
    decryptions: Cell<u8>,
    pub saving: Cell<bool>,
    pub page_width: Option<u64>,
    pub responsive: Cell<bool>,
    pub now_ms: i64,
    pub next_refresh: Cell<Option<i64>>,
    pub record_action: bool,
    pub saved_preview: Cell<bool>,
    pub check_timers: bool,
}

/// Interface components. Each call becomes a map whose `#t` entry names the component.
/// Says which kind of name is missing, and where a designer adds one.
fn undefined(d: &str, n: &str) -> String {
    let (kind, add) = match d {
        "ri" => ("rule input", ". Add it under Rule Inputs or check the spelling"),
        "pv" => ("process variable", ". Add it to the process model or check the spelling"),
        "local" => ("local variable", " here. Define it in a!localVariables() or check the spelling"),
        "ac" => ("node input", ". Add it to the step or check the spelling"),
        "" => return format!("{n} isn't defined here. Check the spelling, and put quotes around text"),
        _ => return format!("{d}!{n} isn't defined here"),
    };
    format!("There is no {kind} named {n}{add}")
}
/// The a! name someone probably meant: one or two letters away from the one they typed.
pub(crate) fn meant(typed: &str) -> Option<String> {
    let known = crate::functions::names().into_iter().filter_map(|n| n.strip_prefix("a!"));
    let all = COMPONENTS.iter().copied().chain(BUILDERS.iter().map(|b| b.0)).chain(known);
    let near = |name: &str| {
        let (a, b): (Vec<char>, Vec<char>) = (typed.to_lowercase().chars().collect(), name.to_lowercase().chars().collect());
        let mut row: Vec<usize> = (0..=b.len()).collect();
        for (i, x) in a.iter().enumerate() {
            let mut corner = row[0]; row[0] = i + 1;
            for (j, y) in b.iter().enumerate() { let cost = (corner + usize::from(x != y)).min(row[j] + 1).min(row[j + 1] + 1); corner = row[j + 1]; row[j + 1] = cost; }
        }
        row[b.len()]
    };
    all.map(|n| (near(n), n)).filter(|(far, _)| (1..=2).contains(far)).min_by_key(|(far, _)| *far).map(|(_, n)| n.to_string())
}
pub const COMPONENTS: &[&str] = &[
    "formLayout", "headerContentLayout", "paneLayout", "pane", "wizardLayout", "wizardStep", "headerTemplateFull", "headerTemplateImage", "headerTemplateSidebar", "sidebarTemplate", "headerTemplateSimple",
    "billboardLayout", "barOverlay", "columnOverlay", "fullOverlay", "boxLayout", "cardLayout", "cardGroupLayout", "columnsLayout", "columnLayout", "sectionLayout", "sideBySideLayout", "sideBySideItem", "tabLayout", "tabItem", "dashboardLayout",
    "barcodeField", "dateField", "dateTimeField", "floatingPointField", "encryptedTextField", "fileUploadField", "integerField", "paragraphField", "signatureField", "styledTextEditorField", "textField",
    "booleanCheckboxField", "cardChoiceField", "cardTemplateTile", "cardTemplateBarTextStacked", "cardTemplateBarTextJustified", "checkboxField", "checkboxFieldByIndex", "dropdownField", "dropdownFieldByIndex", "multipleDropdownField", "multipleDropdownFieldByIndex", "radioButtonField", "radioButtonFieldByIndex", "toggleField",
    "documentViewerField", "gaugeField", "gaugeFraction", "gaugeIcon", "gaugePercentage", "headingField", "horizontalLine", "imageField", "documentImage", "webImage", "userImage", "kpiField", "messageBanner", "milestoneField", "progressBarField", "richTextDisplayField", "richTextItem", "richTextIcon", "richTextHeader", "richTextImage", "richTextBulletedList", "richTextNumberedList", "richTextListItem", "stampField", "tagField", "tagItem", "timeDisplayField", "videoField", "webVideo", "webContentField", "iconIndicator", "iconNewsEvent",
    "buttonArrayLayout", "buttonLayout", "buttonWidget", "buttonWidgetSubmit", "linkField", "recordActionField", "recordActionItem", "authorizationLink", "documentDownloadLink", "dynamicLink", "newsEntryLink", "pageLink", "portalPageLink", "sitePageLink", "processTaskLink", "recordLink", "reportLink", "safeLink", "startProcessLink", "submitLink", "userRecordLink",
    "gridLayout", "gridLayoutColumnConfig", "gridLayoutHeaderCell", "gridRowLayout", "gridField", "gridColumn", "gridTextColumn", "gridImageColumn", "gridSelection", "recordGridField", "listViewItem", "eventHistoryListField", "recordGridLayoutColumns", "gridLayoutColumn", "recordGrid_linkField", "recordGrid_textField",
    "areaChartField", "barChartField", "columnChartField", "lineChartField", "pieChartField", "scatterChartField", "chartSeries", "chartReferenceLine", "colorSchemeCustom", "barChartConfig", "columnChartConfig", "lineChartConfig", "pieChartConfig", "areaChartConfig",
    "pickerFieldCustom", "pickerFieldDocuments", "pickerFieldDocumentsAndFolders", "pickerFieldFolders", "pickerFieldGroups", "pickerFieldRecords", "pickerFieldUsers", "pickerFieldUsersAndGroups",
    "documentBrowserFieldColumns", "folderBrowserFieldColumns", "documentAndFolderBrowserFieldColumns", "userBrowserFieldColumns", "groupBrowserFieldColumns", "userAndGroupBrowserFieldColumns",
    "eventHistoryList", "eventHistoryListField", "orgChartField", "hierarchyBrowserFieldColumns", "hierarchyBrowserFieldTree", "hierarchyBrowserFieldTreeNode", "hierarchyBrowserFieldColumnsNode", "validationMessage", "userFilterList", "recordFilterList", "recordFilterListOption", "recordFilterDateRange",
];

/// Values assembled by name and read by queries and other functions.
pub const BUILDERS: &[(&str, &[&str])] = &[
    ("storedProcedureInput", &["name", "value"]),
    ("httpFormPart", &["name", "contentType", "value"]),
    ("recordFilterChoices", &["choiceLabels", "choiceValues"]),
    ("pagingInfo", &["startIndex", "batchSize", "sort"]),
    ("sortInfo", &["field", "ascending"]),
    ("queryFilter", &["field", "operator", "value", "applyWhen"]),
    ("queryLogicalExpression", &["operator", "logicalExpressions", "filters", "ignoreFiltersWithEmptyValues"]),
    ("query", &["selection", "aggregation", "logicalExpression", "filter", "pagingInfo"]),
    ("querySelection", &["columns"]),
    ("queryColumn", &["field", "alias", "visible"]),
    ("queryAggregation", &["aggregationColumns"]),
    ("queryAggregationColumn", &["field", "alias", "visible", "isGrouping", "aggregationFunction", "groupingFunction"]),
    ("aggregationFields", &["groupings", "measures"]),
    ("grouping", &["field", "alias", "interval", "formatValue"]),
    ("measure", &["function", "field", "filters", "alias", "label", "formatValue"]),
    ("selectionFields", &["allFieldsFromRecordType", "additionalFields"]),
    ("relatedRecordData", &["relationship", "limit", "sort", "filters"]),
    ("eventData", &["recordType", "filters", "timestamp", "user", "eventTypeName", "details", "recordTypeForTag", "recordIdentifier", "comment", "allowUsersToComment", "baseRecordIdForComment", "allowUsersToReply", "notificationUrl"]),
    ("recordData", &["recordType", "filters", "relatedRecordData", "fields"]),
    ("httpResponse", &["statusCode", "headers", "body"]),
    ("httpHeader", &["name", "value"]),
    ("httpQueryParameter", &["name", "value"]),
    ("entityDataIdentifiers", &["entity", "identifiers"]),
    ("entityData", &["entity", "data"]),
    ("facet", &["name", "options"]),
    ("facetOption", &["id", "name", "filter", "dataCount"]),
    ("dataSubset", &["startIndex", "batchSize", "sort", "totalCount", "data", "identifiers"]),
];

/// Positional parameter order for components usually called without names.
/// The browsers that list folders or groups themselves: whether of people, and the kinds of thing each can select.
pub fn browses(component: &str) -> Option<(bool, &'static [&'static str])> {
    Some(match component {
        "documentBrowserFieldColumns" => (false, &["document"]),
        "folderBrowserFieldColumns" => (false, &["folder"]),
        "documentAndFolderBrowserFieldColumns" => (false, &["document", "folder"]),
        "userBrowserFieldColumns" => (true, &["user"]),
        "groupBrowserFieldColumns" => (true, &["group"]),
        "userAndGroupBrowserFieldColumns" => (true, &["user", "group"]),
        _ => return None,
    })
}
fn positional(name: &str) -> &'static [&'static str] {
    match name {
        "pickerfieldusers" => &["label", "instructions", "required", "requiredMessage", "readOnly", "disabled", "maxSelections", "groupFilter", "value", "validations", "validationGroup", "saveInto", "labelPosition", "placeholder", "helpTooltip", "accessibilityText", "showWhen", "marginAbove", "marginBelow"],
        "pickerfieldusersandgroups" | "pickerfieldgroups" => &["label", "instructions", "required", "readOnly", "disabled", "maxSelections", "groupFilter", "value", "validations", "saveInto", "validationGroup", "requiredMessage", "labelPosition", "placeholder", "helpTooltip", "accessibilityText", "showWhen", "marginAbove", "marginBelow"],
        "buttonwidget" => &["label", "style", "confirmMessage", "value", "saveInto", "disabled", "submit", "validate", "validationGroup", "size", "width", "confirmHeader", "confirmButtonLabel", "cancelButtonLabel", "showWhen", "icon", "accessibilityText", "tooltip", "recaptchaSaveInto", "loadingIndicator", "iconPosition", "color"],
        "sectionlayout" => &["label", "contents", "validations", "validationGroup", "isCollapsible", "isInitiallyCollapsed", "showWhen", "divider", "marginBelow", "accessibilityText", "labelIcon", "iconAltText", "labelSize", "labelHeadingTag", "labelColor", "dividerColor", "dividerWeight", "marginAbove", "labelFontWeight"],
        "richtextdisplayfield" => &["label", "labelPosition", "instructions", "align", "value", "helpTooltip", "accessibilityText", "showWhen", "preventWrapping", "tooltip", "marginAbove", "marginBelow"],
        "gridfield" => &["label", "labelPosition", "instructions", "helpTooltip", "emptyGridMessage", "data", "columns", "pageSize", "initialSorts", "secondarySorts", "pagingSaveInto", "selectable", "selectionStyle", "selectionValue", "selectionSaveInto", "selectionRequired", "selectionRequiredMessage", "disableRowSelectionWhen", "validations", "validationGroup", "showWhen", "spacing", "height", "borderStyle", "shadeAlternateRows", "rowHeader", "accessibilityText", "refreshAlways", "refreshAfter", "refreshInterval", "refreshOnReferencedVarChange", "refreshOnVarChange", "userFilters", "showSearchBox", "showRefreshButton", "showExportButton", "exportConfig", "recordActions", "openActionsIn", "actionsDisplay", "actionsStyle", "maxSelections", "showSelectionCount", "loadDataAsync", "similarityScoreThreshold", "pagingControls", "showManageFiltersMenu", "smartSearchType", "searchFields"],
        "pickerfieldcustom" => &["label", "instructions", "required", "readOnly", "disabled", "maxSelections", "suggestFunction", "selectedLabels", "selectedTooltips", "value", "validations", "saveInto", "validationGroup", "requiredMessage", "labelPosition", "placeholder", "helpTooltip", "selectedLinks", "accessibilityText", "showWhen", "marginAbove", "marginBelow"],
        "pickerfieldrecords" => &["label", "labelPosition", "instructions", "helpTooltip", "placeholder", "maxSelections", "recordType", "filters", "value", "saveInto", "required", "requiredMessage", "readOnly", "disabled", "validations", "validationGroup", "accessibilityText", "showWhen", "showRecordLinks", "marginAbove", "marginBelow"],
        "pickerfielddocuments" | "pickerfieldfolders" | "pickerfielddocumentsandfolders" => &["label", "labelPosition", "instructions", "required", "requiredMessage", "readOnly", "disabled", "maxSelections", "folderFilter", "value", "validations", "validationGroup", "saveInto", "placeholder", "helpTooltip", "accessibilityText", "showWhen", "marginAbove", "marginBelow"],
        "barchartfield" | "columnchartfield" => &["label", "instructions", "categories", "series", "xAxisTitle", "yAxisTitle", "yAxisMin", "yAxisMax", "stacking", "referenceLines", "showLegend", "showDataLabels", "showTooltips", "allowDecimalAxisLabels", "labelPosition", "helpTooltip", "accessibilityText", "showWhen", "colorScheme", "height", "xAxisStyle", "yAxisStyle", "data", "config", "refreshAlways", "refreshAfter", "refreshInterval", "refreshOnReferencedVarChange", "refreshOnVarChange", "allowImageDownload", "loadDataAsync", "allowLegendFiltering"],
        "linechartfield" => &["label", "instructions", "categories", "series", "xAxisTitle", "yAxisTitle", "yAxisMin", "yAxisMax", "referenceLines", "showLegend", "showDataLabels", "showTooltips", "allowDecimalAxisLabels", "labelPosition", "helpTooltip", "showWhen", "connectNulls", "accessibilityText", "colorScheme", "height", "xAxisStyle", "yAxisStyle", "data", "config", "refreshAlways", "refreshAfter", "refreshInterval", "refreshOnReferencedVarChange", "refreshOnVarChange", "allowImageDownload", "loadDataAsync", "allowLegendFiltering"],
        "areachartfield" => &["label", "instructions", "categories", "series", "xAxisTitle", "yAxisTitle", "yAxisMin", "yAxisMax", "stacking", "referenceLines", "showLegend", "showDataLabels", "showTooltips", "allowDecimalAxisLabels", "labelPosition", "helpTooltip", "showWhen", "connectNulls", "accessibilityText", "colorScheme", "height", "xAxisStyle", "yAxisStyle", "data", "config", "refreshAlways", "refreshInterval", "refreshOnReferencedVarChange", "refreshOnVarChange", "refreshAfter", "allowImageDownload", "loadDataAsync", "allowLegendFiltering"],
        "integerfield" => &["label", "instructions", "required", "readOnly", "disabled", "value", "validations", "saveInto", "validationGroup", "requiredMessage", "align", "labelPosition", "refreshAfter", "placeholder", "helpTooltip", "masked", "accessibilityText", "showWhen", "marginAbove", "marginBelow"],
        "paragraphfield" => &["label", "instructions", "required", "readOnly", "disabled", "value", "validations", "saveInto", "refreshAfter", "labelPosition", "validationGroup", "requiredMessage", "height", "placeholder", "helpTooltip", "showWhen", "accessibilityText", "characterLimit", "showCharacterCount", "marginAbove", "marginBelow"],
        "checkboxfield" => &["label", "instructions", "required", "disabled", "choiceLabels", "choiceValues", "value", "validations", "saveInto", "validationGroup", "requiredMessage", "align", "labelPosition", "helpTooltip", "choiceLayout", "accessibilityText", "showWhen", "choiceStyle", "spacing", "data", "sort", "marginAbove", "marginBelow", "choicePosition"],
        "radiobuttonfield" => &["label", "instructions", "required", "disabled", "choiceLabels", "choiceValues", "value", "validations", "saveInto", "validationGroup", "requiredMessage", "labelPosition", "choiceLayout", "helpTooltip", "accessibilityText", "showWhen", "choiceStyle", "spacing", "data", "sort", "marginAbove", "marginBelow", "choicePosition"],
        "boxlayout" => &["label", "contents", "style", "showWhen", "isCollapsible", "isInitiallyCollapsed", "marginBelow", "accessibilityText", "padding", "shape", "marginAbove", "showBorder", "showShadow", "labelSize", "labelHeadingTag", "borderWeight", "borderColor", "labelFontWeight"],
        "encryptedtextfield" => &["label", "instructions", "required", "readOnly", "disabled", "value", "saveInto", "refreshAfter", "validationGroup", "requiredMessage", "align", "labelPosition", "placeholder", "helpTooltip", "masked", "accessibilityText", "showWhen", "inputPurpose", "marginAbove", "marginBelow"],
        "kpifield" => &["data", "primaryMeasure", "primaryText", "icon", "helpTooltip", "align", "accessibilityText", "tooltip", "showWhen", "secondaryMeasure", "trend", "trendFormat", "trendIcon", "trendColor", "secondaryText", "iconColor", "primaryTextColor", "primaryMeasureColor", "secondaryTextColor", "iconStyle", "template", "refreshAlways", "refreshInterval", "refreshOnReferencedVarChange", "refreshOnVarChange", "refreshAfter", "size", "primaryTextStyle", "loadDataAsync"],
        "tablayout" => &["tabs", "showWhen", "marginAbove", "marginBelow", "highlightColor", "contentsPadding", "selectedTab", "selectedTabSaveInto"],
        "tabitem" => &["label", "icon", "contents", "showWhen", "validations", "validationGroup", "loadBehavior", "id"],
        "areachartconfig" | "linechartconfig" | "barchartconfig" | "columnchartconfig" => &["primaryGrouping", "secondaryGrouping", "measures", "sort", "dataLimit", "link", "showIntervalsWithNoData"],
        "gridlayout" => &["label", "instructions", "headerCells", "columnConfigs", "rows", "validations", "validationGroup", "selectable", "selectionDisabled", "selectionRequired", "selectionValue", "selectionSaveInto", "addRowLink", "totalCount", "emptyGridMessage", "helpTooltip", "labelPosition", "showWhen", "shadeAlternateRows", "spacing", "height", "borderStyle", "selectionStyle", "rowHeader", "accessibilityText", "allowRowReordering", "rowOrderTooltip", "rowOrderData", "rowOrderField"],
        "gridrowlayout" => &["contents", "id", "selectionDisabled", "showWhen"],
        "recordlink" => &["label", "recordType", "identifier", "dashboard", "showWhen", "openLinkIn", "targetLocation"],
        "recordfilterdaterange" => &["name", "field", "defaultFrom", "defaultTo", "isVisible"],
        "recordfilterlist" => &["name", "options", "allowMultipleSelections", "isVisible", "defaultOption"],
        "recordfilterlistoption" => &["id", "name", "filter"],
        "hierarchybrowserfieldtreenode" => &["id", "label", "description", "details", "image", "link", "isDrillable", "nextLevelCount", "showWhen"],
        "hierarchybrowserfieldcolumnsnode" => &["id", "label", "image", "link", "isSelectable", "isDrillable", "nextColumnCount", "showWhen"],
        "hierarchybrowserfieldtree" => &["label", "labelPosition", "instructions", "helpTooltip", "pathValue", "pathSaveInto", "nodeConfigs", "nextLevelValues"],
        "hierarchybrowserfieldcolumns" => &["label", "labelPosition", "instructions", "helpTooltip", "firstColumnValues", "nodeConfigs", "pathValue", "pathSaveInto", "nextColumnValues", "selectionValue", "selectionSaveInto"],
        "eventhistorylistfield" => &["label", "labelPosition", "instructions", "helpTooltip", "emptyListMessage", "eventData", "eventStyle", "formatTimestamp", "displayUser", "displayUserColorScheme", "previewListPageSize", "pageSize", "showWhen", "refreshAlways", "refreshAfter", "refreshInterval", "refreshOnReferencedVarChange", "refreshOnVarChange", "userFilters", "eventFilters", "collapseDetailsByDefault", "showSearchBox", "showReverseSortButton"],
        "eventhistorylist" => &["recordType", "identifier", "label", "labelPosition", "instructions", "showWhen", "recordIdentifier", "operations", "actors", "pagingInfo", "changedFields", "eventData"],
        "documentbrowserfieldcolumns" | "documentandfolderbrowserfieldcolumns" => &["label", "labelPosition", "instructions", "helpTooltip", "rootFolder", "navigationValue", "navigationSaveInto", "selectionValue", "selectionSaveInto", "showWhen", "readOnly", "height", "accessibilityText"],
        "folderbrowserfieldcolumns" => &["label", "labelPosition", "instructions", "helpTooltip", "rootFolder", "navigationValue", "navigationSaveInto", "selectionValue", "selectionSaveInto", "readOnly", "showWhen", "height", "accessibilityText"],
        "userbrowserfieldcolumns" | "userandgroupbrowserfieldcolumns" => &["label", "labelPosition", "instructions", "helpTooltip", "rootGroup", "pathValue", "pathSaveInto", "selectionValue", "selectionSaveInto", "readOnly", "height", "accessibilityText", "showWhen"],
        "groupbrowserfieldcolumns" => &["label", "labelPosition", "instructions", "helpTooltip", "rootGroup", "pathValue", "pathSaveInto", "selectionValue", "selectionSaveInto", "readOnly", "height", "hideUsers", "accessibilityText", "showWhen"],
        "orgchartfield" => &["label", "labelPosition", "instructions", "value", "saveInto", "showAllAncestors", "helpTooltip", "accessibilityText", "showWhen", "showTotalCounts"],
        "piechartfield" => &["label", "instructions", "series", "showDataLabels", "showTooltips", "showAsPercentage", "labelPosition", "helpTooltip", "accessibilityText", "showWhen", "colorScheme", "style", "seriesLabelStyle", "height", "data", "config", "refreshAlways", "refreshAfter", "refreshInterval", "refreshOnReferencedVarChange", "refreshOnVarChange", "allowImageDownload", "loadDataAsync", "allowLegendFiltering"],
        "scatterchartfield" => &["data", "label", "instructions", "xAxisTitle", "yAxisTitle", "xAxisMin", "xAxisMax", "yAxisMin", "yAxisMax", "referenceLines", "showDataLabels", "showLegend", "showTooltips"],
        "chartreferenceline" => &["label", "value", "showWhen", "color", "style"],
        "richtextitem" => &["text", "style", "size", "color", "link"],
        "columnslayout" => &["columns", "alignVertical", "showWhen", "marginBelow", "stackWhen", "showDividers", "spacing", "marginAbove"],
        "sidebysidelayout" => &["items", "alignVertical", "showWhen", "spacing", "marginBelow", "stackWhen", "marginAbove"],
        "formlayout" => &["titleBar", "isTitleBarFixed", "showTitleBarDivider", "backgroundColor", "showWhen", "contents", "contentsWidth", "focusOnFirstInput", "buttons", "isButtonFooterFixed", "showButtonDivider", "validations", "validationGroup"],
        "panelayout" => &["panes", "showWhen", "showPaneDividers", "focusOnFirstInput"],
        "pane" => &["contents", "width", "backgroundColor", "showWhen", "padding", "accessibilityText", "focusOnFirstInput"],
        "headercontentlayout" => &["header", "contents", "contentsWidth", "showWhen", "backgroundColor", "contentsPadding", "isHeaderFixed", "footer", "focusOnFirstInput"],
        "wizardlayout" => &["titleBar", "isTitleBarFixed", "showTitleBarDivider", "backgroundColor", "style", "showWhen", "steps", "contentsWidth", "showStepHeadings", "focusOnFirstInput", "primaryButtons", "secondaryButtons", "showButtonDivider", "isButtonFooterFixed"],
        "sidebartemplate" | "headertemplatesidebar" => &["title", "secondaryText", "titleColor", "secondaryTextColor", "backgroundColor", "image", "imageSize", "width", "additionalContents"],
        "headertemplatesimple" => &["title", "secondaryText"],
        "richtextbulletedlist" | "richtextnumberedlist" => &["items", "showWhen"],
        "richtextlistitem" => &["text", "nestedList", "showWhen"],
        "headertemplatefull" => &["title", "secondaryText", "titleColor", "secondaryTextColor", "backgroundColor", "stampIcon", "stampColor"],
        "billboardlayout" => &["backgroundMedia", "backgroundColor", "showWhen", "height", "marginBelow", "overlay", "accessibilityText", "marginAbove", "backgroundMediaPositionHorizontal", "backgroundMediaPositionVertical"],
        "baroverlay" => &["position", "contents", "showWhen", "style", "padding"],
        "columnoverlay" => &["alignVertical", "position", "width", "contents", "showWhen", "style", "padding"],
        "fulloverlay" => &["alignVertical", "contents", "showWhen", "style", "padding"],
        "columnlayout" => &["contents", "width", "showWhen"],
        "richtextimage" => &["image", "altText", "caption", "size", "link"],
        "webimage" => &["source", "altText", "caption", "link", "showWhen"],
        "userimage" => &["user", "altText", "caption", "link", "showWhen", "backgroundColor"],
        "iconindicator" => &["icon"],
        "iconnewsevent" => &["icon", "color"],
        "richtexticon" => &["icon", "altText", "caption", "size", "color", "link", "linkStyle", "showWhen"],
        "webcontentfield" => &["label", "labelPosition", "instructions", "helpTooltip", "showWhen", "source", "showBorder", "height", "altText", "disabled", "accessibilityText", "marginAbove", "marginBelow"],
        "newsentrylink" => &["label", "entry", "showWhen"],
        "headertemplateimage" => &["title", "secondaryText", "titleColor", "secondaryTextColor", "backgroundColor", "image", "imageSize"],
        "webvideo" => &["source", "altText", "caption", "showWhen"],
        "videofield" => &["label", "labelPosition", "instructions", "videos", "size", "align", "showWhen"],
        "fileuploadfield" => &["label", "labelPosition", "helpTooltip", "placeholder", "instructions", "value", "saveInto", "target", "fileNames", "fileDescriptions", "showWhen", "required", "requiredMessage", "validations", "validationGroup", "maxSelections", "disabled", "showVirusScanMessage", "documentActions", "uploadMethods", "accessibilityText", "marginAbove", "marginBelow", "showBorder", "dropZoneStyle", "buttonDisplay", "buttonStyle", "buttonColor", "buttonSize"],
        "signaturefield" => &["label", "labelPosition", "helpTooltip", "instructions", "value", "saveInto", "target", "fileName", "fileDescription", "showWhen", "required", "requiredMessage", "validationGroup", "disabled", "readOnly", "accessibilityText", "marginAbove", "marginBelow", "buttonStyle", "buttonColor", "buttonSize"],
        "datefield" => &["label", "instructions", "required", "readOnly", "disabled", "value", "validations", "saveInto", "validationGroup", "requiredMessage", "align", "labelPosition", "helpTooltip", "accessibilityText", "showWhen", "marginAbove", "marginBelow"],
        "datetimefield" => &["label", "instructions", "required", "readOnly", "disabled", "value", "validations", "saveInto", "validationGroup", "requiredMessage", "labelPosition", "helpTooltip", "accessibilityText", "showWhen", "marginAbove", "marginBelow"],
        "dropdownfield" => &["label", "labelPosition", "instructions", "required", "disabled", "choiceLabels", "choiceValues", "placeholder", "value", "validations", "saveInto", "validationGroup", "requiredMessage", "helpTooltip", "accessibilityText", "showWhen", "searchDisplay", "data", "sort", "marginAbove", "marginBelow"],
        "multipledropdownfield" => &["label", "instructions", "required", "disabled", "placeholder", "choiceLabels", "choiceValues", "value", "validations", "saveInto", "validationGroup", "requiredMessage", "labelPosition", "helpTooltip", "accessibilityText", "showWhen", "searchDisplay", "data", "sort", "marginAbove", "marginBelow"],
        "tagfield" => &["label", "labelPosition", "instructions", "helpTooltip", "tags", "align", "accessibilityText", "size", "showWhen", "marginAbove", "marginBelow"],
        "tagitem" => &["text", "backgroundColor", "textColor", "tooltip", "showWhen", "link", "showBorder", "borderColor", "icon", "iconPosition"],
        "stampfield" => &["label", "labelPosition", "instructions", "helpTooltip", "icon", "text", "backgroundColor", "contentColor", "size", "align", "tooltip", "showWhen", "accessibilityText", "link", "marginAbove", "marginBelow", "shape"],
        "progressbarfield" => &["label", "instructions", "percentage", "labelPosition", "helpTooltip", "accessibilityText", "color", "showWhen", "style", "showPercentage", "marginAbove", "marginBelow"],
        "milestonefield" => &["label", "instructions", "steps", "links", "active", "labelPosition", "helpTooltip", "showWhen", "orientation", "accessibilityText", "color", "marginAbove", "marginBelow", "stepStyle"],
        "gaugefield" => &["label", "labelPosition", "instructions", "helpTooltip", "percentage", "primaryText", "secondaryText", "color", "size", "align", "accessibilityText", "showWhen", "tooltip", "marginAbove", "marginBelow"],
        "gaugefraction" => &["denominator"],
        "gaugeicon" => &["icon", "altText", "color"],
        "sidebysideitem" => &["item", "width", "showWhen"],
        "cardlayout" => &["contents", "link", "height", "style", "showBorder", "showShadow", "tooltip", "showWhen", "marginBelow", "accessibilityText", "padding", "shape", "marginAbove", "decorativeBarPosition", "decorativeBarColor", "borderColor", "borderWeight"],
        "imagefield" => &["label", "labelPosition", "instructions", "helpTooltip", "images", "showWhen", "size", "isThumbnail", "style", "align", "accessibilityText", "marginAbove", "marginBelow"],
        "documentviewerfield" => &["label", "labelPosition", "instructions", "helpTooltip", "document", "showWhen", "height", "altText", "disabled", "accessibilityText", "marginAbove", "marginBelow", "initialPageDisplay", "highlightedText"],
        "recordactionitem" => &["action", "identifier", "showWhen"],
        "recordactionfield" => &["actions", "style", "display", "openActionsIn", "align", "accessibilityText", "showWhen", "securityOnDemand"],
        "submitlink" => &["label", "value", "saveInto", "validate", "validationGroup", "showWhen"],
        "startprocesslink" => &["label", "processModel", "processParameters", "bannerMessage", "showWhen"],
        "documentimage" => &["document", "altText", "caption", "link", "showWhen"],
        "documentdownloadlink" => &["label", "document", "showWhen"],
        "validationmessage" => &["message", "validateAfter"],
        "safelink" => &["uri", "label"],
        "userrecordlink" => &["label", "user", "view", "showWhen", "openLinkIn", "targetLocation"],
        "dynamiclink" => &["label", "value", "saveInto"],
        "cardchoicefield" => &["label", "labelPosition", "instructions", "helpTooltip", "data", "sort", "cardTemplate", "value", "saveInto", "maxSelections", "align", "showShadow", "required", "requiredMessage", "disabled", "validations", "validationGroup", "showWhen", "accessibilityText", "spacing", "marginAbove", "marginBelow"],
        "cardtemplatetile" | "cardtemplatebartextstacked" | "cardtemplatebartextjustified" => &["id", "primaryText", "secondaryText", "icon", "iconColor", "iconAltText", "tooltip", "showWhen"],
        "timedisplayfield" => &["label", "instructions", "value", "labelPosition", "helpTooltip", "accessibilityText", "showWhen"],
        "textfield" => &["label", "instructions", "required", "readOnly", "disabled", "value", "validations", "saveInto", "refreshAfter", "validationGroup", "requiredMessage", "align", "labelPosition", "placeholder", "helpTooltip", "masked", "accessibilityText", "showWhen", "inputPurpose", "characterLimit", "showCharacterCount", "marginAbove", "marginBelow"],
        _ => &["label"],
    }
}
const LAZY_ARGS: &[&str] = &["saveinto", "pathsaveinto", "navigationsaveinto", "selectionsaveinto", "onsuccess", "onerror", "onincomplete", "recaptchasaveinto", "pagingsaveinto", "selectionvaluesaveinto"];

/// Smart service functions that Appian has published under numbered names.
const VERSIONED: &[&str] = &["startProcess", "writeRecords", "deleteRecords", "writeToDataStoreEntity", "writeToMultipleDataStoreEntities", "deleteFromDataStoreEntities", "queryEntity", "queryRecordType", "queryRecordByIdentifier"];
pub fn component_name(lc: &str) -> Option<&'static str> { COMPONENTS.iter().copied().find(|c| c.eq_ignore_ascii_case(lc)) }
pub fn builder(lc: &str) -> Option<(&'static str, &'static [&'static str])> { BUILDERS.iter().copied().find(|c| c.0.eq_ignore_ascii_case(lc)) }

/// Removes the platform prefix and version suffix: `SYSTEM_SYSRULES_textField_v1` is `textField`.
/// Newer versions write `urn:appian:function:v1:a:update`, sometimes with `?okey=a!itsOtherName`.
pub fn sysrule(id: &str) -> Option<&str> {
    if let Some(n) = id.strip_prefix("urn:appian:function:v1:a:") { return Some(match n.split_once("?okey=a!") { Some((_, o)) => o, None => crate::parser::unversioned(n.split('?').next().unwrap_or(n)) }) }
    let n = id.strip_prefix("SYSTEM_SYSRULES_")?;
    let n = match n.rfind("_v") { Some(i) if n[i + 2..].chars().all(|c| c.is_ascii_digit()) && i + 2 < n.len() => &n[..i], _ => n };
    let n = crate::parser::unversioned(n);
    // Some versions add a bare number instead, like startProcess3. Drop it only for names Papillon knows.
    let base = n.trim_end_matches(|c: char| c.is_ascii_digit());
    Some(if base.len() < n.len() && (component_name(base).is_some() || builder(base).is_some() || VERSIONED.iter().any(|v| v.eq_ignore_ascii_case(base))) { base } else { n })
}

/// Whether an expression is a single a!measure(), which is how a custom field that aggregates related records is kept.
pub fn is_measure(e: &Arc<Expr>) -> bool {
    matches!(&e.kind, ExprKind::Call(f, _) if match &f.kind { ExprKind::Ref(id) => sysrule(id).is_some_and(|n| n.eq_ignore_ascii_case("measure")), ExprKind::Name(d, n) => format!("{d}!{n}").trim_start_matches('!').eq_ignore_ascii_case("a!measure"), _ => false })
}

impl<'h> Ctx<'h> {
    pub fn new(host: &'h dyn Host) -> Self { Ctx { profile: None, host, ui: Default::default(), depth: Cell::new(0), steps: Cell::new(0), decryptions: Cell::new(0), page_width: None, now_ms: chrono::Utc::now().timestamp_millis(), next_refresh: Cell::new(None), record_action: false, saved_preview: Cell::new(false), check_timers: true, responsive: Cell::new(false), saving: Cell::new(false) } }
    pub fn with_state(host: &'h dyn Host, ui: UiState) -> Self { let c = Self::new(host); *c.ui.borrow_mut() = ui; c }
    /// A bounded preorder trace for one designer render. Disabled contexts
    /// allocate no samples and read no extra clocks.
    pub fn start_profile(&mut self) { self.profile = Some(Default::default()); }
    pub fn finish_profile(&mut self) -> Option<J> {
        let p = self.profile.take()?.into_inner();
        Some(json!({"calls":p.calls,"truncated":p.truncated}))
    }
    fn timed<T>(&self, kind: &str, name: &str, run: impl FnOnce() -> T) -> T {
        let Some(profile) = &self.profile else { return run() };
        let mut p = profile.borrow_mut();
        let i = p.calls.len();
        if i >= 2000 {
            p.truncated = true;
            drop(p);
            return run()
        }
        let depth = p.depth;
        p.calls.push(json!({"kind":kind,"name":name,"depth":depth}));
        p.depth += 1;
        drop(p);
        let start = std::time::Instant::now();
        let result = run();
        let ms = start.elapsed().as_secs_f64() * 1000.;
        let mut p = profile.borrow_mut();
        p.depth -= 1;
        p.calls[i]["ms"] = json!(ms);
        result
    }
    /// Runs source text with the given variables.
    pub fn run(&self, src: &str, env: &Env) -> Result<Value> { self.eval(&crate::parse(src)?, env) }

    /// Counts costly built-in work, such as one regular expression search, against the step budget.
    /// Whether evaluation stopped because of too much work.
    pub fn spent(&self) -> bool { self.steps.get() > 20_000_000 }
    pub(crate) fn charge(&self, steps: u64) -> Result<()> {
        self.steps.set(self.steps.get().saturating_add(steps));
        if self.steps.get() > 20_000_000 { return Err(ExprError::new("This expression did too much work and was stopped")) }
        Ok(())
    }

    pub fn eval(&self, e: &Arc<Expr>, env: &Env) -> Result<Value> {
        self.steps.set(self.steps.get() + 1);
        if self.steps.get() > 20_000_000 { return Err(ExprError::at("This expression did too much work and was stopped", e.span)); }
        if self.depth.get() > 400 { return Err(ExprError::at("Rules are nested too deeply. A rule may be calling itself", e.span)); }
        self.depth.set(self.depth.get() + 1);
        let r = self.eval_inner(e, env);
        self.depth.set(self.depth.get() - 1);
        r.map_err(|mut x| { if x.span.is_none() { x.span = Some(e.span); } x })
    }

    fn eval_inner(&self, e: &Arc<Expr>, env: &Env) -> Result<Value> {
        Ok(match &e.kind {
            ExprKind::Lit(v) => v.clone(),
            ExprKind::Blank => return Err(ExprError::new("_ only works as a function argument")),
            ExprKind::List(v) => {
                let mut out = Vec::with_capacity(v.len());
                for x in v { match self.eval(x, env)? { Value::List(l) => out.extend(l.iter().cloned()), x => out.push(x) } }
                let v = Value::list(out);
                v.check_nesting()?;
                v
            }
            ExprKind::Dict(v) => {
                let mut f = Fields::new();
                for (k, x) in v { f.insert(self.key_name(k), self.eval(x, env)?); }
                let v = Value::map(f);
                v.check_nesting()?;
                v
            }
            ExprKind::Ref(id) => self.resolve_ref(id)?,
            ExprKind::Name(d, n) => self.resolve_name(d, n, env)?,
            ExprKind::Neg(a) => map1(&self.eval(a, env)?, &|v| Ok(match v { Value::Null => Value::Null, Value::Int(i) => Value::Int(-i), Value::Interval(ms) => ms.checked_neg().map_or(Value::Null, Value::Interval), v => Value::Dec(-num(v)?) }))?,
            ExprKind::Percent(a) => map1(&self.eval(a, env)?, &|v| Ok(if v.is_null() { Value::Null } else { Value::Dec(num(v)? / 100.0) }))?,
            ExprKind::Bin("<<", ..) => Value::Null, // a save; it runs from saveInto
            ExprKind::Bin(op, a, b) => self.binary(op, &self.eval(a, env)?, &self.eval(b, env)?)?,
            ExprKind::Dot(a, n) => {
                if let Some((d, r)) = record_chain(e) { if let Some(v) = self.host.name_ref(&d, &r) { return Ok(v); } }
                get_field(&self.eval(a, env)?, n)?
            }
            ExprKind::Index(a, i) => { let v = self.eval(a, env)?; self.index(&v, &self.eval(i, env)?)? }
            ExprKind::Call(c, args) => {
                let v = self.call(e, c, args, env)?;
                v.check_nesting()?;
                v
            }
        })
    }

    /// Dictionary keys written as record fields become the field's name.
    fn key_name(&self, k: &str) -> String {
        if k.starts_with("urn:appian:record-") { return self.host.stored_ref(k).and_then(|v| if let Value::Obj(o) = v { self.host.field_path(&o.id)?.pop() } else { None }).unwrap_or_else(|| k.to_string()); }
        if !k.to_lowercase().starts_with("recordtype!") { return k.to_string(); }
        self.host.name_ref("recordtype", &k[11..]).and_then(|v| if let Value::Obj(o) = v { self.host.field_path(&o.id)?.pop() } else { None }).unwrap_or_else(|| k.to_string())
    }

    fn resolve_ref(&self, id: &str) -> Result<Value> {
        if let Some(r) = self.host.rule_by_id(id) {
            return Ok(match &r.body { Body::Const(v) => v.clone(), _ => Value::Func(Arc::new(Closure::Rule(r.uuid.clone()))) });
        }
        if let Some(n) = sysrule(id) { return Ok(Value::Func(Arc::new(Closure::Builtin(format!("a!{}", n.to_lowercase()))))); }
        self.host.stored_ref(id).ok_or_else(|| ExprError::new(format!("This refers to an object that isn't here: {id}")))
    }

    fn resolve_name(&self, d: &str, n: &str, env: &Env) -> Result<Value> {
        match d {
            "rule" | "cons" => {
                let r = self.host.rule_by_name(n).ok_or_else(|| ExprError::new(format!("There is no {} named {n}", if d == "cons" { "constant" } else { "rule" })))?;
                Ok(match &r.body { Body::Const(v) => v.clone(), _ => Value::Func(Arc::new(Closure::Rule(r.uuid.clone()))) })
            }
            "fn" | "a" => Ok(Value::Func(Arc::new(Closure::Builtin(if d == "a" { format!("a!{}", n.to_lowercase()) } else { n.to_lowercase() })))),
            _ => {
                if let Some(b) = env.get(d, n) { return Ok(b.value); }
                if let Some(v) = self.host.name_ref(d, n) { return Ok(v); }
                if d.is_empty() {
                    if functions::known(&n.to_lowercase()) { return Ok(Value::Func(Arc::new(Closure::Builtin(n.to_lowercase())))); }
                    if let Some(r) = self.host.rule_by_name(n) { return Ok(match &r.body { Body::Const(v) => v.clone(), _ => Value::Func(Arc::new(Closure::Rule(r.uuid.clone()))) }); }
                }
                Err(ExprError::new(undefined(d, n)))
            }
        }
    }

    pub fn index(&self, v: &Value, i: &Value) -> Result<Value> {
        match i {
            Value::List(ix) => Ok(Value::list(ix.iter().map(|i| self.index(v, i)).collect::<Result<Vec<_>>>()?)),
            Value::Obj(o) if o.kind.starts_with("record") => {
                let path = self.host.field_path(&o.id).ok_or_else(|| ExprError::new("This record field no longer exists"))?;
                let mut cur = v.clone();
                for p in path { cur = match &cur { Value::Null => Value::Null, c => soft_field(c, &p) }; }
                Ok(cur)
            }
            Value::Text(t) => get_field(v, t),
            _ => {
                let n = i.int().ok_or_else(|| ExprError::new("An index must be a number or a field name"))?;
                match v {
                    Value::List(l) => usize::try_from(n).ok().and_then(|n| l.get(n.checked_sub(1)?)).cloned().ok_or_else(|| ExprError::new(format!("There is no item {n}: the list has {}", l.len()))),
                    Value::Null => Ok(Value::Null),
                    x if n == 1 => Ok(x.clone()),
                    _ => Err(ExprError::new(format!("There is no item {n}: this is a single value"))),
                }
            }
        }
    }

    fn call(&self, e: &Arc<Expr>, callee: &Arc<Expr>, args: &[Arg], env: &Env) -> Result<Value> {
        // `_` makes a partial function
        if args.iter().any(|a| matches!(a.value.kind, ExprKind::Blank)) {
            let f = self.eval(callee, env)?;
            let mut given = vec![];
            let order: Vec<String> = match &f { Value::Func(c) => match &**c { Closure::Rule(id) => self.host.rule_by_id(id).map(|r| r.params.iter().map(|p| p.0.to_lowercase()).collect()).unwrap_or_default(), _ => vec![] }, _ => vec![] };
            for (i, a) in args.iter().enumerate() {
                let v = if matches!(a.value.kind, ExprKind::Blank) { None } else { Some(self.eval(&a.value, env)?) };
                let at = a.name.as_ref().and_then(|n| { let n = crate::parser::split_name(n).1.to_lowercase(); order.iter().position(|o| *o == n) }).unwrap_or(i);
                while given.len() <= at { given.push(Some(Value::Null)); }
                given[at] = v;
            }
            return Ok(Value::Func(Arc::new(Closure::Partial(f, given))));
        }
        let name = match &callee.kind {
            ExprKind::Name(d, n) if d == "a" => Some(format!("a!{}", n.to_lowercase())),
            ExprKind::Name(d, n) if d == "fn" || (d.is_empty() && (functions::known(&n.to_lowercase()) || special(&n.to_lowercase()))) => Some(n.to_lowercase()),
            ExprKind::Ref(id) => sysrule(id).map(|n| format!("a!{}", n.to_lowercase())),
            _ => None,
        };
        if let Some(n) = name { return self.call_named(e, &n, args, env); }
        // type!X(field: value) builds a typed value
        if let ExprKind::Name(d, _) = &callee.kind {
            if d == "type" || d == "recordtype" {
                let t = self.eval(callee, env)?;
                let id = if let Value::Obj(o) = &t { o.id.clone() } else { t.to_text() };
                let mut f = Fields::new();
                let fields = if d == "type" { self.host.type_fields(&id) } else { vec![] };
                for (i, a) in args.iter().enumerate() {
                    if fields.is_empty() {
                        if let Some(n) = &a.name { f.insert(self.key_name(n), self.eval(&a.value, env)?); }
                        continue;
                    }
                    let field = match &a.name {
                        Some(n) => fields.iter().find(|(name, _)| name.eq_ignore_ascii_case(n)),
                        None => fields.get(i),
                    };
                    let (name, ty) = field.ok_or_else(|| ExprError::new(format!("Unknown field in {id} at argument {}", i + 1)))?;
                    let value = self.eval(&a.value, env)?;
                    if matches!(value, Value::List(_)) && !ty.ends_with("?list") && !ty.ends_with("[]") && !crate::eval::any_type(ty) {
                        return Err(ExprError::new(format!("{name} in {id} needs a single value")));
                    }
                    if f.insert(name.clone(), self.cast_field(&value, ty, 0)?).is_some() {
                        return Err(ExprError::new(format!("Duplicate field {name} in {id}")));
                    }
                }
                return Ok(Value::Typed(Arc::from(id), Arc::new(f)));
            }
            if d.is_empty() || d == "rule" || d == "cons" {
                if let ExprKind::Name(_, n) = &callee.kind {
                    // An input named `document` must not hide the document() function
                    if env.get(d, n).is_none_or(|b| d.is_empty() && !matches!(b.value, Value::Func(_))) && self.host.rule_by_name(n).is_none() {
                        if d.is_empty() {
                            if let Some(v) = self.plugin(e,&n.to_lowercase(),args,env)? { return Ok(v) }
                        }
                        if d.is_empty() && self.host.plugin_rule(&n.to_lowercase()).is_some() {
                            let (mut pos, mut named) = (vec![], Fields::new());
                            for a in args { let v = self.eval(&a.value, env)?; match &a.name { Some(k) => { named.insert(crate::parser::split_name(k).1, v); } None => pos.push(v) } }
                            return crate::functions::call(self, &n.to_lowercase(), pos, named, env);
                        }
                        if d.is_empty() {
                            let vals = args.iter().map(|a| self.eval(&a.value, env)).collect::<Result<Vec<_>>>()?;
                            if let Some(r) = self.host.system(&n.to_lowercase(), &vals) { return r; }
                        }
                        return Err(ExprError::at(format!("There is no function or rule named {n}"), callee.span));
                    }
                }
            }
        }
        if let ExprKind::Ref(id) = &callee.kind {
            if self.host.rule_by_id(id).is_none() && id.contains("record-type") {
                let t = self.resolve_ref(id)?;
                let mut f = Fields::new();
                for a in args { if let Some(n) = &a.name { f.insert(self.key_name(n), self.eval(&a.value, env)?); } }
                return Ok(Value::Typed(Arc::from(if let Value::Obj(o) = &t { o.id.as_str() } else { "" }), Arc::new(f)));
            }
        }
        let f = self.eval(callee, env)?;
        if let Value::Func(c) = &f {
            if let Closure::Rule(id) = &**c {
                let r = self.host.rule_by_id(id).ok_or_else(|| ExprError::new("This rule no longer exists"))?;
                return self.call_rule_expr(&r, args, env, e.id, matches!(callee.kind, ExprKind::Ref(_)));
            }
        }
        let vals = args.iter().map(|a| self.eval(&a.value, env)).collect::<Result<Vec<_>>>()?;
        self.apply(&f, vals, env)
    }

    fn rule_body(&self, id: &str, body: &Arc<Expr>, env: &Env) -> Result<Value> {
        #[cfg(not(target_arch = "wasm32"))]
        let start = std::time::Instant::now();
        let value = self.host.eval_rule(id, &mut || self.eval(body, env));
        #[cfg(not(target_arch = "wasm32"))]
        self.host.rule_time(id, start.elapsed());
        value
    }

    fn call_rule_expr(&self, r: &Arc<RuleDef>, args: &[Arg], env: &Env, id: u32, stored: bool) -> Result<Value> {
        let inner = env.isolated(&format!("{id}"));
        for (p, t) in &r.params { let _ = t; inner.set("ri", p, Value::Null); }
        let mut native = Fields::new();
        let (mut success, mut failure) = (None, None);
        for (i, a) in args.iter().enumerate() {
            let pname = match &a.name { Some(n) => crate::parser::split_name(n).1, None => r.params.get(i).map(|p| p.0.clone()).ok_or_else(|| ExprError::new(format!("{} takes {} inputs, but more were given", r.name, r.params.len())))? };
            // Integration callbacks are saves in the caller's scope. Never evaluate
            // them as inputs or shadow an actual parameter with the same name.
            if matches!(r.body, Body::Native) && a.name.is_some()
                && !r.params.iter().any(|p| p.0.eq_ignore_ascii_case(&pname)) {
                let hook = match pname.to_ascii_lowercase().as_str() {
                    "onsuccess" => Some(&mut success), "onerror" => Some(&mut failure), _ => None,
                };
                if let Some(slot) = hook {
                    if !self.saving.get() { return Err(ExprError::at(format!("{pname} must be used in saveInto"), a.value.span)) }
                    if slot.replace(&a.value).is_some() { return Err(ExprError::at(format!("Duplicate {pname}"), a.value.span)) }
                    continue
                }
            }
            let Some((pname, ty)) = r.params.iter().find(|p| p.0.eq_ignore_ascii_case(&pname)) else {
                // Older callers can still pass a removed interface input.
                if (stored || self.saved_preview.get()) && r.kind == "interface" && a.name.is_some() { continue }
                return Err(ExprError::at(format!("{} has no input named {pname}", r.name), a.value.span))
            };
            let target = self.target_of(&a.value, env).unwrap_or(None).map(|mut t| {
                if t.path.is_empty() && Value::encrypted_type(ty) { t.ty = Some(Arc::from(ty.as_str())); }
                if t.path.is_empty() && t.ty.is_none() { t.ty = self.structure(ty) }
                t
            });
            // A save list can't be evaluated as a value; keep it for later.
            let v = if is_save(&a.value) || ty.ends_with("Save?list") || ty.ends_with("}Save") { Value::Null } else { self.eval(&a.value, env)? };
            let v = if ty.is_empty() { v } else { self.shape(v.coerce(ty)?, ty) };
            native.insert(pname.clone(), v.clone());
            inner.bind("ri", pname, Binding { value: v, target, origin: Some((a.value.clone(), env.clone())) });
        }
        match &r.body {
            Body::Const(v) => Ok(v.clone()),
            Body::Native => {
                // Integrations return success:false for remote failures. Host errors must abort the save.
                let response = self.timed("rule", &r.name, || self.host.native(r, &native, self.saving.get()))?;
                let hook = if matches!(response.field("success"), Some(Value::Bool(false))) { failure } else { success };
                if let Some(expr) = hook {
                    let scope = env.child("");
                    for key in ["result", "error"] { scope.set("fv", key, response.field(key).cloned().unwrap_or(Value::Null)) }
                    // In a Web API, a!httpResponse in the hook is the answer
                    if crate::functions::returns_value(expr) { return self.eval(expr, &scope) }
                    self.exec_saves(expr, &scope, &response)?;
                }
                Ok(response)
            }
            Body::Expr(b) => self.timed("rule", &r.name, || self.rule_body(&r.uuid, b, &inner)).map_err(|x| ExprError { message: if x.message.contains(" [in ") { x.message } else { format!("{} [in {}]", x.message, r.name) }, span: Some((0, 0)) }).map_err(|mut x| { x.span = None; x }),
        }
    }

    /// Calls a function value with ready-made arguments.
    pub fn apply(&self, f: &Value, args: Vec<Value>, env: &Env) -> Result<Value> {
        // Loops such as reduce call this directly, so a value they build is checked at each step
        let v = self.apply_once(f, args, env)?;
        v.check_nesting()?;
        Ok(v)
    }
    fn apply_once(&self, f: &Value, args: Vec<Value>, env: &Env) -> Result<Value> {
        let Value::Func(c) = f else { return Err(ExprError::new(format!("{} is not a function", f.type_name()))) };
        match &**c {
            Closure::Rule(id) => {
                let r = self.host.rule_by_id(id).ok_or_else(|| ExprError::new("This rule no longer exists"))?;
                let inner = env.isolated(&r.uuid);
                let mut native = Fields::new();
                for (i, (p, t)) in r.params.iter().enumerate() {
                    let v = args.get(i).cloned().unwrap_or(Value::Null);
                    let v = if t.is_empty() { v } else { self.shape(v.coerce(t)?, t) };
                    native.insert(p.clone(), v.clone());
                    inner.set("ri", p, v);
                }
                match &r.body { Body::Const(v) => Ok(v.clone()), Body::Native => self.timed("rule", &r.name, || self.host.native(&r, &native, self.saving.get())), Body::Expr(b) => self.timed("rule", &r.name, || self.rule_body(&r.uuid, b, &inner)) }
            }
            Closure::Builtin(n) => {
                let a: Vec<Arg> = args.into_iter().map(|v| Arg { name: None, value: lit(v) }).collect();
                self.call_named(&lit(Value::Null), n, &a, env)
            }
            Closure::Partial(f, given) => {
                let mut it = args.into_iter();
                let mut full: Vec<Value> = given.iter().map(|g| g.clone().unwrap_or_else(|| it.next().unwrap_or(Value::Null))).collect();
                full.extend(it);
                self.apply_once(f, full, env)
            }
            Closure::Lazy(e, env) => self.eval(e, env),
        }
    }

    fn call_named(&self, e: &Arc<Expr>, n: &str, args: &[Arg], env: &Env) -> Result<Value> {
        let find = |name: &str, i: usize| args.iter().find(|a| a.name.as_ref().is_some_and(|x| x.eq_ignore_ascii_case(name))).or_else(|| args.get(i).filter(|a| a.name.is_none())).map(|a| &a.value);
        let ev = |name: &str, i: usize| find(name, i).map_or(Ok(Value::Null), |x| self.eval(x, env));
        // Reject unsupported settings before evaluating callbacks or starting a service.
        let unsupported: &[(&str, usize)] = match n {
            "a!createknowledgecenter" => &[("description", 1)],
            "a!subtractdatetime" => &[("useProcessCalendar", 7), ("processCalendarName", 8)],
            _ => &[],
        };
        for &(key, i) in unsupported {
            if find(key, i).is_some() { return Err(ExprError::new(format!("{n}() doesn't support {key}"))) }
        }
        match n {
            "if" => {
                let c = ev("condition", 0)?;
                // One condition picks a whole branch, also when a comparison made a list of it
                if let Some(l) = match &c { Value::List(l) if l.len() != 1 => Some(l), _ => None } {
                    if l.is_empty() { return Ok(Value::list(vec![])) }
                    let yes = if l.iter().any(Value::truthy) { ev("valueIfTrue", 1)? } else { Value::Null };
                    let no = if l.iter().all(Value::truthy) { Value::Null } else { ev("valueIfFalse", 2)? };
                    // A shorter branch advances only when selected.
                    let mut next = [0, 0];
                    return Ok(Value::list(l.iter().enumerate().map(|(i, c)| {
                        let b = usize::from(c.truthy());
                        let v = if b == 1 { &yes } else { &no };
                        let at = if matches!(v, Value::List(items) if items.len() < l.len()) { next[b] } else { i };
                        next[b] += 1;
                        pick(v, at)
                    }).collect()))
                }
                if c.truthy() { ev("valueIfTrue", 1) } else { ev("valueIfFalse", 2) }
            }
            "and" | "or" => {
                let stop = n == "or";
                // As in Appian, nulls in lists are left out, and so is empty text beside values of other types
                let (mut blank, mut others) = (false, false);
                for a in args {
                    let v = self.eval(&a.value, env)?;
                    if v.is_null() { if !stop { return Ok(Value::Bool(false)) } continue }
                    for v in v.flattened()? {
                        if v.is_null() { continue }
                        if matches!(&v, Value::Text(t) if t.is_empty()) { blank = true; continue }
                        others |= !matches!(v, Value::Text(_));
                        let truth = if v.fields().is_some_and(|m| m.is_empty()) { !stop } else { v.truthy() };
                        if truth == stop { return Ok(Value::Bool(stop)); }
                    }
                }
                Ok(Value::Bool(if blank && !others { stop } else { !stop }))
            }
            "choose" => {
                let key = ev("key", 0)?;
                if matches!(key, Value::List(_)) { return Err(ExprError::new("choose() needs a single key")) }
                let k = key.int().unwrap_or(0);
                find(&format!("choice{k}"), k.max(0) as usize).filter(|_| k > 0)
                    .map_or_else(|| Err(ExprError::new(format!("choose() has no choice number {k}"))), |x| self.eval(x, env))
            }
            "a!localvariables" | "load" | "with" => self.locals(e, n, args, env),
            "a!refreshvariable" => ev("value", 0),
            "a!foreach" => {
                let source = ev("items", 0)?;
                let rows = EachRows::new(&source);
                let Some(x) = find("expression", 1) else { return Ok(Value::list(vec![])) };
                let mut out = vec![];
                for (i, it) in rows.items.iter().enumerate() {
                    out.push(self.eval(x, &self.each_env(env, e.id, it.clone(), i, &rows, find("items", 0)))?);
                }
                Ok(Value::list(out))
            }
            "a!customfielddefaultvalue" => {
                let value = functions::custom_input(self, env, &ev("value", 0)?)?;
                if !value.is_empty() { return Ok(value) }
                for (i, arg) in args.iter().enumerate() {
                    if arg.name.as_ref().map_or(i > 0, |k| k.eq_ignore_ascii_case("default")) {
                        let v = functions::custom_input(self, env, &self.eval(&arg.value, env)?)?;
                        if !v.is_empty() { return Ok(v) }
                    }
                }
                Ok(Value::Null)
            }
            "a!customfieldmatch" => {
                if find("value", 0).is_none() { return Err(ExprError::new("a!customFieldMatch() needs a value")) }
                let default = args.iter().find(|a| a.name.as_deref().is_some_and(|k| k.eq_ignore_ascii_case("default")))
                    .ok_or_else(|| ExprError::new("a!customFieldMatch() needs a default"))?;
                let v = functions::custom_input(self, env, &ev("value", 0)?)?;
                let inner = env.child("");
                inner.set("fv", "value", v.clone());
                let input = |arg: &Arg| functions::custom_input(self, &inner, &self.eval(&arg.value, &inner)?);
                let mut hit = false;
                for arg in args {
                    match arg.name.as_deref().map(str::to_lowercase).as_deref() {
                        Some("equals") => {
                            let matches = |x: &Value| match (&v, x) {
                                (Value::Null, _) | (_, Value::Null) => v.is_null() && x.is_null(),
                                (Value::Text(a), Value::Text(b)) => a == b,
                                _ => compare(&v, x) == Some(Ordering::Equal),
                            };
                            hit = match input(arg)? {
                                Value::List(items) => items.iter().any(matches),
                                x => matches(&x),
                            };
                        }
                        Some("whentrue") => hit = input(arg)?.truthy(),
                        Some("then") if hit => return input(arg),
                        _ => {}
                    }
                }
                input(default)
            }
            "a!match" => {
                let v = ev("value", 0)?;
                let inner = env.child("");
                inner.set("fv", "value", v.clone());
                let mut hit = false;
                for a in args {
                    match a.name.as_deref().map(|s| s.to_lowercase()).as_deref() {
                        Some("equals") => { let t = self.eval(&a.value, &inner)?; hit = if t.items().len() > 1 { t.items().iter().any(|x| compare(x, &v) == Some(Ordering::Equal)) } else { compare(&t, &v) == Some(Ordering::Equal) }; }
                        Some("whentrue") => hit = self.eval(&a.value, &inner)?.truthy(),
                        Some("then") if hit => return self.eval(&a.value, &inner),
                        Some("default") => return self.eval(&a.value, &inner),
                        _ => {}
                    }
                }
                Err(ExprError::new("a!match() found no match and has no default"))
            }
            "a!save" => Ok(Value::Null),
            "a!decisiondesigner_cache" => ev("value", 2),
            "override_exception_appian_internal" => ev("value", 0),
            "a!dd_exr" => self.run_decision(&ev("decisionDefinition", 0)?, &ev("executionInputs", 1)?, env),
            _ if n.starts_with("a!dd_") => {
                let keys: &[&str] = &["value"];
                self.build(&n[2..], keys, args, env, &[])
            }
            "a!gridfield" | "a!recordgridfield" => self.timed("component", "gridField", || self.grid(e, args, env)),
            // An early form of a section: a label and columns, which later versions put in a columns layout
            "a!sectionlayoutcolumns" => {
                let mut v = self.build("sectionLayoutColumns", &["label", "columns", "validations", "validationGroup", "isCollapsible", "isInitiallyCollapsed"], args, env, &[])?;
                let Value::Map(f) = &mut v else { unreachable!() };
                let mut m = (**f).clone();
                let cols = m.shift_remove("columns").unwrap_or(Value::Null);
                m.insert("#t".into(), Value::text("sectionLayout"));
                m.insert("contents".into(), Value::map([("#t".to_string(), Value::text("columnsLayout")), ("columns".to_string(), cols)].into_iter().collect()));
                Ok(Value::map(m))
            }
            "a!gridcolumn" | "a!gridtextcolumn" | "a!gridimagecolumn" => self.timed("component", "gridColumn", || {
                // Keep the older three-argument shorthand for a positional value.
                let keys: &[&str] = if args.len() == 3 && args[2].name.is_none() { &["label", "sortField", "value"] }
                    else { &["label", "sortField", "helpTooltip", "value", "showWhen", "align", "width", "backgroundColor", "accessibilityText", "exportWhen"] };
                self.build("gridColumn", keys, args, env, &["value", "showwhen", "backgroundcolor", "data"])
            }),
            "a!executestoredprocedureforquery" | "a!executestoredprocedureonsave" => {
                let save = n.ends_with("onsave");
                if save && !self.saving.get() { return Err(ExprError::new("Execute the procedure in saveInto")) }
                // Indirect calls manufacture literal arguments. Only accept the designer's direct call.
                if !matches!(e.kind, ExprKind::Call(..)) || !matches!(find("procedureName", 1).map(|v| &v.kind), Some(ExprKind::Lit(Value::Text(_)))) {
                    return Err(ExprError::new("Use a literal procedureName in a direct call"))
                }
                let keys = ["dataSource", "procedureName", "inputs", "timeout", "autoCommit", "onSuccess", "onError"];
                let mut seen = BTreeSet::new();
                for (i, arg) in args.iter().enumerate() {
                    let slot = arg.name.as_ref().map_or(Some(i), |k| keys.iter().position(|x| x.eq_ignore_ascii_case(k)));
                    if !slot.is_some_and(|j| j < (if save { 7 } else { 5 }) && seen.insert(j)) {
                        return Err(ExprError::new("Unknown or repeated procedure argument"))
                    }
                }
                let v = self.build(n, &keys, args, env, &[])?;
                let fields = v.fields().unwrap();
                if save { functions::service(self, &n[2..], fields.clone(), env) }
                else {
                    Ok(self.timed("query", n, || self.host.service(&n[2..], fields)).unwrap_or_else(|e| Value::map([
                        ("success".into(), Value::Bool(false)), ("error".into(), Value::text(e.message))
                    ].into())))
                }
            }
            "a!queryrecordtype" | "a!queryentity" | "a!queryrecordbyidentifier" | "a!queryprocessanalytics" => {
                let keys: &[&str] = if n == "a!queryprocessanalytics" { &["report", "query", "contextGroups", "contextProcessIds", "contextProcessModels", "contextUsers"] } else if n == "a!queryentity" { &["entity", "query", "fetchTotalCount"] } else if n == "a!queryrecordtype" { &["recordType", "fields", "filters", "pagingInfo", "fetchTotalCount", "relatedRecordData"] } else { &["recordType", "identifier", "fields", "relatedRecordData"] };
                let v = self.build(n, keys, args, env, &[])?;
                let r = self.timed("query", n, || self.host.query(&n[2..], v.fields().unwrap()))?;
                if n == "a!queryrecordbyidentifier" { return Ok(r.rows.into_iter().next().unwrap_or(Value::Null)); }
                Ok(subset(r))
            }
            _ => {
                if let Some(s) = n.strip_prefix("a!") {
                    if let Some(c) = component_name(s) { return self.timed("component", c, || self.component(e, c, args, env)); }
                    if let Some((b, keys)) = builder(s) { return self.build(b, keys, args, env, &[]); }
                    if !functions::known(n) {
                        if let Some(v) = self.plugin(e,s,args,env)? { return Ok(v) }
                    }
                }
                let mut pos = vec![];
                let mut named = Fields::new();
                for a in args {
                    let lazy = a.name.as_ref().is_some_and(|x| LAZY_ARGS.contains(&x.to_lowercase().as_str()));
                    let v = if lazy { Value::Func(Arc::new(Closure::Lazy(a.value.clone(), env.clone()))) } else { self.eval(&a.value, env)? };
                    if let Some(k) = &a.name { named.insert(self.key_name(k), v) } else { pos.push(v); None };
                }
                functions::call(self, n, pos, named, env)
            }
        }
    }

    fn each_env(&self, env: &Env, id: u32, it: Value, i: usize, rows: &EachRows, items: Option<&Arc<Expr>>) -> Env {
        let count = rows.items.len();
        let inner = env.child(&format!("{id}.{}", rows.place(i)));
        // fv!item keeps a save target, so list items can be edited in place
        let target = items.and_then(|x| self.target_of(x, env).ok().flatten()).map(|mut t| {
            if rows.subset { t.path.push(Value::text("data")); }
            t.path.push(Value::Int(i as i64 + 1));
            t
        });
        inner.set("fv", "identifier", rows.ids.get(i).cloned().unwrap_or(Value::Null));
        inner.bind("fv", "item", Binding { value: it, target, origin: None });
        inner.set("fv", "index", Value::Int(i as i64 + 1));
        inner.set("fv", "isfirst", Value::Bool(i == 0));
        inner.set("fv", "islast", Value::Bool(i + 1 == count));
        inner.set("fv", "itemcount", Value::Int(count as i64));
        inner
    }

    fn locals(&self, e: &Arc<Expr>, n: &str, args: &[Arg], env: &Env) -> Result<Value> {
        let scope = format!("{}/L{}", env.0.path, e.id);
        let inner = env.child(&format!("L{}", e.id));
        let Some((body, decls)) = args.split_last() else { return Ok(Value::Null) };
        for a in decls {
            let (name, value) = match &a.name {
                Some(k) => (crate::parser::split_name(k).1, Some(&a.value)),
                None => match &a.value.kind { ExprKind::Name(_, k) => (k.clone(), None), _ => return Err(ExprError::at("Expected a variable such as local!name: value", a.value.span)) },
            };
            let key = name.to_lowercase();
            let refresh = value.and_then(|v| match &v.kind {
                ExprKind::Call(c, ra) => match &c.kind {
                    ExprKind::Name(d, f) if d == "a" && f.eq_ignore_ascii_case("refreshVariable") => Some(ra),
                    ExprKind::Ref(id) if sysrule(id).is_some_and(|s| s.eq_ignore_ascii_case("refreshVariable")) => Some(ra),
                    _ => None,
                },
                _ => None,
            });
            let option = |k: &str| refresh.and_then(|ra| ra.iter().find(|a| a.name.as_ref().is_some_and(|x| x.eq_ignore_ascii_case(k))));
            let flag = |k: &str, d: bool| option(k).map_or(Ok(d), |a| self.eval(&a.value, &inner).map(|v| v.truthy()));
            let always = n == "with" || flag("refreshAlways", false)?;
            let initializer = match refresh {
                Some(args) => args.iter().find(|a| a.name.as_ref().is_some_and(|k| k.eq_ignore_ascii_case("value")))
                    .or_else(|| args.first().filter(|a| a.name.is_none())).map(|a| &a.value),
                None => value,
            };
            let mut hash = if n == "load" || !flag("refreshOnReferencedVarChange", true)? { 1 } else { initializer.map_or(1, |v| self.deps_hash(v, &inner)) };
            if let Some(trigger) = option("refreshOnVarChange") {
                let mut h = std::collections::hash_map::DefaultHasher::new();
                (hash, self.eval(&trigger.value, &inner)?.to_storage().to_string()).hash(&mut h);
                hash = h.finish() | 1;
            }
            let after = option("refreshAfter").map(|a| self.eval(&a.value, &inner)).transpose()?;
            let action = self.record_action && after.is_some_and(|v| v.items().iter().any(|x| x.to_text().eq_ignore_ascii_case("RECORD_ACTION")));
            let interval = option("refreshInterval").map(|a| self.eval(&a.value, &inner)).transpose()?;
            let mut expired = false;
            if let Some(v) = interval.filter(|v| !v.is_null()) {
                let Some(minutes @ (0.5 | 1.0 | 2.0 | 5.0 | 10.0 | 30.0 | 60.0)) = v.num().filter(|_| matches!(v, Value::Int(_) | Value::Dec(_))) else {
                    return Err(ExprError::at("refreshInterval must be 0.5, 1, 2, 5, 10, 30 or 60 minutes", e.span))
                };
                let period = (minutes * 60000.0) as i64;
                let mut ui = self.ui.borrow_mut();
                let timer = ui.timers.entry((scope.clone(), key.clone())).or_insert((period, self.now_ms + period));
                expired = self.check_timers && timer.1 <= self.now_ms;
                if timer.0 != period || expired { *timer = (period, self.now_ms + period) }
                self.next_refresh.set(Some(self.next_refresh.get().map_or(timer.1, |d| d.min(timer.1))));
            } else if refresh.is_some() {
                self.ui.borrow_mut().timers.remove(&(scope.clone(), key.clone()));
            }
            // Normal dependency hashes are odd. Keep the export snapshot separate.
            if self.ui.borrow().recheck_queries && initializer.is_some_and(|v| crate::lint::may_query(v, self.host)) {
                hash &= !1;
            }
            let stored = self.ui.borrow().vars.get(&scope).and_then(|s| s.get(&key)).cloned();
            let v = match stored {
                Some((v, h)) if !always && !expired && !action && h == hash => v,
                _ => value.map_or(Ok(Value::Null), |x| self.eval(x, &inner))?,
            };
            self.ui.borrow_mut().vars.entry(scope.clone()).or_default().insert(key.clone(), (v.clone(), hash));
            inner.bind("local", &name, Binding { value: v, target: Some(Target { scope: scope.clone(), name: key, path: vec![], ty: None }), origin: None });
        }
        self.eval(&body.value, &inner)
    }

    /// A fingerprint of every variable an expression reads, used to decide when to recompute it.
    fn deps_hash(&self, e: &Arc<Expr>, env: &Env) -> u64 {
        let mut names = BTreeSet::new();
        walk(e, &mut |x| if let ExprKind::Name(d, n) = &x.kind { if matches!(d.as_str(), "local" | "ri" | "fv" | "pv" | "ac" | "rv" | "rf" | "") { names.insert((d.clone(), n.to_lowercase())); } });
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for (d, n) in names {
            let Some(b) = env.get(&d, &n) else { continue };
            if matches!(&b.value, Value::List(l) if l.len() >= 128) {
                (&d, &n).hash(&mut h);
                hash_dependency(&b.value, &mut h);
            } else { (&d, &n, b.value.to_storage().to_string()).hash(&mut h); }
        }
        h.finish() | 1
    }

    fn build(&self, name: &str, keys: &[&str], args: &[Arg], env: &Env, lazy: &[&str]) -> Result<Value> {
        let mut f = Fields::new();
        f.insert("#t".into(), Value::text(name));
        let mut keys = keys;
        for (i, a) in args.iter().enumerate() {
            let mut k = match &a.name {
                // This named parameter is shared by fields, layouts and buttons.
                Some(k) if k.eq_ignore_ascii_case("validationGroup") && component_name(name).is_some() => "validationGroup".into(),
                Some(k) => keys.iter().find(|x| x.eq_ignore_ascii_case(k)).map_or_else(|| k.clone(), |x| x.to_string()),
                None => keys.get(i).map_or_else(|| format!("arg{i}"), |k| k.to_string()),
            };
            let kl = k.to_lowercase();
            let v = if (name == "eventData" && matches!(kl.as_str(), "eventtypename" | "details" | "notificationurl")) || lazy.contains(&kl.as_str()) || kl == "formatvalue" || LAZY_ARGS.contains(&kl.as_str()) { Value::Func(Arc::new(Closure::Lazy(a.value.clone(), env.clone()))) } else { self.eval(&a.value, env)? };
            // Older calls put the function first. A record field first uses
            // the current measure order, including the fourth argument label.
            if name == "measure" && i == 0 && a.name.is_none() && matches!(&v, Value::Obj(o) if o.kind == "recordField") {
                keys = &["field", "function", "alias", "label", "filters", "formatValue"];
                k = "field".into();
            }
            if name == "gridLayout" && k == "rowOrderData" { f.insert("#order".into(), Value::Func(Arc::new(Closure::Lazy(a.value.clone(), env.clone())))); }
            f.insert(k, v);
        }
        Ok(Value::map(f))
    }
    /// Saves a new order of an editable grid's rows: `rowOrderData` in that order, with `rowOrderField` counting from 1.
    /// `order` has the present position of each row, from 0.
    pub fn reorder(&self, grid: &Value, order: &[usize]) -> Result<()> {
        let data = grid.field("rowOrderData").map(Value::items).unwrap_or_default();
        let mut each = order.to_vec();
        each.sort_unstable();
        if each.len() != data.len() || each.iter().enumerate().any(|(i, x)| i != *x) { return Err(ExprError::new("The rows of this grid don't match rowOrderData, so their order can't be saved")) }
        let path = match grid.field("rowOrderField") {
            None | Some(Value::Null) => vec![],
            Some(Value::Obj(o)) => self.host.field_path(&o.id).unwrap_or_default().into_iter().map(Value::text).collect(),
            Some(v) => vec![v.clone()],
        };
        let rows = order.iter().enumerate().map(|(n, &i)| if path.is_empty() { Ok(data[i].clone()) } else { set_path(&data[i], &path, &Value::Int(n as i64 + 1)) }).collect::<Result<_>>()?;
        if let Some(Value::Func(f)) = grid.field("#order") {
            if let Closure::Lazy(e, env) = &**f {
                if !matches!(self.target_of(e, env), Ok(Some(_))) { return Err(ExprError::new("rowOrderData has to be a variable or an input for the new order to be saved")) }
                self.exec_saves(e, env, &Value::list(rows))?;
            }
        }
        // Rows without an ID are selected by position, which moves with them
        let ids = grid.field("rows").map(Value::items).unwrap_or_default().iter().any(|r| r.field("id").is_some_and(|v| !v.is_null()));
        let picked = grid.field("selectionValue").map(Value::items).unwrap_or_default();
        if let (false, false, Some(Value::Func(f))) = (ids, picked.is_empty(), grid.field("selectionSaveInto")) {
            let moved = picked.iter().filter_map(|v| order.iter().position(|&i| Some(i as i64 + 1) == v.int())).map(|n| Value::Int(n as i64 + 1)).collect();
            if let Closure::Lazy(e, env) = &**f { self.exec_saves(e, env, &Value::list(moved))?; }
        }
        Ok(())
    }

    // Only manifest-bound values cross the frame boundary. Keep the closures in
    // this evaluation environment, just like a native field's saveInto.
    fn plugin(&self,e:&Arc<Expr>,name:&str,args:&[Arg],env:&Env) -> Result<Option<Value>> {
        let Some((revision,params)) = self.host.component_plugin(name)? else { return Ok(None) };
        let lookup = |key:&str| args.iter().find(|a| a.name.as_ref().is_some_and(|n| n.eq_ignore_ascii_case(key)));
        if let Some(show) = lookup("showWhen") {
            let visible = self.eval(&show.value,env)?;
            if !visible.is_null() && !visible.truthy() { return Ok(Some(Value::Null)) }
        }
        let mut f = Fields::new();
        f.insert("#t".into(),Value::text("pluginField"));
        f.insert("#id".into(),Value::text(format!("{}:{}:{revision}",env.0.path,e.id)));
        f.insert("#span".into(),Value::list(vec![Value::Int(e.span.0 as i64),Value::Int(e.span.1 as i64)]));
        f.insert("revision".into(),Value::text(revision));
        f.insert("rule".into(),Value::text(name));
        for key in ["label","instructions","readOnly","disabled","validations","validationGroup"] {
            if let Some(a) = lookup(key) { f.insert(key.into(),self.eval(&a.value,env)?); }
        }
        let mut inputs = json!({});
        for (key,category) in params.as_object().ok_or_else(|| ExprError::new("Invalid component parameters"))? {
            if category != "event" {
                let arg = if category=="input-output" { lookup(&format!("{key}Value")).or_else(|| lookup(key)) } else { lookup(key) };
                inputs[key] = match arg { Some(a) => self.eval(&a.value,env)?.to_plain_json(), None => J::Null };
            }
            if category != "input-only" {
                let save = lookup(&format!("{key}SaveInto"))
                    .or_else(|| if category=="event" {lookup(key)} else if key=="value" {lookup("saveInto")} else {None});
                if let Some(a) = save {
                    f.insert(format!("#save:{key}"),Value::Func(Arc::new(Closure::Lazy(a.value.clone(),env.clone()))));
                }
            }
        }
        f.insert("parameters".into(), Value::text(inputs.to_string()));
        Ok(Some(Value::map(f)))
    }

    /// What fv!files and fv!file say about an uploaded file.
    fn file_info(&self, d: &Value) -> Result<Value> {
        let mut f = Fields::new();
        for k in ["name", "extension", "size"] {
            f.insert(k.into(), self.host.system("document", &[d.clone(), Value::text(k)]).transpose()?.unwrap_or(Value::Null));
        }
        Ok(Value::map(f))
    }
    /// Evaluate both expressions against the original upload, before the server renames it.
    pub fn file_metadata(&self, field: &Value, docs: &[Value]) -> Result<Vec<(Option<String>, Option<String>)>> {
        let signature = field.field("#t").is_some_and(|v| v.to_text() == "signatureField");
        let get = |key: &str| field.fields()?.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v);
        let names = get(if signature { "fileName" } else { "fileNames" });
        let descriptions = get(if signature { "fileDescription" } else { "fileDescriptions" });
        if names.is_none() && descriptions.is_none() { return Ok(vec![(None, None); docs.len()]) }
        docs.iter().enumerate().map(|(i, d)| {
            let info = self.file_info(d)?;
            let evaluate = |arg: Option<&Value>| -> Result<Option<String>> {
                let Some(Value::Func(l)) = arg else { return Ok(None) };
                let Closure::Lazy(e, en) = &**l else { return Ok(None) };
                let inner = en.child("");
                inner.set("fv", "file", info.clone());
                inner.set("fv", "index", Value::Int(i as i64 + 1));
                let v = match self.eval(e, &inner)? { Value::List(l) => l.get(i).cloned().unwrap_or(Value::Null), v => v };
                Ok((!v.is_null()).then(|| v.to_text()))
            };
            let name = evaluate(names)?.map(|n| {
                let clean: String = n.chars().map(|c| if c.is_control() || "\\/\";:|?'<>*".contains(c) { '_' } else { c }).take(200).collect();
                clean.trim().to_string()
            }).filter(|n| !n.is_empty());
            Ok((name, evaluate(descriptions)?.map(|s| s.replace('\0', ""))))
        }).collect()
    }

    fn component(&self, e: &Arc<Expr>, c: &str, args: &[Arg], env: &Env) -> Result<Value> {
        let (c, submit) = if c == "buttonWidgetSubmit" { ("buttonWidget", true) } else { (c, false) };
        let browser = matches!(c, "hierarchyBrowserFieldTree" | "hierarchyBrowserFieldColumns");
        // Keep older positional links with a trailing visibility flag working.
        let flag = args.last().is_some_and(|a| a.name.is_none() && matches!(a.value.kind, ExprKind::Lit(Value::Bool(_))));
        let keys: &[&str] = match (c, args.len()) {
            ("documentDownloadLink", 1) if args[0].name.is_none() => &["document"],
            ("documentViewerField", 4) if args[3].name.is_none() => &["label", "labelPosition", "instructions", "document"],
            ("startProcessLink", 4) if flag => &["label", "processModel", "processParameters", "showWhen"],
            ("userRecordLink", 3) if flag => &["label", "user", "showWhen"],
            ("recordActionField", 5) if flag => &["actions", "style", "display", "align", "showWhen"],
            _ => positional(&c.to_lowercase()),
        };
        // Check visibility once, before any child or other argument is evaluated.
        let mut visibility = None;
        for (i, a) in args.iter().enumerate() {
            let key = a.name.as_deref().or_else(|| keys.get(i).copied()).unwrap_or("");
            if key.eq_ignore_ascii_case("showWhen") {
                let v = self.eval(&a.value, env)?;
                if !v.is_null() && !v.truthy() { return Ok(Value::Null); }
                visibility = Some(v);
            }
        }
        let lazy: &[&str] = if browser { &["showwhen", "nodeconfigs", "nextlevelvalues", "nextcolumnvalues"] } else if c.ends_with("ChartConfig") { &["showwhen", "link"] }
            else if c == "kpiField" { &["showwhen", "trend", "trendformat", "trendicon", "trendcolor", "tooltip", "secondarytext"] }
            else if c == "tabLayout" { &["showwhen", "selectedtabsaveinto"] }
            else if c == "gridField" { &["showwhen", "disablerowselectionwhen", "recordactions"] }
            else if c == "cardChoiceField" { &["showwhen", "cardtemplate"] }
            else if c == "fileUploadField" { &["showwhen", "validations", "filenames", "filedescriptions"] }
            else if c == "signatureField" { &["showwhen", "filename", "filedescription"] } else { &["showwhen"] };
        let v = self.build(c, keys, args, env, lazy)?;
        let mut f = v.fields().unwrap().clone();
        if let Some(v) = visibility {
            f.retain(|k, _| !k.eq_ignore_ascii_case("showWhen"));
            f.insert("showWhen".into(), v);
        }
        if c == "recordActionItem" {
            // The launch endpoint takes one record. Never let a scalar key cast
            // silently choose the first of several selected rows.
            if let Some(Value::List(ids)) = f.get("identifier") {
                if let [id] = ids.as_slice() { f.insert("identifier".into(), id.clone()); }
                else { f.insert("identifier".into(), Value::Null); f.insert("disabled".into(), Value::Bool(true)); }
            }
        }
        if c == "recordActionField" {
            for (key, default) in [("style", "TOOLBAR"), ("display", "LABEL_AND_ICON"), ("openActionsIn", "DIALOG")] {
                if f.get(key).is_none_or(Value::is_empty) { f.insert(key.into(), Value::text(default)); }
            }
        }
        if matches!(c, "dropdownField" | "multipleDropdownField" | "radioButtonField" | "checkboxField") && f.get("data").is_some_and(|v| !v.is_null()) {
            let data = f.shift_remove("data").unwrap();
            let mut q: Fields = match &data {
                Value::Obj(o) if o.kind == "recordType" => [("recordType".into(), data.clone())].into_iter().collect(),
                d if d.field("#t").is_some_and(|t| t.to_text() == "recordData") => d.fields().unwrap().clone(),
                _ => return Err(ExprError::new("Choose a record type or a!recordData()")),
            };
            let Some(Value::Obj(rt)) = q.get("recordType") else { return Err(ExprError::new("Choose a record type")) };
            let field = |k: &str| f.get(k).or_else(|| f.get(&format!("{k}s"))).filter(|v| matches!(v, Value::Obj(o) if o.kind == "recordField" && o.id.split('/').next() == Some(&rt.id))).cloned()
                .ok_or_else(|| ExprError::new(format!("Choose a record field for {k}")));
            let (label, value) = (field("choiceLabel")?, field("choiceValue")?);
            q.insert("fields".into(), Value::list(vec![label.clone(), value.clone()]));
            let mut paging: Fields = [("startIndex".into(), Value::Int(1)), ("batchSize".into(), Value::Int(CHOICE_LIST as i64))].into();
            if let Some(sort) = q.get("sort").or_else(|| q.get("pagingInfo")?.field("sort")) {
                paging.insert("sort".into(), sort.clone());
            }
            q.insert("pagingInfo".into(), Value::map(paging));
            q.insert("fetchTotalCount".into(), Value::Bool(false));
            let (mut labels, mut values) = (vec![], vec![]);
            let page = self.host.query("queryrecordtype", &q)?;
            let capped = page.rows.len() >= CHOICE_LIST;
            for row in page.rows.into_iter().take(CHOICE_LIST) {
                let key = self.index(&row, &value)?;
                if key.is_null() { continue }
                let text = self.index(&row, &label)?;
                labels.push(if text.is_empty() { Value::text(key.to_text()) } else { Value::text(text.to_text()) });
                values.push(key);
            }
            if capped {
                // Look up saved selections outside the page with the same filters and reader.
                // Never add an unchecked key to the values accepted on submit.
                let missing: Vec<_> = f.get("value").map(Value::items).unwrap_or_default().into_iter()
                    .filter(|x| !x.is_null() && !values.contains(x)).collect();
                if !missing.is_empty() {
                    let mut filters = q.shift_remove("filters").map(|v| v.items()).unwrap_or_default();
                    filters.push(Value::map([("#t".into(), Value::text("queryFilter")), ("field".into(), value.clone()),
                        ("operator".into(), Value::text("in")), ("value".into(), Value::list(missing.clone()))].into()));
                    q.insert("filters".into(), Value::list(filters));
                    for row in self.host.query("queryrecordtype", &q)?.rows {
                        let key = self.index(&row, &value)?;
                        if missing.contains(&key) && !values.contains(&key) {
                            let text = self.index(&row, &label)?;
                            labels.push(Value::text(if text.is_empty() { key.to_text() } else { text.to_text() }));
                            values.push(key);
                        }
                    }
                }
            }
            // Keep the typed-key protocol for older plural field arguments too.
            f.insert("choiceLabel".into(), label);
            f.insert("choiceValue".into(), value);
            f.insert("choiceLabels".into(), Value::list(labels));
            f.insert("choiceValues".into(), Value::list(values));
        }
        if let Some((people, picks)) = browses(c) { self.browse(&mut f, people, picks)?; }
        if browser { self.hierarchy(&mut f, c.ends_with("Tree"), e.id, env)?; }
        if c == "fileUploadField" {
            // Validations see the files in the field as fv!files. File names are worked out as files arrive
            let rules = f.keys().find(|k| k.eq_ignore_ascii_case("validations")).cloned();
            if let Some((k, Value::Func(l))) = rules.and_then(|k| f.get(&k).cloned().map(|v| (k, v))) {
                if let Closure::Lazy(e, en) = &*l {
                    let docs = f.get("value").map(Value::items).unwrap_or_default();
                    let files = docs.iter().filter(|d| !d.is_null()).map(|d| self.file_info(d)).collect::<Result<Vec<_>>>()?;
                    let inner = en.child("");
                    inner.set("fv", "files", Value::list(files));
                    f.insert(k, self.eval(e, &inner)?);
                }
            }
        }
        if c == "pageLink" {
            // A page someone can't open is shown as text without a link
            let to = match f.get("page") { Some(Value::Obj(o)) if o.kind == "site" => "a!urlforsite", Some(Value::Obj(o)) if o.kind == "portal" => "a!urlforportal", _ => "" };
            if !to.is_empty() {
                let given = [f["page"].clone(), f.get("urlParameters").cloned().unwrap_or(Value::Null), Value::Null, Value::Null];
                f.insert("href".into(), self.host.system(to, &given).and_then(|r| r.ok()).unwrap_or(Value::Null));
            }
        }
        if c == "orgChartField" {
            let user = match f.get("value") { Some(Value::Obj(o)) => o.id.clone(), Some(v) if !v.is_empty() => v.to_text(), _ => self.host.user() };
            let (path, reports) = self.host.organization(&user, f.get("showAllAncestors").is_some_and(Value::truthy))?;
            let people: Vec<String> = path.iter().chain(&reports).map(|p| match p {
                Value::Obj(o) => o.id.clone(), v => v.to_text(),
            }).collect();
            let counts = self.host.report_counts(&people, f.get("showTotalCounts").is_some_and(Value::truthy))?;
            f.insert("reportCounts".into(), Value::list(counts));
            f.insert("ancestors".into(), Value::list(path));
            f.insert("reports".into(), Value::list(reports));
        }
        if matches!(c, "eventHistoryListField" | "eventHistoryList") {
            // History is read afresh on every render. Wake an idle screen too.
            if let Some(interval) = f.get("refreshInterval").filter(|v| !v.is_null()) {
                let Some(minutes @ (0.5 | 1.0 | 2.0 | 3.0 | 4.0 | 5.0 | 10.0 | 30.0 | 60.0)) = interval.num() else {
                    return Err(ExprError::at("Choose an event refresh interval of 0.5, 1, 2, 3, 4, 5, 10, 30 or 60 minutes", e.span))
                };
                let due = self.now_ms + (minutes * 60000.0) as i64;
                self.next_refresh.set(Some(self.next_refresh.get().map_or(due, |d| d.min(due))));
            }
        }
        if c == "cardChoiceField" { self.card_choices(&mut f, e.id)?; }
        if c == "kpiField" { self.kpi(&mut f, env)?; }
        if c == "scatterChartField" && f.contains_key("xAxisMeasure") {
            let mut cfg = f.clone();
            cfg.insert("measures".into(), Value::list(["xAxisMeasure", "yAxisMeasure"].iter().filter_map(|k| f.get(*k).cloned()).collect()));
            f.insert("config".into(), Value::map(cfg));
        }
        if submit { f.insert("submit".into(), Value::Bool(true)); }
        if c.ends_with("ChartField") && f.get("config").is_some_and(|v| v.fields().is_some()) { self.chart(c == "pieChartField", &mut f, env)?; }
        f.insert("#id".into(), Value::text(format!("{}:{}", env.0.path, e.id)));
        f.insert("#span".into(), Value::list(vec![Value::Int(e.span.0 as i64), Value::Int(e.span.1 as i64)]));
        Ok(Value::map(f))
    }

    // Send just the displayed cards and their selectable IDs, never the underlying record rows.
    fn card_choices(&self, f: &mut Fields, id: u32) -> Result<()> {
        let data = f.shift_remove("data").unwrap_or(Value::Null);
        let template = f.shift_remove("cardTemplate");
        let query: Option<Fields> = match &data {
            Value::Obj(o) if o.kind == "recordType" => Some([("recordType".into(), data.clone())].into()),
            d if d.field("#t").is_some_and(|v| v.to_text() == "recordData") => d.fields().cloned(),
            _ => None,
        };
        let sorts = f.get("sort").map(Value::items).unwrap_or_default();
        let rows = if let Some(mut q) = query {
            let Some(Value::Func(l)) = &template else { return Err(ExprError::new("Choose a card template for record data")) };
            if let Closure::Lazy(e, _) = &**l {
                let mut fields = vec![];
                self.record_fields(e, &mut fields, &mut Default::default());
                q.entry("fields".to_string()).or_insert_with(|| Value::list(fields));
            }
            let sort = f.get("sort").or_else(|| q.get("sort")).cloned().unwrap_or(Value::Null);
            q.insert("pagingInfo".into(), Value::map([("startIndex".into(), Value::Int(1)),
                ("batchSize".into(), Value::Int(CHOICE_LIST as i64)), ("sort".into(), sort)].into()));
            let page = self.host.query("queryrecordtype", &q)?;
            EachRows { places: places(&page.ids), items: page.rows, ids: page.ids, subset: true }
        } else {
            let mut rows = EachRows::new(&data);
            if !sorts.is_empty() {
                let mut order: Vec<_> = (0..rows.items.len()).collect();
                for sort in sorts.iter().rev() {
                    let Some(key) = sort.field("field").map(Value::to_text) else { continue };
                    let asc = sort.field("ascending").is_none_or(Value::truthy);
                    order.sort_by(|&a, &b| {
                        let o = crate::value::order(&soft_field(&rows.items[a], &key), &soft_field(&rows.items[b], &key));
                        if asc { o } else { o.reverse() }
                    });
                }
                rows.items = order.iter().map(|&i| rows.items[i].clone()).collect();
                rows.places = order.iter().filter_map(|&i| rows.places.get(i).cloned()).collect();
                rows.ids = order.iter().map(|&i| rows.ids.get(i).cloned().unwrap_or(Value::Null)).collect();
            }
            rows
        };
        let mut cards = vec![];
        for (i, row) in rows.items.iter().enumerate() {
            let card = match &template {
                Some(Value::Func(l)) => {
                    let Closure::Lazy(e, en) = &**l else { continue };
                    let inner = self.each_env(en, id, row.clone(), i, &rows, None);
                    inner.set("fv", "data", row.clone());
                    self.eval(e, &inner)?
                }
                _ => row.field("cardTemplate").unwrap_or(row).clone(),
            };
            if card.is_null() || card.field("showWhen").is_some_and(|v| !v.truthy()) { continue }
            let key = card.field("id").or_else(|| row.field("id")).or_else(|| rows.ids.get(i)).filter(|v| !v.is_null()).cloned()
                .unwrap_or_else(|| if row.fields().is_some() { Value::Int(i as i64 + 1) } else { row.clone() });
            let mut display = card.fields().cloned().unwrap_or_default();
            if display.is_empty() { display.insert("primaryText".into(), card); }
            display.insert("id".into(), key);
            cards.push(Value::map(display));
        }
        f.insert("data".into(), Value::list(cards));
        Ok(())
    }

    /// Lists the open folders or groups a column at a time, with only what this person may see.
    fn browse(&self, f: &mut Fields, people: bool, picks: &[&str]) -> Result<()> {
        let items = |k: &str| f.get(k).map(Value::items).unwrap_or_default().into_iter().filter(|v| !v.is_empty()).collect::<Vec<_>>();
        let id = |v: &Value| match v { Value::Obj(o) => o.id.to_string(), v => v.to_text() };
        let same = |a: &Value, b: &Value| id(a).eq_ignore_ascii_case(&id(b));
        let shown = |k: &str| f.get(k).is_some_and(Value::truthy);
        let saves = |k: &str| matches!(f.get(k), Some(Value::Func(_)));
        let Some(root) = items(if people { "rootGroup" } else { "rootFolder" }).into_iter().next() else {
            f.insert("levels".into(), Value::list(vec![]));
            return Ok(())
        };
        let path = if people { items("pathValue") } else {
            match items("navigationValue").first() { Some(n) if !same(n, &root) => self.host.folder_path(&root, n)?.unwrap_or_default(), _ => vec![] }
        };
        let kinds: &[&str] = match (people, picks) { (true, _) if shown("hideUsers") => &["group"], (true, _) => &["group", "user"], (_, ["folder"]) => &["folder"], _ => &["folder", "document"] };
        let selected = items("selectionValue");
        let (moves, selects) = (saves(if people { "pathSaveInto" } else { "navigationSaveInto" }), saves("selectionSaveInto") && !shown("readOnly"));
        let (mut levels, mut choices, mut parent) = (vec![], vec![], Some(root));
        for depth in 0..=path.len() {
            let Some(here) = parent.take() else { break };
            let (found, more) = self.host.browse(&here, kinds)?;
            let mut nodes = vec![];
            for (v, label) in &found {
                let kind = match v { Value::Obj(o) => o.kind.to_string(), _ => String::new() };
                let (open, pick) = (path.get(depth).is_some_and(|p| same(p, v)), picks.contains(&kind.as_str()));
                // The same person can be in several columns, so only the one on the path counts
                let chosen = pick && (open || !people) && selected.iter().any(|s| same(s, v));
                if open && kind != "user" { parent = Some(v.clone()) }
                nodes.push(Value::map([
                    ("label", Value::text(label)), ("kind", Value::text(&kind)), ("current", Value::Bool(open)), ("selected", Value::Bool(chosen)),
                    ("opens", Value::Bool(moves && (matches!(kind.as_str(), "folder" | "group") || people && pick))), ("picks", Value::Bool(selects && pick)),
                ].into_iter().map(|(k, v)| (k.to_string(), v)).collect()));
            }
            if let Some(p) = path.get(depth).filter(|p| people && !found.iter().any(|(v, _)| same(v, p))) {
                // Past the end of a long list it may well be a member, so only a full list can say it isn't
                if !more { return Err(ExprError::new(format!("{} isn't a member of the group before it in pathValue", id(p)))) }
            }
            if more { nodes.push(Value::map([("label".to_string(), Value::text(format!("Only the first {} are shown", found.len())))].into_iter().collect())) }
            levels.push(Value::list(nodes));
            choices.push(Value::list(found.into_iter().map(|(v, _)| v).collect()));
        }
        f.insert("path".into(), Value::list(path));
        f.insert("levels".into(), Value::list(levels));
        f.insert("#choices".into(), Value::list(choices));
        Ok(())
    }

    /// Evaluate only the open levels. Keep the original choices server-side for saves.
    fn hierarchy(&self, f: &mut Fields, tree: bool, id: u32, env: &Env) -> Result<()> {
        let path = f.get("pathValue").map(Value::items).unwrap_or_default();
        let mut values = if tree { path.first().cloned().into_iter().collect() }
            else { f.get("firstColumnValues").map(Value::items).unwrap_or_default() };
        let config = f.shift_remove("nodeConfigs");
        let next = f.shift_remove(if tree { "nextLevelValues" } else { "nextColumnValues" });
        let mut levels = vec![];
        let mut choices = vec![];
        for depth in 0..=path.len() {
            if values.is_empty() { break }
            let mut nodes = vec![];
            let mut offered = vec![];
            let mut children = vec![];
            for (i, value) in values.into_iter().enumerate() {
                let inner = env.child(&format!("H{id}.{depth}.{i}"));
                inner.set("fv", "nodeValue", value.clone());
                let eval = |arg: &Option<Value>| match arg {
                    Some(Value::Func(c)) => match &**c { Closure::Lazy(e, _) => self.eval(e, &inner), _ => Ok(Value::Null) },
                    _ => Ok(Value::Null),
                };
                let node = eval(&config)?;
                if config.is_some() && node.is_null() { continue }
                let mut n = node.fields().cloned().unwrap_or_default();
                n.entry("label".into()).or_insert_with(|| Value::text(value.to_text()));
                if Some(&value) == path.get(depth) {
                    n.insert("current".into(), Value::Bool(true));
                    if n.get("isDrillable").is_none_or(Value::truthy) { children = eval(&next)?.items(); }
                }
                nodes.push(Value::map(n));
                offered.push(value);
            }
            levels.push(Value::list(nodes));
            choices.push(Value::list(offered));
            values = children;
        }
        f.insert("levels".into(), Value::list(levels));
        f.insert("#choices".into(), Value::list(choices));
        Ok(())
    }

    // A KPI is an ungrouped chart. Keep raw measures for calculations and formatting.
    fn kpi(&self, f: &mut Fields, env: &Env) -> Result<()> {
        let data = f.shift_remove("data").unwrap_or(Value::Null);
        let mut measures = vec![];
        let format = f.get("primaryMeasure").and_then(|m| m.field("formatValue")).cloned();
        for key in ["primaryMeasure", "secondaryMeasure"] {
            if let Some(mut m) = f.get(key).and_then(Value::fields).cloned() {
                m.insert("alias".into(), Value::text(key));
                measures.push(Value::map(m));
            }
        }
        let count = !data.is_null() && f.get("primaryMeasure").is_none_or(Value::is_null);
        if count || !measures.is_empty() {
            let mut q: Fields = match data {
                Value::Obj(_) => [("recordType".into(), data)].into_iter().collect(),
                d => d.fields().cloned().ok_or_else(|| ExprError::new("Choose a record type for the KPI measures"))?,
            };
            q.insert("pagingInfo".into(), Value::from_json(&json!({"startIndex":1,"batchSize":1})));
            if count {
                q.insert("fetchTotalCount".into(), Value::Bool(true));
                let result = self.timed("query", "a!queryrecordtype", || self.host.query("queryrecordtype", &q))?;
                f.insert("primaryMeasure".into(), Value::Int(result.total));
            }
            if !measures.is_empty() {
                q.insert("fields".into(), Value::map([("#t".into(), Value::text("aggregationFields")),
                    ("measures".into(), Value::list(measures))].into_iter().collect()));
                let result = self.timed("query", "a!queryrecordtype", || self.host.query("queryrecordtype", &q))?;
                for key in ["primaryMeasure", "secondaryMeasure"] {
                    if f.get(key).is_some_and(|v| v.fields().is_some()) {
                        f.insert(key.into(), result.rows.first().and_then(|r| r.field(key)).cloned().unwrap_or(Value::Null));
                    }
                }
            }
        }
        let primary = f.get("primaryMeasure").or(f.get("value")).cloned().unwrap_or(Value::Null);
        let secondary = f.get("secondaryMeasure").cloned().unwrap_or(Value::Null);
        let resolve = |v: &Value, value: &Value| -> Result<Value> {
            if let Value::Func(c) = v {
                if let Closure::Lazy(x, en) = &**c {
                    let inner = en.child(&env.0.path);
                    inner.set("fv", "primaryMeasure", primary.clone());
                    inner.set("fv", "secondaryMeasure", secondary.clone());
                    inner.set("fv", "value", value.clone());
                    return self.eval(x, &inner)
                }
            }
            Ok(v.clone())
        };
        if let Some(fmt) = format { f.insert("primaryDisplay".into(), resolve(&fmt, &primary)?); }
        for key in ["tooltip", "secondaryText"] {
            if let Some(v) = f.shift_remove(key) { f.insert(key.into(), resolve(&v, &primary)?); }
        }
        let trend = f.shift_remove("trend");
        let styling = ["trendFormat", "trendColor", "trendIcon"].map(|key| (key, f.shift_remove(key)));
        if let Some((a, b)) = primary.num().zip(secondary.num()) {
            let trend = trend.map(|v| resolve(&v, &primary)).transpose()?.unwrap_or(Value::Null).to_text().to_uppercase();
            if trend == "NONE" { return Ok(()) }
            let percent = trend == "PERCENTAGE" || (matches!(trend.as_str(), "" | "AUTO") && b != 0.);
            if percent && b == 0. { return Ok(()) }
            let delta = Value::Dec(if percent { (a - b) / b.abs() * 100. } else { a - b });
            f.insert("trendValue".into(), delta.clone());
            f.insert("trendPercent".into(), Value::Bool(percent));
            for (key, setting) in styling {
                if let Some(v) = setting { f.insert(key.into(), resolve(&v, &delta)?); }
            }
        }
        Ok(())
    }

    /// Turns a chart's record data and configuration into plain categories and series.
    fn chart(&self, pie: bool, f: &mut Fields, env: &Env) -> Result<()> {
        let (data, cfg) = (f.shift_remove("data").unwrap_or(Value::Null), f.shift_remove("config").unwrap_or(Value::Null));
        let mut q = match &data { Value::Obj(_) => [("recordType".to_string(), data.clone())].into_iter().collect(), d => d.fields().cloned().ok_or_else(|| ExprError::new("A chart's data must be a record type or a!recordData()"))? };
        // Our own aliases, so that repeated or missing ones can't clash
        let named = |v: &Value, a: String| { let mut m = v.fields().cloned().unwrap_or_default(); m.insert("alias".into(), Value::text(a)); Value::map(m) };
        let groups: Vec<Value> = ["primaryGrouping", "secondaryGrouping"].iter().filter_map(|k| cfg.field(k).filter(|v| !v.is_null()).cloned()).collect();
        let mut groups = groups;
        // AUTO picks an interval that suits how far apart the dates are
        for g in &mut groups {
            let Some(mut m) = g.fields().cloned().filter(|m| m.get("interval").is_some_and(|v| v.to_text().eq_ignore_ascii_case("AUTO"))) else { continue };
            let end = |f: &str| Value::map([("#t", Value::text("measure")), ("function", Value::text(f)), ("field", m.get("field").cloned().unwrap_or(Value::Null)), ("alias", Value::text(f.to_lowercase()))].into_iter().map(|(k, v)| (k.to_string(), v)).collect());
            let mut span = q.clone();
            span.insert("fields".into(), Value::map([("#t".to_string(), Value::text("aggregationFields")), ("measures".to_string(), Value::list(vec![end("MIN"), end("MAX")]))].into_iter().collect()));
            let row = self.host.query("queryrecordtype", &span)?.rows.into_iter().next().unwrap_or(Value::Null);
            let at = |k: &str| row.field(k).filter(|v| matches!(v, Value::Date(_) | Value::DateTime(_))).and_then(Value::datetime);
            let Some(days) = at("max").zip(at("min")).map(|(a, b)| (a - b).num_days()) else { continue };
            m.insert("interval".into(), Value::text(if days <= 31 { "DATE_SHORT_TEXT" } else if days <= 366 * 4 { "MONTH_SHORT_TEXT" } else { "YEAR" }));
            *g = Value::map(m);
        }
        let mut measures = cfg.field("measures").map(|v| v.items()).unwrap_or_default();
        measures.retain(|m| !m.is_null());
        if groups.is_empty() { return Err(ExprError::new("A chart's config needs a primaryGrouping")) }
        // Exported charts leave measures out when they only count the records in each group
        if measures.is_empty() {
            let field = groups[0].field("field").cloned().unwrap_or(Value::Null);
            measures.push(Value::map([("#t", Value::text("measure")), ("function", Value::text("COUNT")), ("field", field), ("label", Value::text("Count"))].into_iter().map(|(k, v)| (k.to_string(), v)).collect()));
        }
        let agg = Value::map([("#t".to_string(), Value::text("aggregationFields")), ("groupings".to_string(), Value::list(groups.iter().enumerate().map(|(i, g)| named(g, format!("g{i}"))).collect())), ("measures".to_string(), Value::list(measures.iter().enumerate().map(|(i, g)| named(g, format!("m{i}"))).collect()))].into_iter().collect());
        q.insert("fields".into(), agg);
        q.insert("pagingInfo".into(), Value::map([("startIndex".to_string(), Value::Int(1)), ("batchSize".to_string(), Value::Int(5000))].into_iter().collect()));
        let rows = self.timed("query", "a!queryrecordtype", || self.host.query("queryrecordtype", &q))?.rows;
        let show = |of: &Value, v: &Value| -> Result<Value> {
            let month = |f: &str| v.to_text().split_once('-').and_then(|(y, m)| chrono::NaiveDate::from_ymd_opt(y.parse().ok()?, m.parse().ok()?, 1)).map(|d| Value::text(d.format(f).to_string()));
            let named = match of.field("interval").map(|i| i.to_text().to_uppercase()).as_deref() { Some("MONTH_TEXT") => month("%B %Y"), Some("MONTH_SHORT_TEXT") => month("%b %Y"), _ => None };
            let Some(Value::Func(c)) = of.field("formatValue") else { return Ok(if let Some(n) = named { n } else if v.is_null() { Value::text("None") } else { Value::text(v.to_text()) }) };
            let Closure::Lazy(x, en) = &**c else { return Ok(v.clone()) };
            let e = en.child(&env.0.path); e.set("fv", "value", v.clone());
            let r = self.eval(x, &e)?;
            Ok(Value::text(r.to_text()))
        };
        if f.get("#t").is_some_and(|t| t.to_text() == "scatterChartField") {
            let mut points = vec![];
            for row in &rows {
                let get = |k: &str| row.field(k).cloned().unwrap_or(Value::Null);
                let mut p = Fields::new();
                p.insert("x".into(), get("m0"));
                p.insert("y".into(), get("m1"));
                p.insert("label".into(), show(&groups[0], &get("g0"))?);
                if let Some(g) = groups.get(1) { p.insert("series".into(), show(g, &get("g1"))?); }
                points.push(Value::map(p));
            }
            f.insert("data".into(), Value::list(points));
            return Ok(())
        }
        let distinct = |k: &str| {
            let mut seen = BTreeSet::new();
            rows.iter().map(|r| r.field(k).cloned().unwrap_or(Value::Null))
                .filter(|v| seen.insert(v.to_text())).collect::<Vec<_>>()
        };
        let mut cats = distinct("g0");
        let interval = groups[0].field("interval").map(Value::to_text).unwrap_or_default().to_uppercase();
        let fill = !pie && cfg.field("showIntervalsWithNoData").is_some_and(Value::truthy) && !interval.is_empty();
        if fill { fill_intervals(&mut cats, &interval)?; }
        if pie { cats.truncate(cfg.field("dataLimit").and_then(Value::int).unwrap_or(100).clamp(1, 5000) as usize); }
        // Empty calendar intervals can greatly outnumber the rows. Index once for all series and links.
        let split = !pie && groups.len() > 1;
        let cells = cats.len() * if split { distinct("g1").len() } else { measures.len() };
        if cells > 100_000 { return Err(ExprError::new("This chart has more than 100,000 points. Choose a shorter range, a larger interval or fewer series")) }
        let mut points = HashMap::new();
        for row in &rows {
            let group = row.field("g0").map(Value::to_text).unwrap_or_default();
            let sub = if split { row.field("g1").map(Value::to_text) } else { None };
            points.entry((group, sub)).or_insert(row);
        }
        let at = |g: &Value, s: Option<&Value>, m: usize| points.get(&(g.to_text(), s.map(Value::to_text)))
            .and_then(|r| r.field(&format!("m{m}")).cloned()).unwrap_or(if fill { Value::Null } else { Value::Int(0) });
        // A link on the config runs for the point someone chooses, which it reads from fv!selection by alias.
        // Every point gets its own link, up to a limit that keeps large charts quick to open
        let link = match cfg.field("link") { Some(Value::Func(c)) => match &**c { Closure::Lazy(x, en) => Some((x.clone(), en.clone())), _ => None }, _ => None }
            .filter(|_| cats.len() * if groups.len() > 1 { distinct("g1").len() } else { measures.len() } <= 1000);
        let links = |picks: Vec<(&Value, Option<&Value>, Option<usize>)>| -> Result<Value> {
            let Some((x, en)) = &link else { return Ok(Value::Null) };
            let mut out = vec![];
            for (g, s, m) in picks {
                if fill && at(g, s, m.unwrap_or(0)).is_null() { out.push(Value::Null); continue }
                let mut sel = Fields::new();
                for (of, v) in groups.iter().zip([Some(g), s]) { if let (Some(a), Some(v)) = (of.field("alias").filter(|a| !a.is_null()), v) { sel.insert(a.to_text(), v.clone()); } }
                for (i, of) in measures.iter().enumerate().filter(|(i, _)| m.is_none_or(|m| m == *i)) { if let Some(a) = of.field("alias").filter(|a| !a.is_null()) { sel.insert(a.to_text(), at(g, s, i)); } }
                let e = en.child(&format!("{}/{}", env.0.path, json!([g.to_text(), s.map(Value::to_text), m])));
                e.set("fv", "selection", Value::map(sel));
                out.push(self.eval(x, &e)?);
            }
            Ok(Value::list(out))
        };
        // Keep raw points for geometry and fv!selection. A shared axis uses the first measure.
        let kind = f.get("#t").map(Value::to_text).unwrap_or_default();
        let stacking = f.get("stacking").map(Value::to_text).unwrap_or_else(|| if kind == "areaChartField" { "NORMAL" } else { "NONE" }.into());
        let axis = !pie && measures[0].field("formatValue").is_some() && (stacking != "PERCENT_TO_TOTAL" || kind == "lineChartField")
            && f.get("yAxisStyle").is_none_or(|v| v.to_text() != "NONE");
        let mut bounds = vec![(0.0_f64, 0.0_f64); if axis { cats.len() } else { 0 }];
        let mut series = vec![];
        let mut push = |measure: &Value, label: Value, data: Vec<Value>, links: Value| -> Result<()> {
            for (v, (low, high)) in data.iter().zip(&mut bounds) {
                let x = v.num().unwrap_or_default();
                if stacking == "NORMAL" && kind != "lineChartField" {
                    *low += x.min(0.);
                    *high += x.max(0.);
                } else {
                    *low = low.min(x);
                    *high = high.max(x);
                }
            }
            let mut fields = Fields::new();
            fields.insert("label".into(), label);
            if measure.field("formatValue").is_some() {
                let display = data.iter().map(|v| if v.is_null() { Ok(Value::Null) } else { show(measure, v) }).collect::<Result<_>>()?;
                fields.insert("display".into(), Value::list(display));
            }
            fields.insert("data".into(), Value::list(data));
            if !links.is_null() { fields.insert("links".into(), links); }
            series.push(Value::map(fields));
            Ok(())
        };
        if pie {
            for c in &cats { push(&measures[0], show(&groups[0], c)?, vec![at(c, None, 0)], links(vec![(c, None, None)])?)?; }
        } else if let Some(g) = groups.get(1) {
            for s in distinct("g1") {
                push(&measures[0], show(g, &s)?, cats.iter().map(|c| at(c, Some(&s), 0)).collect(), links(cats.iter().map(|c| (c, Some(&s), None)).collect())?)?;
            }
        } else {
            for (i, m) in measures.iter().enumerate() {
                let label = m.field("label").filter(|l| !l.is_null()).cloned().unwrap_or_else(|| Value::text(m.field("function").map(Value::to_text).unwrap_or_default()));
                push(m, label, cats.iter().map(|c| at(c, None, i)).collect(), links(cats.iter().map(|c| (c, None, Some(i))).collect())?)?;
            }
        }
        if axis && !bounds.is_empty() {
            // Select ticks here so custom expressions can run in the same environment as the points.
            let (min, max) = bounds.into_iter().fold((0.0_f64, 0.0_f64), |(a, b), (x, y)| (a.min(x), b.max(y)));
            let target = if max == min { 0.2 } else { max / 5. - min / 5. };
            let unit = 10_f64.powf(target.log10().floor());
            let mut step = [1., 2., 5., 10.].map(|n| n * unit).into_iter().find(|n| *n >= target).unwrap_or(1.);
            if !f.get("allowDecimalAxisLabels").is_some_and(Value::truthy) { step = step.max(1.); }
            if step.is_finite() && step > 0. {
                let lo = (min / step + 1e-10).floor() as i32;
                let hi = ((max / step - 1e-10).ceil() as i32).max(i32::from(lo == 0));
                let labels = (lo..=hi).map(|n| show(&measures[0], &Value::Dec(n as f64 * step))).collect::<Result<_>>()?;
                f.insert("tickStep".into(), Value::Dec(step));
                f.insert("tickDisplay".into(), Value::list(labels));
            }
        }
        f.insert("categories".into(), Value::list(cats.iter().map(|c| show(&groups[0], c)).collect::<Result<_>>()?));
        f.insert("series".into(), Value::list(series));
        Ok(())
    }

    /// Evaluates a read-only grid, running each column once per row with fv!row.
    fn grid(&self, e: &Arc<Expr>, args: &[Arg], env: &Env) -> Result<Value> {
        let inner = env.child(&format!("{}", e.id));
        // Remember the page between evaluations
        let scope = format!("{}/G", inner.0.path);
        let g = self.component(e, "gridField", args, env)?;
        let Some(gf) = g.fields() else { return Ok(Value::Null) };
        let mut f = gf.clone();
        let data = f.get("data").cloned().unwrap_or(Value::Null);
        let saved = |k: &str| self.ui.borrow().vars.get(&scope).and_then(|s| s.get(k)).map(|v| v.0.clone());
        let page_size = f.get("pageSize").and_then(|v| v.int()).unwrap_or(10).clamp(1, 1000);
        let start = saved("start").and_then(|v| v.int()).unwrap_or(1).max(1);
        let mut sorts = saved("sort").as_ref().or(f.get("initialSorts")).map(Value::items).unwrap_or_default();
        sorts.extend(f.get("secondarySorts").map(Value::items).unwrap_or_default());
        let shown = sorts.first().cloned();
        let disable = f.shift_remove("disableRowSelectionWhen");
        let is_record = matches!(&data, Value::Obj(o) if o.kind == "recordType") || data.field("#t").is_some_and(|t| t.to_text() == "recordData");
        if let Some(Value::Func(action)) = f.shift_remove("recordActions") {
            if let Closure::Lazy(x, en) = &*action {
                if is_record {
                    let selected = en.child("");
                    let ids = f.get("selectionValue").map(Value::items).unwrap_or_default();
                    selected.set("fv", "identifier", Value::list(ids));
                    f.insert("recordActions".into(), self.eval(x, &selected)?);
                }
            }
        }
        let refresh = is_record && f.get("showRefreshButton").is_none_or(|v| v.is_null() || v.truthy());
        f.insert("showRefreshButton".into(), Value::Bool(refresh));
        let r = if is_record {
            let mut q = match &data { Value::Obj(_) => { let mut q = Fields::new(); q.insert("recordType".into(), data.clone()); q } d => d.fields().unwrap().clone() };
            let mut p = Fields::new();
            p.insert("startIndex".into(), Value::Int(start));
            p.insert("batchSize".into(), Value::Int(page_size));
            if !sorts.is_empty() { p.insert("sort".into(), if sorts.len() == 1 { sorts.remove(0) } else { Value::list(sorts) }); }
            q.insert("pagingInfo".into(), Value::map(p));
            if let Some(s) = saved("search").filter(|s| !s.to_text().trim().is_empty()) {
                if let Some(fields) = f.get("searchFields").filter(|v| !v.is_empty() && f.get("showSearchBox").is_some_and(Value::truthy)) {
                    let filters = fields.items().into_iter().map(|field| Value::map([
                        ("#t".into(), Value::text("queryFilter")), ("field".into(), field),
                        ("operator".into(), Value::text("includes")), ("value".into(), Value::text(s.to_text().trim()))
                    ].into_iter().collect())).collect();
                    let mut all = q.shift_remove("filters").map(|v| v.items()).unwrap_or_default();
                    all.push(Value::map([("#t".into(), Value::text("queryLogicalExpression")),
                        ("#search".into(), Value::Bool(true)), ("operator".into(), Value::text("OR")), ("filters".into(), Value::list(filters))].into_iter().collect()));
                    q.insert("filters".into(), Value::list(all));
                } else { q.insert("searchText".into(), s); }
            }
            // User filters: the choices people made narrow the query
            let wanted = f.shift_remove("userFilters").unwrap_or(Value::Null);
            if !wanted.is_empty() {
                let rt = match q.get("recordType") { Some(Value::Obj(o)) => o.id.clone(), _ => String::new() };
                let only: Vec<String> = wanted.items().iter().filter_map(|w| if let Value::Obj(o) = w { o.id.rsplit('/').next().map(String::from) } else { None }).collect();
                let chosen = saved("filters").unwrap_or(Value::Null);
                let mut shown = vec![];
                let mut add = vec![];
                for uf in self.host.user_filters(&rt, &only)? {
                    let id = uf.field("id").map(|v| v.to_text()).unwrap_or_default();
                    // Until someone chooses, the filter's default is chosen
                    let picked: Vec<String> = chosen.field(&id).unwrap_or_else(|| uf.field("default").unwrap_or(&Value::Null)).items().iter().map(|x| x.to_text()).collect();
                    let mk = |kv: Vec<(&str, Value)>| Value::map(kv.into_iter().map(|(k, v)| (k.to_string(), v)).collect());
                    if uf.field("kind").is_some_and(|k| k.to_text() == "dateRange") {
                        // From and to, both included. Dates that aren't dates are ignored
                        let day = |x: Option<&String>| x.map(|t| t.trim()).filter(|t| chrono::NaiveDate::parse_from_str(t, "%Y-%m-%d").is_ok()).map(String::from);
                        let (from, to) = (day(picked.first()), day(picked.get(1)));
                        let fld = uf.field("field").cloned().unwrap_or(Value::Null);
                        let late = uf.field("dateTime").is_some_and(|v| v.truthy());
                        if let Some(a) = &from { add.push(mk(vec![("#t", Value::text("queryFilter")), ("field", fld.clone()), ("operator", Value::text(">=")), ("value", Value::text(a))])) }
                        if let Some(b) = &to { add.push(mk(vec![("#t", Value::text("queryFilter")), ("field", fld.clone()), ("operator", Value::text("<=")), ("value", Value::text(&if late { format!("{b} 23:59:59.999999") } else { b.clone() }))])) }
                        let mut m = Fields::new();
                        m.insert("id".into(), Value::text(&id));
                        m.insert("label".into(), uf.field("label").cloned().unwrap_or(Value::Null));
                        m.insert("kind".into(), Value::text("dateRange"));
                        m.insert("selected".into(), Value::list(vec![Value::text(from.unwrap_or_default()), Value::text(to.unwrap_or_default())]));
                        shown.push(Value::map(m));
                        continue;
                    }
                    let opts = uf.field("options").map(|v| v.items()).unwrap_or_default();
                    let hits: Vec<Value> = opts.iter().filter(|o| o.field("id").is_some_and(|i| picked.contains(&i.to_text()))).filter_map(|o| o.field("filter").cloned()).collect();
                    match hits.len() {
                        0 => {}
                        1 => add.push(hits[0].clone()),
                        _ => add.push(Value::map([("#t".to_string(), Value::text("queryLogicalExpression")), ("operator".to_string(), Value::text("OR")), ("filters".to_string(), Value::list(hits))].into_iter().collect())),
                    }
                    let mut m = Fields::new();
                    m.insert("id".into(), Value::text(&id));
                    m.insert("label".into(), uf.field("label").cloned().unwrap_or(Value::Null));
                    m.insert("multiple".into(), Value::Bool(uf.field("multiple").is_some_and(|v| v.truthy())));
                    m.insert("options".into(), Value::list(opts.iter().map(|o| Value::map([("id".to_string(), Value::text(o.field("id").map(|v| v.to_text()).unwrap_or_default())), ("label".to_string(), o.field("label").cloned().unwrap_or(Value::Null))].into_iter().collect())).collect()));
                    m.insert("selected".into(), Value::list(picked.into_iter().map(|p| Value::text(&p)).collect()));
                    shown.push(Value::map(m));
                }
                if !add.is_empty() { let before = q.shift_remove("filters").unwrap_or(Value::Null); let mut all = if before.is_empty() { vec![] } else { vec![before] }; all.extend(add); q.insert("filters".into(), Value::list(all)); }
                if !shown.is_empty() { f.insert("filterChoices".into(), Value::list(shown)); }
            }
            q.insert("fetchTotalCount".into(), Value::Bool(true));
            if !q.contains_key("fields") {
                let mut want = vec![];
                if let Some(Value::Func(c)) = &disable {
                    if let Closure::Lazy(x, _) = &**c { self.record_fields(x, &mut want, &mut Default::default()); }
                }
                for c in f.get("columns").map(|v| v.items()).unwrap_or_default() {
                    if let Some(Value::Func(c)) = c.field("value") { if let Closure::Lazy(x, _) = &**c { self.record_fields(x, &mut want, &mut Default::default()); } }
                }
                q.insert("fields".into(), Value::list(want));
            }
            self.timed("query", "a!queryrecordtype", || self.host.query("queryrecordtype", &q))?
        } else if let (Some(d), Some(t)) = (data.field("data"), data.field("totalCount")) {
            QueryResult { columns: vec![], rows: d.items(), total: t.int().unwrap_or(0), start: data.field("startIndex").and_then(|v| v.int()).unwrap_or(1), batch: page_size, ids: data.field("identifiers").map(|v| v.items()).unwrap_or_default(), sort: Value::Null }
        } else {
            let mut rows = data.items();
            // Stable sorts, least significant first, before slicing the page.
            for s in sorts.iter().rev() {
                let Some(k) = s.field("field").map(Value::to_text) else { continue };
                let asc = s.field("ascending").is_none_or(Value::truthy);
                rows.sort_by(|a, b| {
                    let o = crate::value::order(&soft_field(a, &k), &soft_field(b, &k));
                    if asc { o } else { o.reverse() }
                });
            }
            let total = rows.len() as i64;
            let rows = rows.into_iter().skip(start as usize - 1).take(page_size as usize).collect();
            QueryResult { columns: vec![], rows, total, start, batch: page_size, ids: vec![], sort: Value::Null }
        };
        let cols = f.get("columns").map(|v| v.items()).unwrap_or_default();
        let keys = places(&r.ids);
        let row_env = |en: &Env, i: usize, row: &Value, suffix: usize| {
            let re = en.child(&format!("r{}.{suffix}", keys.get(i).cloned().unwrap_or_else(|| i.to_string())));
            re.set("fv", "row", row.clone());
            re.set("fv", "index", Value::Int(i as i64 + 1));
            re.set("fv", "identifier", r.ids.get(i).cloned().unwrap_or(Value::Int(i as i64 + 1)));
            re
        };
        if let Some(Value::Func(c)) = disable {
            if let Closure::Lazy(x, en) = &*c {
                let mut disabled = vec![];
                for (i, row) in r.rows.iter().enumerate() {
                    disabled.push(Value::Bool(self.eval(x, &row_env(en, i, row, 0))?.truthy()));
                }
                f.insert("disabledRows".into(), Value::list(disabled));
            }
        }
        let mut heads = vec![];
        let mut cells: Vec<Vec<Value>> = vec![vec![]; r.rows.len()];
        for col in &cols {
            let Some(cf) = col.fields() else { continue };
            if let Some(export) = cf.get("exportWhen").filter(|v| !v.is_null() && self.ui.borrow().recheck_queries) {
                if !export.truthy() { continue }
            } else if let Some(Value::Func(c)) = cf.get("showWhen") { if let Closure::Lazy(x, en) = &**c { if !self.eval(x, en)?.truthy() { continue; } } }
            let mut h = cf.clone();
            let val = h.shift_remove("value");
            h.shift_remove("showWhen");
            let bg = h.shift_remove("backgroundColor");
            match h.get("sortField").cloned() { Some(Value::Obj(o)) => { h.insert("sortKey".into(), Value::text(&o.id)); } Some(Value::Text(t)) => { h.insert("sortKey".into(), Value::Text(t)); } _ => {} }
            heads.push(Value::map(h));
            for (i, row) in r.rows.iter().enumerate() {
                let v = match &val {
                    Some(Value::Func(c)) => match &**c {
                        Closure::Lazy(x, en) => {
                            let re = row_env(en, i, row, heads.len());
                            let mut v = self.eval(x, &re)?;
                            if let Some(Value::Func(b)) = &bg { if let Closure::Lazy(b, _) = &**b { let mut m = Fields::new(); m.insert("#t".into(), Value::text("cell")); m.insert("value".into(), v); m.insert("backgroundColor".into(), self.eval(b, &re)?); v = Value::map(m); } }
                            v
                        }
                        _ => Value::Null,
                    },
                    _ => Value::Null,
                };
                cells[i].push(v);
            }
        }
        f.shift_remove("data");
        if let Some(s) = shown { f.insert("sort".into(), Value::map([("key".to_string(), match s.field("field") { Some(Value::Obj(o)) => Value::text(&o.id), v => v.cloned().unwrap_or(Value::Null) }), ("ascending".to_string(), s.field("ascending").cloned().unwrap_or(Value::Bool(false)))].into_iter().collect())); }
        if let Some(s) = saved("search") { f.insert("search".into(), s); }
        f.insert("columns".into(), Value::list(heads));
        f.insert("rows".into(), Value::Map(Arc::new([("cells".to_string(), Value::list(cells.into_iter().map(|c| Value::map([("c".to_string(), Value::list(vec![])), ("v".to_string(), wrap(c))].into_iter().collect())).collect()))].into_iter().collect())));
        f.insert("ids".into(), Value::list(r.ids));
        f.insert("totalCount".into(), Value::Int(r.total));
        f.insert("startIndex".into(), Value::Int(r.start));
        f.insert("batch".into(), Value::Int(page_size));
        f.insert("#scope".into(), Value::text(scope));
        Ok(Value::map(f))
    }

    /// Collects every record field an expression mentions, including in the rules it calls.
    pub fn record_fields(&self, e: &Arc<Expr>, out: &mut Vec<Value>, seen: &mut std::collections::HashSet<String>) {
        let mut rules = vec![];
        let mut add = |v: Option<Value>| if let Some(v) = v { if matches!(&v, Value::Obj(o) if o.kind == "recordField" || o.kind == "recordRelationship") && !out.contains(&v) { out.push(v) } };
        walk(e, &mut |x| match &x.kind {
            ExprKind::Ref(id) if id.contains("record-") => add(self.host.stored_ref(id)),
            ExprKind::Ref(id) if sysrule(id).is_none() => rules.extend(self.host.rule_by_id(id)),
            ExprKind::Name(d, n) if d == "recordtype" => add(self.host.name_ref(d, n)),
            ExprKind::Name(d, n) if d == "rule" => rules.extend(self.host.rule_by_name(n)),
            ExprKind::Dot(..) => if let Some((d, r)) = record_chain(x) { add(self.host.name_ref(&d, &r)) },
            _ => {}
        });
        for r in rules { if seen.len() < 500 && seen.insert(r.uuid.clone()) { if let Body::Expr(b) = &r.body { self.record_fields(b, out, seen) } } }
    }

    fn run_decision(&self, def: &Value, inputs: &Value, env: &Env) -> Result<Value> {
        let get = |v: &Value, k: &str| v.field(k).cloned().unwrap_or(Value::Null);
        let mut given = HashMap::new();
        for i in inputs.items() { given.insert(get(&i, "decisionInputId").int(), get(&i, "value")); }
        let outs = get(def, "outputs").items();
        let row = |r: &Value| -> Fields {
            let mut f = Fields::new();
            for o in &outs { f.insert(get(o, "name").to_text(), r.items().iter().find(|x| get(x, "decisionOutputId").int() == get(o, "id").int()).map_or(Value::Null, |x| get(x, "value"))); }
            f
        };
        let mut hits = vec![];
        for r in get(def, "rules").items() {
            let ok = get(&r, "inputs").items().iter().all(|c| {
                let v = given.get(&get(c, "decisionInputId").int()).cloned().unwrap_or(Value::Null);
                let op = get(c, "operator");
                let name = get(&op, "operator"); let name = name.field("value").cloned().unwrap_or(name).to_text();
                let (a, b) = (get(&op, "value1"), get(&op, "value2"));
                let c = |x: &Value| compare(&v, x);
                match name.as_str() {
                    "" | "ANY" => true,
                    "EQUALS" | "EQUAL" => c(&a) == Some(Ordering::Equal),
                    "NOT_EQUALS" | "NOT_EQUAL" => c(&a) != Some(Ordering::Equal),
                    "LESS_THAN" => c(&a) == Some(Ordering::Less), "GREATER_THAN" => c(&a) == Some(Ordering::Greater),
                    "LESS_THAN_OR_EQUAL" | "LESS_THAN_EQUALS" => c(&a).is_some_and(|o| o.is_le()), "GREATER_THAN_OR_EQUAL" | "GREATER_THAN_EQUALS" => c(&a).is_some_and(|o| o.is_ge()),
                    // Appian's documentation: "from" includes both ends, "between" excludes them
                    "FROM" => c(&a).is_some_and(|o| o.is_ge()) && c(&b).is_some_and(|o| o.is_le()),
                    "BETWEEN" => c(&a).is_some_and(|o| o.is_gt()) && c(&b).is_some_and(|o| o.is_lt()),
                    "IN" => a.items().iter().any(|x| compare(x, &v) == Some(Ordering::Equal)),
                    "IS_NULL" => v.is_empty(), "IS_NOT_NULL" => !v.is_empty(),
                    _ => false,
                }
            });
            if ok { hits.push(row(&get(&r, "outputs"))); }
        }
        let _ = env;
        let policy = get(def, "hitPolicy"); let policy = policy.field("value").cloned().unwrap_or(policy).to_text();
        // Appian's documentation: one output returns its own value, several return a map keyed by name.
        // Rule order returns every match: a list of values, or a list of maps
        let one = |mut f: Fields| match &outs[..] { [o] => f.shift_remove(&get(o, "name").to_text()).unwrap_or(Value::Null), _ => Value::map(f) };
        Ok(match policy.as_str() {
            "RULE_ORDER" | "COLLECT" | "OUTPUT_ORDER" => {
                let defaults = get(def, "defaultOutputs");
                if hits.is_empty() && !defaults.is_empty() { hits.push(row(&defaults)) }
                Value::list(hits.into_iter().flat_map(|f| match one(f) { Value::List(l) => l.to_vec(), v => vec![v] }).collect())
            }
            "UNIQUE" if hits.len() > 1 => return Err(ExprError::new("More than one row of this decision matches, but it only allows one")),
            _ => one(hits.into_iter().next().unwrap_or_else(|| row(&get(def, "defaultOutputs")))),
        })
    }

    // ---- Saving -------------------------------------------------------

    /// Finds the variable an expression points at, if it can be saved into.
    pub fn target_of(&self, e: &Arc<Expr>, env: &Env) -> Result<Option<Target>> {
        Ok(match &e.kind {
            ExprKind::Name(d, n) => env.get(d, n).and_then(|b| b.target),
            ExprKind::Dot(a, n) => self.target_of(a, env)?.map(|mut t| { t.path.push(Value::text(n)); t }),
            ExprKind::Index(a, i) => match self.target_of(a, env)? {
                None => None,
                Some(mut t) => {
                    let i = self.eval(i, env)?;
                    match &i { Value::Obj(o) => t.path.extend(self.host.field_path(&o.id).unwrap_or_default().into_iter().map(Value::text)), _ => t.path.push(i) }
                    Some(t)
                }
            },
            _ => None,
        })
    }

    /// The record type or custom data type an input of type `ty` holds, or None for text, numbers, lists and the like.
    pub fn structure(&self, ty: &str) -> Option<Arc<str>> {
        if let Some(id) = ty.strip_prefix("{urn:com:appian:recordtype:datatype}") { return (!id.ends_with("list")).then(|| id.into()) }
        if !ty.starts_with('{') || ty.ends_with("?list") || ty.starts_with("{http://www.appian.com/ae/types/") || ty.starts_with("{http://www.w3.org/") { return None }
        (!self.host.type_fields(ty).is_empty()).then(|| ty.into())
    }
    // Follow supplied values only. Recursive type declarations do not create
    // children, and omitted fields must stay absent on a partial entity update.
    pub(crate) fn cast_field(&self, value: &Value, ty: &str, depth: usize) -> Result<Value> {
        if depth > 16 { return Err(ExprError::new("Data types are nested more than 16 deep")) }
        if let Some(one) = ty.strip_suffix("?list").or_else(|| ty.strip_suffix("[]")) {
            return Ok(Value::list(value.flattened()?.iter().map(|x| self.cast_field(x, one, depth)).collect::<Result<_>>()?))
        }
        let Some(input) = value.fields() else { return value.cast(ty) };
        let fields = self.host.type_fields(ty);
        if fields.is_empty() { return value.cast(ty) }
        let mut out = Fields::new();
        for (key, v) in input {
            let Some((name, kind)) = fields.iter().find(|(n, _)| n.eq_ignore_ascii_case(key)) else { continue };
            let v = field_input(v, kind, name, ty)?;
            if out.insert(name.clone(), self.cast_field(v, kind, depth + 1)?).is_some() {
                return Err(ExprError::new(format!("Duplicate field {name} in {ty}")));
            }
        }
        Ok(Value::Typed(Arc::from(ty), Arc::new(out)))
    }

    /// A map given to an input of a custom data type becomes a value of that type, as in Appian: declared field names,
    /// declared field types, and null for the fields it leaves out.
    fn shape(&self, v: Value, ty: &str) -> Value {
        if let (Value::List(l), Some(one)) = (&v, ty.strip_suffix("?list")) {
            return if l.iter().any(|x| matches!(x, Value::Map(_))) { Value::list(l.iter().map(|x| self.shape(x.clone(), one)).collect()) } else { v }
        }
        let Value::Map(f) = &v else { return v };
        if ty.starts_with("{urn:com:appian:recordtype:datatype}") { return v }
        let Some(id) = self.structure(ty) else { return v };
        let types = self.host.type_fields(ty);
        let fields = f.iter().map(|(k, x)| match types.iter().find(|(n, _)| n.eq_ignore_ascii_case(k)) {
            Some((n, t)) => (n.clone(), x.clone().coerce(t).unwrap_or(Value::Null)),
            None => (k.clone(), x.clone()),
        }).collect();
        Value::Typed(id, Arc::new(fields))
    }

    pub fn save_to(&self, t: &Target, v: &Value, env: &Env) -> Result<()> {
        let new = {
            let ui = self.ui.borrow();
            let cur = ui.vars.get(&t.scope).and_then(|s| s.get(&t.name)).map_or(Value::Null, |x| x.0.clone());
            // As in Appian, saving into a field of an empty record input makes a record of its type
            let cur = match (&cur, &t.ty) { (Value::Null, Some(ty)) if !t.path.is_empty() && !Value::encrypted_type(ty) => Value::Typed(ty.clone(), Arc::new(Fields::new())), _ => cur };
            // A single match from an indexed list is still a list. Store its
            // element when assigning it to a scalar custom data type field.
            let value = match (&cur, t.path.as_slice(), v) {
                (Value::Typed(ty, _), [Value::Text(name)], Value::List(items)) if items.len() == 1 &&
                    self.host.type_fields(ty).iter().any(|(k, field)| k.eq_ignore_ascii_case(name) && !field.ends_with("?list") && !any_type(field)) => &items[0],
                _ => v,
            };
            let new = set_path(&cur, &t.path, value)?;
            new.check_nesting()?;
            match t.ty.as_deref() {
                Some(ty) if Value::encrypted_type(ty) => new.cast(ty)?,
                _ => new,
            }
        };
        let mut ui = self.ui.borrow_mut();
        let slot = ui.vars.entry(t.scope.clone()).or_default().entry(t.name.clone()).or_insert((Value::Null, 1));
        slot.0 = new.clone();
        drop(ui);
        env.update_target(t, &new);
        Ok(())
    }

    /// Runs a saveInto expression. `value` becomes save!value.
    pub fn exec_saves(&self, e: &Arc<Expr>, env: &Env, value: &Value) -> Result<()> {
        match &e.kind {
            ExprKind::Lit(_) => Ok(()),
            ExprKind::List(v) => v.iter().try_for_each(|x| self.exec_saves(x, env, value)),
            ExprKind::Name(d, n) => {
                let Some(b) = env.get(d, n) else { return Err(ExprError::at(undefined(d, n), e.span)) };
                if let Some(t) = &b.target { return self.save_to(t, value, env); }
                if let Some((x, en)) = &b.origin { return self.exec_saves(x, en, value); }
                env.bind(d, n, Binding { value: value.clone(), ..b });
                Ok(())
            }
            // target << value is shorthand for a!save(target, value)
            ExprKind::Bin("<<", t, v) => {
                let sv = env.child("");
                sv.set("save", "value", value.clone());
                let f = matches!(v.kind, ExprKind::Call(..));
                let mut x = self.eval(v, &sv)?;
                if f && matches!(&x, Value::Func(_)) { x = self.apply(&x, vec![value.clone()], env)?; }
                self.exec_saves(t, env, &x)
            }
            ExprKind::Dot(..) | ExprKind::Index(..) => match self.target_of(e, env)? { Some(t) => self.save_to(&t, value, env), None => Err(ExprError::at("This can't be saved into", e.span)) },
            ExprKind::Call(c, args) => {
                let name = match &c.kind { ExprKind::Name(d, n) if d == "a" => format!("a!{}", n.to_lowercase()), ExprKind::Name(d, n) if d.is_empty() || d == "fn" => n.to_lowercase(), ExprKind::Ref(id) => sysrule(id).map(|n| format!("a!{}", n.to_lowercase())).unwrap_or_default(), _ => String::new() };
                let find = |name: &str, i: usize| args.iter().find(|a| a.name.as_ref().is_some_and(|x| x.eq_ignore_ascii_case(name))).or_else(|| args.get(i).filter(|a| a.name.is_none())).map(|a| &a.value);
                let sv = env.child("");
                sv.set("save", "value", value.clone());
                match name.as_str() {
                    "a!save" => {
                        let v = match find("value", 1) { Some(v) => self.save_value(v, &sv)?, None => value.clone() };
                        find("target", 0).map_or(Ok(()), |t| self.exec_saves(t, env, &v))
                    }
                    "if" => {
                        let c = find("condition", 0).map_or(Ok(Value::Null), |c| self.eval(c, &sv))?;
                        let b = if c.truthy() { find("valueIfTrue", 1) } else { find("valueIfFalse", 2) };
                        b.map_or(Ok(()), |b| self.exec_saves(b, env, value))
                    }
                    "a!foreach" => {
                        let source = find("items", 0).map_or(Ok(Value::Null), |c| self.eval(c, &sv))?;
                        let rows = EachRows::new(&source);
                        let Some(x) = find("expression", 1) else { return Ok(()) };
                        rows.items.iter().enumerate().try_for_each(|(i, it)| self.exec_saves(x, &self.each_env(&sv, e.id, it.clone(), i, &rows, find("items", 0)), value))
                    }
                    _ => {
                        // A smart service: run it, then its onSuccess or onError saves
                        self.save_value(e, &sv).map(|_| ())
                    }
                }
            }
            _ => Err(ExprError::at("This can't be saved into", e.span)),
        }
    }
    fn save_value(&self, e: &Arc<Expr>, env: &Env) -> Result<Value> {
        let was = self.saving.replace(true);
        let result = self.eval(e, env);
        self.saving.set(was);
        result
    }
}

fn lit(v: Value) -> Arc<Expr> { Arc::new(Expr { kind: ExprKind::Lit(v), span: (0, 0), id: 0 }) }
// Use the same group keys as the record query, before formatting labels or links.
fn fill_intervals(cats: &mut Vec<Value>, interval: &str) -> Result<()> {
    if cats.len() < 2 { return Ok(()) }
    let month = matches!(interval, "MONTH" | "MONTH_DATE" | "MONTH_TEXT" | "MONTH_SHORT_TEXT");
    let day = matches!(interval, "DATE" | "DATE_SHORT_TEXT");
    if !month && !day && !matches!(interval, "YEAR" | "MONTH_OF_YEAR") { return Ok(()) }
    let null = cats.iter().any(Value::is_null);
    cats.retain(|v| !v.is_null());
    cats.sort_by(crate::value::order);
    if let (Some(first), Some(last)) = (cats.first(), cats.last()) {
        let mut key = first.clone();
        let mut filled = vec![];
        while crate::value::order(&key, last).is_lt() {
            if filled.len() >= 4999 { return Err(ExprError::new("Choose a shorter chart range or a larger interval")) }
            filled.push(key.clone());
            let next = if month {
                chrono::NaiveDate::parse_from_str(&format!("{}-01", key.to_text()), "%Y-%m-%d").ok()
                    .and_then(|d| d.checked_add_months(chrono::Months::new(1))).map(|d| Value::text(d.format("%Y-%m").to_string()))
            } else if day { key.date().and_then(|d| d.succ_opt()).map(Value::Date) }
            else { key.int().and_then(|n| n.checked_add(1)).map(Value::Int) };
            key = next.ok_or_else(|| ExprError::new("Invalid chart interval"))?;
        }
        filled.push(last.clone());
        *cats = filled;
    }
    if null { cats.push(Value::Null); }
    Ok(())
}

fn wrap(cells: Vec<Value>) -> Value {
    // Lists flatten, so each cell travels as its own entry of a map
    Value::map(cells.into_iter().enumerate().map(|(i, c)| (i.to_string(), c)).collect())
}
fn special(n: &str) -> bool { matches!(n, "if" | "and" | "or" | "choose" | "load" | "with" | "override_exception_appian_internal") }
fn is_save(e: &Arc<Expr>) -> bool {
    match &e.kind {
        ExprKind::Call(c, _) => match &c.kind { ExprKind::Name(d, n) => d == "a" && n.eq_ignore_ascii_case("save"), ExprKind::Ref(id) => sysrule(id) == Some("save"), _ => false },
        ExprKind::Bin("<<", ..) => true,
        ExprKind::List(v) => v.iter().any(is_save),
        _ => false,
    }
}
/// `recordType!Case.fields.title` written with dots, as domain and path.
fn record_chain(e: &Arc<Expr>) -> Option<(String, String)> {
    match &e.kind {
        ExprKind::Name(d, n) if matches!(d.as_str(), "recordtype" | "site" | "portal") => Some((d.clone(), n.clone())),
        ExprKind::Dot(a, n) => record_chain(a).map(|(d, r)| (d, format!("{r}.{n}"))),
        _ => None,
    }
}
struct EachRows { items: Vec<Value>, ids: Vec<Value>, subset: bool, places: Vec<String> }
impl EachRows {
    fn new(source: &Value) -> Self {
        if let (Some(data), Some(_)) = (source.field("data"), source.field("totalCount")) {
            let ids = source.field("identifiers").map(Value::items).unwrap_or_default();
            Self { items: data.items(), places: places(&ids), ids, subset: true }
        } else { Self { items: source.items(), ids: vec![], subset: false, places: vec![] } }
    }
    fn place(&self, i: usize) -> String { self.places.get(i).cloned().unwrap_or_else(|| i.to_string()) }
}
/// What tells the rows of a list apart in component IDs. A record's key keeps a link on the record it was shown for when
/// other rows come or go meanwhile. Rows without a key of their own go by position; web/render.js knows those by the digit
/// they start with.
fn places(ids: &[Value]) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let keys: Vec<String> = ids.iter().map(|v| match v { Value::Int(_) | Value::Text(_) => v.to_text(), _ => String::new() }).collect();
    if keys.iter().all(|k| (1..=64).contains(&k.len()) && k.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')) && seen.insert(k)) {
        keys.iter().map(|k| format!("k{k}")).collect()
    } else { vec![] }
}

pub fn subset(r: QueryResult) -> Value {
    let mut fields: Fields = [("startIndex", Value::Int(r.start)), ("batchSize", Value::Int(r.batch)), ("sort", r.sort), ("totalCount", Value::Int(r.total)), ("data", Value::list(r.rows)), ("identifiers", Value::list(r.ids))].into_iter().map(|(k, v)| (k.to_string(), v)).collect();
    if !r.columns.is_empty() { fields.insert("columnConfigs".into(), Value::list(r.columns)); }
    Value::map(fields)
}
fn pick(v: &Value, i: usize) -> Value { if let Value::List(l) = v { if l.is_empty() { Value::Null } else { l[i % l.len()].clone() } } else { v.clone() } }
pub fn num(v: &Value) -> Result<f64> { v.num().ok_or_else(|| ExprError::new(format!("Expected a number, but got {}", if v.is_null() { "null".into() } else { format!("{} “{}”", v.type_name(), v.to_text()) }))) }
pub fn map1(v: &Value, f: &dyn Fn(&Value) -> Result<Value>) -> Result<Value> {
    if let Value::List(l) = v { Ok(Value::list(l.iter().map(f).collect::<Result<_>>()?)) } else { f(v) }
}
/// A field, or null when it is missing.
/// Type name of maps where a missing field is null instead of an error.
pub const OPEN: &str = "#open";
pub fn soft_field(v: &Value, n: &str) -> Value {
    match v {
        Value::List(l) => { let mut out = vec![]; for x in l.iter() { match soft_field(x, n) { Value::List(y) => out.extend(y.iter().cloned()), y => out.push(y) } } Value::list(out) }
        _ => v.field(n).cloned().unwrap_or(Value::Null),
    }
}
pub fn get_field(v: &Value, n: &str) -> Result<Value> {
    match v {
        Value::Null => Ok(Value::Null),
        Value::List(l) => { let mut out = vec![]; for x in l.iter() { match get_field(x, n)? { Value::List(y) => out.extend(y.iter().cloned()), y => out.push(y) } } Ok(Value::list(out)) }
        Value::Typed(..) => Ok(v.field(n).cloned().unwrap_or(Value::Null)),
        Value::Map(_) => v.field(n).cloned().ok_or_else(|| ExprError::new(format!("There is no field named {n}"))),
        _ => Err(ExprError::new(format!("{} has no field named {n}", v.type_name()))),
    }
}
/// Returns a copy with the value at a path replaced. Lists grow when needed.
pub fn set_path(cur: &Value, path: &[Value], v: &Value) -> Result<Value> {
    let Some((h, rest)) = path.split_first() else { return Ok(v.clone()) };
    if let Value::Text(k) = h {
        let (ty, mut f) = match cur {
            Value::Typed(t, f) => (Some(t.clone()), f.as_ref().clone()),
            Value::Map(f) => (None, f.as_ref().clone()),
            Value::Null => (None, Fields::new()),
            Value::List(l) if l.len() <= 1 => return Ok(Value::list(vec![set_path(l.first().unwrap_or(&Value::Null), path, v)?])),
            _ => return Err(ExprError::new(format!("Can't save a field named {k} into {}", cur.type_name()))),
        };
        let key = f.keys().find(|x| x.eq_ignore_ascii_case(k)).cloned().unwrap_or_else(|| k.to_string());
        let nv = set_path(f.get(&key).unwrap_or(&Value::Null), rest, v)?;
        f.insert(key, nv);
        return Ok(match ty { Some(t) => Value::Typed(t, Arc::new(f)), None => Value::map(f) });
    }
    let i = h.int().filter(|i| *i > 0 && *i < 100_000).ok_or_else(|| ExprError::new("Can't save to this position in a list"))? as usize;
    let mut l = cur.items();
    while l.len() < i { l.push(Value::Null); }
    l[i - 1] = set_path(&l[i - 1], rest, v)?;
    Ok(Value::list(l))
}

impl Ctx<'_> {
    pub fn binary(&self, op: &str, a: &Value, b: &Value) -> Result<Value> {
        binary_with_budget(op, a, b, &self.decryptions)
    }
}

pub fn binary(op: &str, a: &Value, b: &Value) -> Result<Value> {
    binary_with_budget(op, a, b, &Cell::new(0))
}

fn binary_with_budget(op: &str, a: &Value, b: &Value, used: &Cell<u8>) -> Result<Value> {
    // Infinity less infinity and the like have no answer, which is null in Appian
    Ok(match operate(op, a, b, used)? { Value::Dec(x) if x.is_nan() => Value::Null, v => v })
}
fn operate(op: &str, a: &Value, b: &Value, used: &Cell<u8>) -> Result<Value> {
    if op != "&" {
        if let (Value::List(_), _) | (_, Value::List(_)) = (a, b) {
            let (x, y) = (a.items(), b.items());
            if x.is_empty() && y.is_empty() { return Ok(if matches!(op, "=" | "<>" | "<" | ">" | "<=" | ">=") { Value::Bool(op == "=") } else { Value::list(vec![]) }); }
            if x.is_empty() || y.is_empty() { return Ok(if op == "=" || op == "<>" { Value::Bool((op == "=") == (a.is_empty() && b.is_empty())) } else { Value::list(vec![]) }); }
            let n = x.len().max(y.len());
            let v = (0..n).map(|i| binary_with_budget(op, &x[i % x.len()], &y[i % y.len()], used)).collect::<Result<Vec<_>>>()?;
            return Ok(if n == 1 { v.into_iter().next().unwrap() } else { Value::list(v) });
        }
    }
    let nullable = a.is_null() || b.is_null();
    Ok(match op {
        "&" => { let (x, y) = (a.to_text(), b.to_text()); crate::functions::fits(x.len() + y.len())?; Value::text(x + &y) }
        "=" | "<>" if matches!(a, Value::Encrypted(_)) || matches!(b, Value::Encrypted(_)) => {
            let open = |v: &crate::encrypted::EncryptedText| {
                if used.get() >= 20 { return Err(ExprError::new("Encrypted Text comparison limit exceeded (20 decryptions)")) }
                used.set(used.get() + 1);
                v.open()
            };
            let same = match (a, b) {
                (Value::Encrypted(x), Value::Encrypted(y)) => crate::encrypted::equal(&open(x)?, &open(y)?),
                (Value::Encrypted(x), Value::Text(y)) | (Value::Text(y), Value::Encrypted(x)) => crate::encrypted::equal(&open(x)?, y),
                _ => false,
            };
            Value::Bool(same == (op == "="))
        }
        "=" => Value::Bool(compare(a, b) == Some(Ordering::Equal)),
        "<>" => Value::Bool(compare(a, b) != Some(Ordering::Equal)),
        "<" => Value::Bool(compare(a, b) == Some(Ordering::Less)),
        ">" => Value::Bool(compare(a, b) == Some(Ordering::Greater)),
        "<=" => Value::Bool(compare(a, b).is_some_and(|o| o.is_le())),
        ">=" => Value::Bool(compare(a, b).is_some_and(|o| o.is_ge())),
        _ if nullable => Value::Null,
        "+" | "-" => {
            let sg = if op == "+" { 1.0 } else { -1.0 };
            match (a, b) {
                (Value::Int(x), Value::Int(y)) => (if op == "+" { x.checked_add(*y) } else { x.checked_sub(*y) }).map_or(Value::Null, Value::Int),
                (Value::Date(x), Value::Date(y)) if op == "-" => Value::Int((*x - *y).num_days()),
                (Value::DateTime(_), Value::DateTime(_) | Value::Date(_)) | (Value::Date(_), Value::DateTime(_)) if op == "-" => Value::Interval((a.datetime().unwrap() - b.datetime().unwrap()).num_milliseconds()),
                (Value::Date(x), _) => Value::Date(crate::functions::days_after(*x, (sg * num(b)?) as i64)?),
                (_, Value::Date(y)) if op == "+" => Value::Date(crate::functions::days_after(*y, num(a)? as i64)?),
                (Value::DateTime(x), _) => Value::DateTime(crate::functions::ms_after(*x, sg * num(b)? * 86_400_000.0)?),
                (_, Value::DateTime(y)) if op == "+" => Value::DateTime(crate::functions::ms_after(*y, num(a)? * 86_400_000.0)?),
                (Value::Time(_), Value::Time(_)) if op == "-" => Value::Interval((num(a)? - num(b)?) as i64),
                (Value::Time(_), Value::Interval(ms)) => crate::value::ms_time(num(a)? as i64 + sg as i64 * (ms % crate::interval::DAY)),
                (Value::Interval(ms), Value::Time(_)) if op == "+" => crate::value::ms_time(num(b)? as i64 + ms % crate::interval::DAY),
                (Value::Interval(x), Value::Interval(y)) => (if op == "+" { x.checked_add(*y) } else { x.checked_sub(*y) }).map_or(Value::Null, Value::Interval),
                (Value::Time(_), _) => crate::value::ms_time((num(a)? + sg * num(b)?) as i64),
                _ => Value::Dec(num(a)? + sg * num(b)?),
            }
        }
        "*" => match (a, b) { (Value::Int(x), Value::Int(y)) => x.checked_mul(*y).map_or(Value::Null, Value::Int), _ => Value::Dec(num(a)? * num(b)?) },
        "/" => { let d = num(b)?; if d == 0.0 { return Err(ExprError::new("Can't divide by zero")); } Value::Dec(num(a)? / d) }
        "^" => Value::Dec(num(a)?.powf(num(b)?)),
        _ => return Err(ExprError::new(format!("Unknown operator {op}"))),
    })
}

/// Constructors and embedded entity writes accept the same scalar input.
/// Many functions return a list even when they find just one item.
pub fn field_input<'a>(v: &'a Value, kind: &str, name: &str, ty: &str) -> Result<&'a Value> {
    match v {
        Value::List(l) if !kind.ends_with("?list") && !kind.ends_with("[]") && !any_type(kind) => match l.as_slice() {
            [] => Ok(&Value::Null),
            [one] => Ok(one),
            _ => Err(ExprError::new(format!("{name} in {ty} needs a single value"))),
        },
        v => Ok(v),
    }
}

/// Variant and Any Type fields hold whatever they're given, lists included
pub fn any_type(ty: &str) -> bool {
    let t = ty.rsplit(['}', ':', '?']).next().unwrap_or(ty).to_ascii_lowercase();
    matches!(t.as_str(), "anytype" | "variant" | "any")
}

#[cfg(test)]
mod grid_tests {
    use super::*;

    struct Records;
    impl Host for Records {
        fn user_filters(&self, _: &str, _: &[String]) -> Result<Vec<Value>> {
            Ok(Ctx::new(self).run(r#"{
                a!map(id:"size", default:"2", options:a!map(id:"2", label:"Small", filter:a!queryFilter(field:"size", operator:"=", value:2))),
                a!map(id:"due", kind:"dateRange", field:"due", dateTime:true, default:{"2026-02-01","2026-02-03"})
            }"#, &Env::root())?.items())
        }
        fn query(&self, _: &str, q: &Fields) -> Result<QueryResult> {
            // Echo the predicates as rows so the test can inspect what reached the query.
            let rows = q.get("filters").map(Value::items).unwrap_or_default();
            Ok(QueryResult { total: rows.len() as i64, rows, columns: vec![], ids: vec![], start: 1, batch: 10, sort: Value::Null })
        }
    }

    #[test]
    fn event_interval_wakes_an_idle_screen_without_delaying_other_timers() {
        let ctx = Ctx::new(&NullHost);
        let env = Env::root();
        ctx.run("a!eventHistoryListField(refreshInterval:3)", &env).unwrap();
        assert_eq!(ctx.next_refresh.get(), Some(ctx.now_ms + 180000));
        ctx.run("a!eventHistoryListField(refreshInterval:5)", &env).unwrap();
        assert_eq!(ctx.next_refresh.get(), Some(ctx.now_ms + 180000));
        assert!(ctx.run("a!eventHistoryListField(refreshInterval:0)", &env).is_err());
    }

    #[test]
    fn positional_display_components_keep_values_and_visibility() {
        let ctx = Ctx::new(&NullHost);
        let env = Env::root();
        for (expression, key, expected) in [
            (r##"a!tagItem("Open", "#ABC")"##, "text", "Open"),
            ("a!gaugeFraction(16)", "denominator", "16"),
            (r#"a!documentDownloadLink("letter")"#, "document", "letter"),
            (r#"a!documentDownloadLink("Read","letter")"#, "document", "letter"),
            (r#"a!startProcessLink("Run","p",null,"Done")"#, "bannerMessage", "Done"),
        ] {
            assert_eq!(ctx.run(expression, &env).unwrap().field(key).unwrap().to_text(), expected);
        }
        assert!(ctx.run(r#"a!documentDownloadLink("Read",error("hidden"),false)"#, &env).unwrap().is_null());
        assert!(ctx.run(r#"a!startProcessLink("Run",error("hidden"),null,false)"#, &env).unwrap().is_null());
        let form = ctx.run("a!formLayout(null,false,false,null,true,{},null,false)", &env).unwrap();
        assert_eq!(form.field("focusOnFirstInput"), Some(&Value::Bool(false)));
    }

    #[test]
    fn cards_bind_the_sorted_row_and_hide_unavailable_options() {
        let ctx = Ctx::new(&NullHost);
        let field = ctx.run(r#"a!cardChoiceField(data:{a!map(code:5),a!map(code:2),a!map(code:3)},
            sort:a!sortInfo(field:"code",ascending:true),
            cardTemplate:a!cardTemplateTile(id:fv!data.code,primaryText:"Row " & fv!index,showWhen:fv!data.code<>3))"#, &Env::root()).unwrap();
        let cards = field.field("data").unwrap().items();
        assert_eq!(cards.len(), 2);
        assert_eq!(cards[0].field("id").unwrap().int(), Some(2));
        assert_eq!(cards[1].field("primaryText").unwrap().to_text(), "Row 3");
        assert!(cards[0].field("code").is_none());
    }

    #[test]
    fn record_action_defaults_and_visibility() {
        let ctx = Ctx::new(&NullHost);
        let run = |s| ctx.run(s, &Env::root()).unwrap();
        let field = run("a!recordActionField(actions:a!recordActionItem(identifier:{2,4}),style:null)");
        for (k, v) in [("style","TOOLBAR"), ("display","LABEL_AND_ICON"), ("openActionsIn","DIALOG")] {
            assert_eq!(field.field(k).unwrap().to_text(), v);
        }
        assert!(field.field("actions").unwrap().field("disabled").unwrap().truthy());
        assert!(run("a!recordActionItem(action:1/0, showWhen:false)").is_null());
        assert!(run("a!recordActionField(actions:1/0, showWhen:false)").is_null());
        assert_eq!(run(r#"a!recordActionField(openActionsIn:"NEW_TAB")"#).field("openActionsIn").unwrap().to_text(), "NEW_TAB");
    }

    #[test]
    fn grid_action_uses_the_current_selection() {
        let ctx = Ctx::new(&Records);
        let env = Env::root();
        env.set("ri", "type", Value::obj("recordType", "sample"));
        for ids in ["{}", "{7}", "{7,9}"] {
            let field = ctx.run(&format!("a!gridField(data:ri!type,recordActions:a!recordActionItem(identifier:fv!identifier),selectable:true,selectionValue:{ids})"), &env).unwrap();
            let action = field.field("recordActions").unwrap();
            assert_eq!(action.field("disabled").is_some_and(Value::truthy), ids != "{7}");
            if ids == "{7}" { assert_eq!(action.field("identifier"), Some(&Value::Int(7))); }
        }
    }

    #[test]
    fn upload_metadata_is_per_file() {
        let ctx = Ctx::new(&NullHost);
        let field = ctx.run(r#"a!fileUploadField(fileNames:{"x/y","z"}, fileDescriptions:"Part: " & fv!index)"#, &Env::root()).unwrap();
        let docs = [Value::obj("document", "a"), Value::obj("document", "b")];
        assert_eq!(ctx.file_metadata(&field, &docs).unwrap(), vec![
            (Some("x_y".into()), Some("Part: 1".into())), (Some("z".into()), Some("Part: 2".into()))]);
        let field = ctx.run(r#"a!signatureField(fileDescription:"Signed")"#, &Env::root()).unwrap();
        assert_eq!(ctx.file_metadata(&field, &docs[..1]).unwrap(), vec![(None, Some("Signed".into()))]);
    }

    #[test]
    fn kpi_uses_raw_values_for_trend_expressions() {
        let ctx = Ctx::new(&NullHost);
        let kpi = ctx.run(r#"a!kpiField(primaryMeasure:15,secondaryMeasure:12,trend:"PERCENTAGE",
            trendFormat:fv!value & " points", trendColor:if(fv!primaryMeasure>fv!secondaryMeasure,"POSITIVE","NEGATIVE"))"#, &Env::root()).unwrap();
        assert_eq!(kpi.field("trendValue").unwrap().num(), Some(25.));
        assert_eq!(kpi.field("trendFormat").unwrap().to_text(), "25 points");
        assert_eq!(kpi.field("trendColor").unwrap().to_text(), "POSITIVE");
        let zero = ctx.run(r#"a!kpiField(primaryMeasure:1,secondaryMeasure:0,trend:"PERCENTAGE")"#, &Env::root()).unwrap();
        assert!(zero.field("trendValue").is_none());
        let auto = ctx.run("a!kpiField(primaryMeasure:7,secondaryMeasure:0)", &Env::root()).unwrap();
        assert_eq!(auto.field("trendValue").unwrap().num(), Some(7.));
        assert!(!auto.field("trendPercent").unwrap().truthy());
        let hidden = ctx.run(r#"a!kpiField(primaryMeasure:7,secondaryMeasure:3,trend:"NONE",trendIcon:1/0)"#, &Env::root()).unwrap();
        assert!(hidden.field("trendValue").is_none() && hidden.field("trendIcon").is_none());
    }

    #[test]
    fn positional_display_settings() {
        let ctx = Ctx::new(&NullHost);
        for (expr, key, value) in [
            (r#"a!buttonWidget("Go","SOLID")"#, "style", "SOLID"),
            (r#"a!sectionLayout("Tools", "Inside")"#, "contents", "Inside"),
            (r#"a!richTextDisplayField("Help","ABOVE","","END","Hello")"#, "value", "Hello"),
            (r#"a!pickerFieldRecords("Bin","ABOVE","Choose","Tip","Find a bin")"#, "placeholder", "Find a bin"),
            (r#"a!pickerFieldFolders("Where","ABOVE","Pick")"#, "instructions", "Pick"),
            (r#"a!integerField("Total","",false,false,false,8)"#, "value", "8"),
            (r#"a!pickerFieldUsers("Owner","Choose one")"#, "instructions", "Choose one"),
            (r#"a!gridField("List","ABOVE","","Tip","Empty",{}, {})"#, "emptyGridMessage", "Empty"),
        ] {
            assert_eq!(ctx.run(expr, &Env::root()).unwrap().field(key).unwrap().to_text(), value);
        }
    }

    #[test]
    fn chart_formats_values_without_changing_points() {
        let ctx = Ctx::new(&Records);
        for kind in ["line", "column", "bar", "area", "pie"] {
            let source = format!(r#"a!{kind}ChartField(data:a!map(filters:a!map(g0:"Tin",m0:12)),config:a!{kind}ChartConfig(primaryGrouping:a!grouping(field:"bin"),measures:a!measure(function:"SUM",field:"cost",formatValue:fv!value & " kg")))"#);
            let chart = ctx.run(&source, &Env::root()).unwrap();
            let series = &chart.field("series").unwrap().items()[0];
            assert_eq!(series.field("data").unwrap().items()[0].int(), Some(12));
            assert_eq!(series.field("display").unwrap().items()[0].to_text(), "12 kg");
            if kind != "pie" { assert_eq!(chart.field("tickDisplay").unwrap().items()[1].to_text(), "5 kg"); }
        }
    }

    #[test]
    fn stacked_axis_uses_the_sum_and_points_keep_their_own_formats() {
        let ctx = Ctx::new(&Records);
        let chart = ctx.run(r#"a!areaChartField(data:a!map(filters:a!map(g0:"Tin",m0:6,m1:8)),
            config:a!areaChartConfig(primaryGrouping:a!grouping(field:"bin"),measures:{
                a!measure(function:"SUM",field:"first",formatValue:fv!value & " m"),
                a!measure(function:"SUM",field:"second",formatValue:"DECIMAL")}))"#, &Env::root()).unwrap();
        assert_eq!(chart.field("tickDisplay").unwrap().items().last().unwrap().to_text(), "15 m");
        let series = chart.field("series").unwrap().items();
        assert_eq!(series[0].field("display").unwrap().items()[0].to_text(), "6 m");
        assert_eq!(series[1].field("display").unwrap().items()[0].to_text(), "DECIMAL");
    }

    #[test]
    fn chart_fills_calendar_gaps_before_formatting() {
        let mut cats = vec![Value::text("2026-02"), Value::text("2025-12")];
        fill_intervals(&mut cats, "MONTH_SHORT_TEXT").unwrap();
        assert_eq!(cats.iter().map(Value::to_text).collect::<Vec<_>>(), ["2025-12","2026-01","2026-02"]);
        assert!(fill_intervals(&mut vec![Value::Int(1), Value::Int(9000)], "YEAR").is_err());
    }

    #[test]
    fn grid_export_visibility_overrides_display() {
        let ctx = Ctx::new(&NullHost);
        let expr = "a!gridField(data:{1},columns:{a!gridColumn(value:1,exportWhen:false),a!gridColumn(value:2,showWhen:false,exportWhen:true),a!gridColumn(value:3,showWhen:false)})";
        for download in [false, true] {
            ctx.ui.borrow_mut().recheck_queries = download;
            let grid = ctx.run(expr, &Env::root()).unwrap();
            let row = grid.field("rows").unwrap().field("cells").unwrap().items();
            assert_eq!(grid.field("columns").unwrap().items().len(), 1);
            assert_eq!(row[0].field("v").unwrap().field("0").unwrap().int(), Some(if download { 2 } else { 1 }));
        }
    }

    #[test]
    fn filter_defaults_and_explicit_clear_survive_download_replay() {
        let env = Env::root();
        env.set("ri", "source", Value::obj("recordType", "parts"));
        let expr = r##"a!gridField(data:ri!source, userFilters:"#all", columns:a!gridColumn(value:fv!row.value))"##;
        let ctx = Ctx::new(&Records);
        let grid = ctx.run(expr, &env).unwrap();
        let cells = grid.field("rows").unwrap().field("cells").unwrap().items();
        assert_eq!(cells.iter().map(|r| r.field("v").unwrap().field("0").unwrap().to_text()).collect::<Vec<_>>(), ["2", "2026-02-01", "2026-02-03 23:59:59.999999"]);
        let scope = grid.field("#scope").unwrap().to_text();
        let clear = ctx.run("a!map(size:{}, due:{})", &env).unwrap();
        ctx.ui.borrow_mut().vars.entry(scope).or_default().insert("filters".into(), (clear, 1));
        let mut state = UiState::from_json(&ctx.ui.borrow().to_json());
        state.recheck_queries = true;
        let grid = Ctx::with_state(&Records, state).run(expr, &env).unwrap();
        assert_eq!(grid.field("totalCount").unwrap().int(), Some(0));
    }

    #[test]
    fn positional_date_filter_keeps_both_bounds() {
        let v = Ctx::new(&NullHost).run(r#"a!recordFilterDateRange("Due","due",date(2026,2,1),date(2026,2,3))"#, &Env::root()).unwrap();
        assert_eq!(v.field("field").unwrap().to_text(), "due");
        assert!(matches!(v.field("defaultFrom"), Some(Value::Date(_))));
        assert!(matches!(v.field("defaultTo"), Some(Value::Date(_))));
    }

    #[test]
    fn disabled_rows_follow_secondary_sort_before_paging() {
        let grid = Ctx::new(&NullHost).run(r#"a!gridField(
            data:{a!map(g:2,n:9),a!map(g:1,n:1),a!map(g:1,n:3)},pageSize:2,
            initialSorts:a!sortInfo("g",true),secondarySorts:a!sortInfo("n",false),
            selectable:true,disableRowSelectionWhen:fv!row.n=3,
            columns:a!gridColumn(value:fv!row.n))"#, &Env::root()).unwrap();
        assert_eq!(grid.field("disabledRows").unwrap().items(), [Value::Bool(true), Value::Bool(false)]);
        assert_eq!(grid.field("sort").unwrap().field("key").unwrap().to_text(), "g");
    }
}
