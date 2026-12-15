#!/usr/bin/env python3
"""Builds examples/building-compliance.zip, the advanced example, by driving Papillon Designer's API.

Building Compliance keeps buildings safe and legal: every fire alarm, sprinkler, lift and boiler has
inspections the rules require, inspectors record what they find, critical findings go to structural
and fire safety reviews at once, each finding becomes a corrective action with a deadline set by its
severity, and a site gets its certificate only when nothing serious is open.

Usage: PAPILLON_URL=http://localhost:8080 PAPILLON_API_KEY=... tools/build_compliance.py [output.zip]
The key's user must be an administrator. examples/building-compliance.sql adds sample data afterwards.
"""
import json, os, sys, urllib.request, urllib.error

URL, KEY = os.environ.get("PAPILLON_URL", "http://localhost:8080"), os.environ["PAPILLON_API_KEY"]

def call(method, path, body=None, raw=False):
    r = urllib.request.Request(f"{URL}/suite/api/studio/{path}", method=method, data=None if body is None else json.dumps(body).encode(),
                               headers={"appian-api-key": KEY, "content-type": "application/json"})
    try:
        d = urllib.request.urlopen(r, timeout=60).read()
    except urllib.error.HTTPError as e:
        sys.exit(f"{method} {path}: {e.read().decode()}")
    return d if raw else json.loads(d)

def make(kind, name, **k): return call("POST", "objects", dict(kind=kind, name=name, app=APP, **k))["uuid"]
def update(u, **k): return call("PUT", f"objects/{u}", dict(version=call("GET", f"objects/{u}")["version"], **k))
def fields_of(u): return {f["name"]: f["uuid"] for f in call("GET", f"objects/{u}")["data"]["fields"]}

APP = ""
APP = make("application", "Building Compliance", prefix="BC",
           description="Inspections, findings, corrective actions and certificates for every building and its safety equipment")
RULES = make("rulesFolder", "BC Rules", description="Rules, interfaces and decisions for Building Compliance")

# ---- People ----
STAFF = make("group", "BC Staff", description="Everyone who works on building compliance")
def group(name, description): return make("group", name, description=description, parent=STAFF)
OFFICERS = group("BC Compliance Officers", "Verify corrective actions and see every building")
INSPECTORS = group("BC Inspectors", "Carry out inspections")
MANAGERS = group("BC Site Managers", "Run buildings and fix what inspections find. They see only their own buildings")
ENGINEERS = group("BC Structural Engineers", "Review critical findings for structural risk")
FIRE = group("BC Fire Safety", "Review critical findings for fire risk")

# ---- Data ----
def record(name, plural, table, description, fields):
    cols = [dict(name="id", label="ID", type="Integer", key=True)] + [dict(name=n, label=l, type=t) for n, l, t in fields]
    return make("recordType", name, plural=plural, table=table, description=description, fields=cols)

SITE = record("BC Site", "Buildings", "bc_site", "A building", [
    ("name", "Name", "Text"), ("address", "Address", "Text"), ("city", "City", "Text"), ("occupancyClass", "Occupancy class", "Text"),
    ("floors", "Floors", "Integer"), ("yearBuilt", "Year built", "Integer"), ("manager", "Site manager", "User"), ("status", "Status", "Text")])
REQ = record("BC Requirement", "Requirements", "bc_requirement", "What a regulation asks for, and how often", [
    ("code", "Code", "Text"), ("title", "Title", "Text"), ("standard", "Standard", "Text"), ("assetType", "Asset type", "Text"),
    ("frequencyDays", "Every (days)", "Integer"), ("checklist", "Checklist", "Text")])
ASSET = record("BC Asset", "Equipment", "bc_asset", "Safety equipment in a building", [
    ("siteId", "Site ID", "Integer"), ("name", "Name", "Text"), ("assetType", "Asset type", "Text"), ("location", "Location", "Text"),
    ("installedOn", "Installed", "Date"), ("lastInspectedOn", "Last inspected", "Date"), ("nextDueOn", "Next due", "Date")])
INSP = record("BC Inspection", "Inspections", "bc_inspection", "One inspection of one asset against one requirement", [
    ("siteId", "Site ID", "Integer"), ("assetId", "Asset ID", "Integer"), ("requirementId", "Requirement ID", "Integer"),
    ("scheduledFor", "Scheduled for", "Date"), ("inspector", "Inspector", "User"), ("status", "Status", "Text"),
    ("completedOn", "Completed", "Date"), ("score", "Score (%)", "Integer"), ("notes", "Notes", "Text")])
FIND = record("BC Finding", "Findings", "bc_finding", "Something an inspection found wrong, and its corrective action", [
    ("inspectionId", "Inspection ID", "Integer"), ("siteId", "Site ID", "Integer"), ("assetId", "Asset ID", "Integer"),
    ("severity", "Severity", "Text"), ("description", "Description", "Text"), ("status", "Status", "Text"), ("dueOn", "Due", "Date"),
    ("owner", "Owner", "User"), ("correctiveAction", "Corrective action", "Text"), ("plannedFor", "Planned for", "Date"), ("closedOn", "Closed", "Date")])
CERT = record("BC Certificate", "Certificates", "bc_certificate", "A certificate of compliance for a building", [
    ("siteId", "Site ID", "Integer"), ("number", "Number", "Text"), ("issuedOn", "Issued", "Date"), ("expiresOn", "Expires", "Date"),
    ("issuedBy", "Issued by", "User"), ("status", "Status", "Text")])

ids = {u: fields_of(u) for u in (SITE, REQ, ASSET, INSP, FIND, CERT)}
def rel(name, frm, field, target): return dict(name=name, target=target, type="MANY_TO_ONE", **{"from": ids[frm][field]}, to=ids[target]["id"])
update(ASSET, lists=dict(relationships=[rel("site", ASSET, "siteId", SITE)]))
update(INSP, lists=dict(relationships=[rel("site", INSP, "siteId", SITE), rel("asset", INSP, "assetId", ASSET), rel("requirement", INSP, "requirementId", REQ)]))
update(FIND, lists=dict(relationships=[rel("site", FIND, "siteId", SITE), rel("inspection", FIND, "inspectionId", INSP), rel("asset", FIND, "assetId", ASSET)]))
update(CERT, lists=dict(relationships=[rel("site", CERT, "siteId", SITE)]))
T = lambda u: "{urn:com:appian:recordtype:datatype}" + u
F = lambda rt, f: f"'recordType!{rt}.fields.{f}'"
R = lambda rt: f"'recordType!{rt}'"

def rule(name, expr, params=(), kind="rule", description="", tests=()):
    u = make(kind, name, parent=RULES, expression=expr, description=description, params=[dict(name=n, type=t) for n, t in params])
    if tests:
        call("PUT", f"objects/{u}/tests", dict(cases=[dict(name=n, default=i == 0, inputs={k: dict(expr=v) for k, v in ins.items()}) | {"assert": dict(kind="output", value=out)}
                                                      for i, (n, ins, out) in enumerate(tests)]))
    return u

make("constant", "BC_SEVERITIES", parent=RULES, type="Text?list", value=["Low", "Medium", "High", "Critical"], description="Every severity a finding can have, least first")
make("constant", "BC_OFFICERS", parent=RULES, type="Group", value=OFFICERS, description="Verify corrective actions")
make("constant", "BC_INSPECTORS", parent=RULES, type="Group", value=INSPECTORS, description="Carry out inspections")
make("constant", "BC_CERTIFICATE_DAYS", parent=RULES, type="Integer", value="365", description="How long a certificate lasts")

# Risk tier: a decision table on occupancy and height
RISK = make("decision", "BC_riskTier", parent=RULES, description="How risky a building is, from what it's used for and how tall it is")
o = call("GET", f"objects/{RISK}")
def cell(i, op, a, b=None): return dict(input=i, operator=op, a=dict(expression=a), **({"b": dict(expression=b)} if b else {}))
rows = [
    (cell(1, "EQUALS", '"Healthcare"'), cell(2, "ANY", ""), '"High"'),
    (cell(1, "EQUALS", '"Assembly"'), cell(2, "ANY", ""), '"High"'),
    (cell(1, "ANY", ""), cell(2, "GREATER_THAN_OR_EQUAL", "10"), '"High"'),
    (cell(1, "EQUALS", '"Industrial"'), cell(2, "ANY", ""), '"Moderate"'),
    (cell(1, "ANY", ""), cell(2, "GREATER_THAN_OR_EQUAL", "4"), '"Moderate"'),
]
update(RISK, table=dict(hitPolicy="FIRST",
    inputs=[dict(id=1, name="occupancyClass", type="Text", extra=""), dict(id=2, name="floors", type="Integer", extra="")],
    outputs=[dict(id=1, name="tier", type="Text", list=False, extra="")],
    rules=[dict(inputs=[a, b], outputs=[dict(output=1, expression=out)]) for a, b, out in rows],
    defaults=[dict(output=1, expression='"Low"')]))

rule("BC_slaDays", 'a!match(\n  value: ri!severity,\n  equals: "Critical", then: 2,\n  equals: "High", then: 7,\n  equals: "Medium", then: 30,\n  default: 90\n)',
     [("severity", "Text")], description="Days a site has to fix a finding of this severity",
     tests=[("critical", {"severity": '"Critical"'}, "2"), ("high", {"severity": '"High"'}, "7"), ("low", {"severity": '"Low"'}, "90")])
rule("BC_nextDue", "ri!from + a!defaultValue(ri!frequencyDays, 365)", [("from", "Date"), ("frequencyDays", "Integer")],
     description="When an asset is next due, from when it was inspected and how often the requirement asks",
     tests=[("quarterly", {"from": "date(2026, 1, 1)", "frequencyDays": "90"}, "date(2026, 4, 1)")])
rule("BC_severityColor", 'a!match(\n  value: ri!severity,\n  equals: "Critical", then: "#7A1F1F",\n  equals: "High", then: "#B3261E",\n  equals: "Medium", then: "#9A5B00",\n  default: "#4A6B8A"\n)',
     [("severity", "Text")], description="Colour for a severity tag", tests=[("critical", {"severity": '"Critical"'}, '"#7A1F1F"'), ("unknown", {"severity": '"Odd"'}, '"#4A6B8A"')])
rule("BC_statusColor", 'a!match(\n  value: ri!status,\n  equals: "Compliant", then: "#1B7F5C",\n  equals: "Passed", then: "#1B7F5C",\n  equals: "Closed", then: "#1B7F5C",\n  equals: "Valid", then: "#1B7F5C",\n  equals: "Restricted", then: "#7A1F1F",\n  equals: "Failed", then: "#B3261E",\n  equals: "Missed", then: "#B3261E",\n  equals: "Expired", then: "#B3261E",\n  default: "#9A5B00"\n)',
     [("status", "Text")], description="Colour for a status tag", tests=[("good", {"status": '"Passed"'}, '"#1B7F5C"'), ("waiting", {"status": '"Open"'}, '"#9A5B00"')])
rule("BC_score", """/* Passed items as a share of the items that apply */
a!localVariables(
  local!applies: length(wherecontains({"Pass", "Fail"}, a!defaultValue(ri!answers, {}))),
  if(
    local!applies = 0,
    100,
    round(100 * length(wherecontains("Pass", ri!answers)) / local!applies, 0)
  )
)""", [("answers", "Text?list")], description="An inspection's score: the share of checklist items that passed",
     tests=[("all passed", {"answers": '{"Pass", "Pass", "N/A"}'}, "100"), ("half", {"answers": '{"Pass", "Fail"}'}, "50"), ("nothing applies", {"answers": '{"N/A"}'}, "100")])
rule("BC_openSerious", f"""a!queryRecordType(
  recordType: {R("BC Finding")},
  filters: a!queryLogicalExpression(
    operator: "AND",
    filters: {{
      a!queryFilter(field: {F("BC Finding", "siteId")}, operator: "=", value: ri!siteId),
      a!queryFilter(field: {F("BC Finding", "severity")}, operator: "in", value: {{"High", "Critical"}}),
      a!queryFilter(field: {F("BC Finding", "status")}, operator: "<>", value: "Closed")
    }}
  ),
  pagingInfo: a!pagingInfo(1, 1),
  fetchTotalCount: true
).totalCount""", [("siteId", "Integer")], description="How many high or critical findings are still open at a site")
rule("BC_siteCompliant", f"""and(
  rule!BC_openSerious(siteId: ri!siteId) = 0,
  a!queryRecordType(
    recordType: {R("BC Asset")},
    filters: a!queryLogicalExpression(
      operator: "AND",
      filters: {{
        a!queryFilter(field: {F("BC Asset", "siteId")}, operator: "=", value: ri!siteId),
        a!queryFilter(field: {F("BC Asset", "nextDueOn")}, operator: "<", value: today())
      }}
    ),
    pagingInfo: a!pagingInfo(1, 1),
    fetchTotalCount: true
  ).totalCount = 0
)""", [("siteId", "Integer")], description="A site is compliant when no serious finding is open and no asset is overdue")

# A custom field worked out by the decision table
site_fields = call("GET", f"objects/{SITE}")["data"]["fields"]
update(SITE, lists=dict(fields=site_fields + [dict(name="riskTier", label="Risk tier", type="Text", custom=True,
    expr=f"index(rule!BC_riskTier(occupancyClass: rv!record[{F('BC Site', 'occupancyClass')}], floors: rv!record[{F('BC Site', 'floors')}]), \"tier\", null)")]))

# ---- Interfaces ----
tag = lambda text, color: f"a!tagField(labelPosition: \"COLLAPSED\", tags: a!tagItem(text: {text}, backgroundColor: {color}))"
ro = lambda label, value: f'a!textField(label: "{label}", labelPosition: "ADJACENT", readOnly: true, value: {value})'

rule("BC_ScheduleForm", f"""a!localVariables(
  local!sites: a!queryRecordType(
    recordType: {R("BC Site")},
    pagingInfo: a!pagingInfo(1, 500, a!sortInfo({F("BC Site", "name")}, true))
  ).data,
  local!assets: if(
    a!isNullOrEmpty(ri!siteId),
    {{}},
    a!queryRecordType(
      recordType: {R("BC Asset")},
      filters: a!queryFilter(field: {F("BC Asset", "siteId")}, operator: "=", value: ri!siteId),
      pagingInfo: a!pagingInfo(1, 500, a!sortInfo({F("BC Asset", "name")}, true))
    ).data
  ),
  local!asset: index(local!assets, wherecontains(ri!assetId, tointeger(index(local!assets, "id", {{}}))), {{}}),
  local!requirements: if(
    a!isNullOrEmpty(local!asset),
    {{}},
    a!queryRecordType(
      recordType: {R("BC Requirement")},
      filters: a!queryFilter(field: {F("BC Requirement", "assetType")}, operator: "=", value: index(local!asset, "assetType", null)),
      pagingInfo: a!pagingInfo(1, 100)
    ).data
  ),
  a!formLayout(
    label: "Schedule an inspection",
    instructions: "Choose the building first: the equipment and the requirements that apply follow from it.",
    contents: {{
      a!sectionLayout(
        label: "What",
        contents: {{
          a!dropdownField(
            label: "Building",
            placeholder: "Choose a building",
            choiceLabels: index(local!sites, "name", {{}}),
            choiceValues: index(local!sites, "id", {{}}),
            value: ri!siteId,
            saveInto: {{ri!siteId, a!save(ri!assetId, null), a!save(ri!requirementId, null)}},
            required: true
          ),
          a!dropdownField(
            label: "Equipment",
            placeholder: if(a!isNullOrEmpty(ri!siteId), "Choose a building first", "Choose the equipment"),
            choiceLabels: a!forEach(local!assets, fv!item.name & " (" & fv!item.location & ")"),
            choiceValues: index(local!assets, "id", {{}}),
            value: ri!assetId,
            saveInto: {{ri!assetId, a!save(ri!requirementId, null)}},
            disabled: a!isNullOrEmpty(ri!siteId),
            required: true
          ),
          a!dropdownField(
            label: "Requirement",
            placeholder: "Choose what it's inspected against",
            choiceLabels: a!forEach(local!requirements, fv!item.code & ": " & fv!item.title),
            choiceValues: index(local!requirements, "id", {{}}),
            value: ri!requirementId,
            saveInto: ri!requirementId,
            disabled: a!isNullOrEmpty(ri!assetId),
            required: true
          )
        }}
      ),
      a!sectionLayout(
        label: "When and who",
        contents: a!columnsLayout(
          columns: {{
            a!columnLayout(
              contents: a!dateField(
                label: "Date",
                value: ri!scheduledFor,
                saveInto: ri!scheduledFor,
                required: true,
                validations: if(and(a!isNotNullOrEmpty(ri!scheduledFor), ri!scheduledFor < today()), "Choose today or later", null)
              )
            ),
            a!columnLayout(
              contents: a!pickerFieldUsers(
                label: "Inspector",
                groupFilter: cons!BC_INSPECTORS,
                maxSelections: 1,
                value: ri!inspector,
                saveInto: ri!inspector,
                required: true
              )
            )
          }}
        )
      )
    }},
    buttons: a!buttonLayout(primaryButtons: a!buttonWidget(label: "Schedule", submit: true, style: "SOLID"))
  )
)""", [("siteId", "Integer"), ("assetId", "Integer"), ("requirementId", "Integer"), ("scheduledFor", "Date"), ("inspector", "User")], "interface",
     "Start form: choose a building, its equipment, the requirement, a date and an inspector")

FIND_T = T(FIND)
rule("BC_InspectionForm", f"""a!localVariables(
  local!items: split(a!defaultValue(ri!requirement[{F("BC Requirement", "checklist")}], ""), "|"),
  local!failed: length(wherecontains("Fail", a!defaultValue(ri!answers, {{}}))),
  a!wizardLayout(
    label: "Inspect " & ri!asset[{F("BC Asset", "name")}],
    steps: {{
      a!wizardStep(
        label: "Checklist",
        contents: {{
          a!richTextDisplayField(
            labelPosition: "COLLAPSED",
            value: {{
              a!richTextItem(text: ri!requirement[{F("BC Requirement", "code")}] & ": " & ri!requirement[{F("BC Requirement", "title")}], style: "STRONG"),
              char(10),
              a!richTextItem(text: ri!site[{F("BC Site", "name")}] & ", " & ri!asset[{F("BC Asset", "location")}] & ". Standard: " & ri!requirement[{F("BC Requirement", "standard")}], color: "SECONDARY")
            }}
          ),
          a!forEach(
            items: local!items,
            expression: a!radioButtonField(
              label: fv!item,
              choiceLabels: {{"Pass", "Fail", "Doesn't apply"}},
              choiceValues: {{"Pass", "Fail", "N/A"}},
              choiceLayout: "COMPACT",
              value: index(ri!answers, fv!index, null),
              saveInto: ri!answers[fv!index],
              required: true
            )
          )
        }}
      ),
      a!wizardStep(
        label: "Findings",
        contents: {{
          a!richTextDisplayField(
            labelPosition: "COLLAPSED",
            value: if(
              local!failed = 0,
              "Nothing failed. Add a finding anyway if you saw something else wrong.",
              local!failed & " item" & if(local!failed = 1, "", "s") & " failed. Record at least one finding for them."
            )
          ),
          a!gridLayout(
            label: "Findings",
            headerCells: {{a!gridLayoutHeaderCell(label: "What's wrong"), a!gridLayoutHeaderCell(label: "Severity"), a!gridLayoutHeaderCell(label: "Fix within")}},
            rows: a!forEach(
              items: ri!findings,
              expression: a!gridRowLayout(
                id: fv!index,
                contents: {{
                  a!textField(value: fv!item[{F("BC Finding", "description")}], saveInto: fv!item[{F("BC Finding", "description")}], required: true),
                  a!dropdownField(choiceLabels: cons!BC_SEVERITIES, choiceValues: cons!BC_SEVERITIES, value: fv!item[{F("BC Finding", "severity")}], saveInto: fv!item[{F("BC Finding", "severity")}], required: true),
                  a!textField(readOnly: true, value: rule!BC_slaDays(severity: fv!item[{F("BC Finding", "severity")}]) & " days")
                }}
              )
            ),
            addRowLink: a!dynamicLink(
              label: "Add a finding",
              value: {R("BC Finding")}({F("BC Finding", "severity")}: "Medium"),
              saveInto: a!save(ri!findings, append(a!defaultValue(ri!findings, {{}}), save!value))
            ),
            validations: if(
              and(local!failed > 0, length(a!defaultValue(ri!findings, {{}})) = 0),
              "Record a finding for what failed",
              null
            )
          ),
          a!paragraphField(label: "Notes", value: ri!notes, saveInto: ri!notes, height: "SHORT")
        }}
      ),
      a!wizardStep(
        label: "Review",
        contents: {{
          {ro("Score", 'rule!BC_score(answers: ri!answers) & "%"')},
          {ro("Findings", 'length(a!defaultValue(ri!findings, {}))')},
          a!richTextDisplayField(
            labelPosition: "COLLAPSED",
            showWhen: contains(touniformstring(index(a!defaultValue(ri!findings, {{}}), {F("BC Finding", "severity")}, {{}})), "Critical"),
            value: a!richTextItem(text: "A critical finding goes to a structural engineer and fire safety at once, and the building may be restricted.", style: "STRONG", color: "NEGATIVE")
          )
        }}
      )
    }},
    primaryButtons: a!buttonWidget(label: "Submit inspection", submit: true, style: "SOLID")
  )
)""", [("site", T(SITE)), ("asset", T(ASSET)), ("requirement", T(REQ)), ("answers", "Text?list"), ("findings", FIND_T + "?list"), ("notes", "Text")], "interface",
     "Task form for the inspector: the checklist, findings with their severity, then a review")

rule("BC_ReviewForm", f"""a!formLayout(
  label: ri!discipline & " review",
  instructions: "A critical finding was recorded at " & ri!site[{F("BC Site", "name")}] & ". Decide whether the building can stay open as it is.",
  contents: {{
    a!gridField(
      label: "Findings",
      data: ri!findings,
      columns: {{
        a!gridColumn(label: "What's wrong", value: fv!row[{F("BC Finding", "description")}]),
        a!gridColumn(label: "Severity", value: {tag(f'fv!row[{F("BC Finding", "severity")}]', f'rule!BC_severityColor(severity: fv!row[{F("BC Finding", "severity")}])')})
      }}
    ),
    a!radioButtonField(
      label: "Recommendation",
      choiceLabels: {{"Keep it open", "Restrict use until fixed"}},
      choiceValues: {{"Open", "Restrict"}},
      value: ri!decision,
      saveInto: ri!decision,
      required: true
    ),
    a!paragraphField(label: "Reasons", value: ri!note, saveInto: ri!note, required: ri!decision = "Restrict")
  }},
  buttons: a!buttonLayout(primaryButtons: a!buttonWidget(label: "Send recommendation", submit: true, style: "SOLID"))
)""", [("discipline", "Text"), ("site", T(SITE)), ("findings", FIND_T + "?list"), ("decision", "Text"), ("note", "Text")], "interface",
     "Structural and fire safety reviews of critical findings")

rule("BC_PlanForm", f"""a!formLayout(
  label: "Plan a corrective action",
  instructions: "Due by " & text(ri!finding[{F("BC Finding", "dueOn")}], "d mmmm yyyy") & ", set by its severity.",
  contents: {{
    a!sectionLayout(
      label: "Finding",
      contents: {{
        {ro("What's wrong", f'ri!finding[{F("BC Finding", "description")}]')},
        {tag(f'ri!finding[{F("BC Finding", "severity")}]', f'rule!BC_severityColor(severity: ri!finding[{F("BC Finding", "severity")}])')},
        a!richTextDisplayField(
          labelPosition: "COLLAPSED",
          showWhen: ri!finding[{F("BC Finding", "status")}] = "Reopened",
          value: a!richTextItem(text: "The last fix wasn't accepted: " & ri!finding[{F("BC Finding", "correctiveAction")}], color: "NEGATIVE")
        )
      }}
    ),
    a!paragraphField(label: "What will be done", value: ri!plan, saveInto: ri!plan, required: true),
    a!dateField(
      label: "Done by",
      value: ri!plannedFor,
      saveInto: ri!plannedFor,
      required: true,
      validations: if(
        and(a!isNotNullOrEmpty(ri!plannedFor), ri!plannedFor > ri!finding[{F("BC Finding", "dueOn")}]),
        "Plan to finish by the due date",
        null
      )
    )
  }},
  buttons: a!buttonLayout(primaryButtons: a!buttonWidget(label: "Send for verification", submit: true, style: "SOLID"))
)""", [("finding", FIND_T), ("plan", "Text"), ("plannedFor", "Date")], "interface", "The site manager plans how a finding will be fixed")

rule("BC_VerifyForm", f"""a!formLayout(
  label: "Verify the fix",
  contents: {{
    {ro("What was wrong", f'ri!finding[{F("BC Finding", "description")}]')},
    {ro("What was done", f'ri!finding[{F("BC Finding", "correctiveAction")}]')},
    {ro("Planned for", f'ri!finding[{F("BC Finding", "plannedFor")}]')},
    a!paragraphField(label: "Note", instructions: "Required when the fix isn't accepted", value: ri!note, saveInto: ri!note, validationGroup: "reject", required: true)
  }},
  buttons: a!buttonLayout(
    primaryButtons: a!buttonWidget(label: "Accept the fix", value: true, saveInto: ri!verified, submit: true, style: "SOLID"),
    secondaryButtons: a!buttonWidget(label: "Send it back", value: false, saveInto: ri!verified, submit: true, validationGroup: "reject", color: "NEGATIVE", style: "OUTLINE")
  )
)""", [("finding", FIND_T), ("verified", "Boolean"), ("note", "Text")], "interface", "A compliance officer accepts a fix or sends it back")

rule("BC_SiteSummary", f"""a!localVariables(
  local!id: ri!record[{F("BC Site", "id")}],
  local!certificate: index(
    a!queryRecordType(
      recordType: {R("BC Certificate")},
      filters: a!queryFilter(field: {F("BC Certificate", "siteId")}, operator: "=", value: local!id),
      pagingInfo: a!pagingInfo(1, 1, a!sortInfo({F("BC Certificate", "expiresOn")}, false))
    ).data,
    1,
    null
  ),
  {{
    a!columnsLayout(
      columns: {{
        a!columnLayout(
          width: "WIDE",
          contents: a!sectionLayout(
            label: "Building",
            contents: {{
              {ro("Address", f'ri!record[{F("BC Site", "address")}] & ", " & ri!record[{F("BC Site", "city")}]')},
              {ro("Used as", f'ri!record[{F("BC Site", "occupancyClass")}]')},
              {ro("Floors", f'ri!record[{F("BC Site", "floors")}]')},
              {ro("Built", f'ri!record[{F("BC Site", "yearBuilt")}]')},
              {ro("Site manager", f'user(ri!record[{F("BC Site", "manager")}], "firstName") & " " & user(ri!record[{F("BC Site", "manager")}], "lastName")')}
            }}
          )
        ),
        a!columnLayout(
          contents: a!cardLayout(
            contents: {{
              {tag(f'ri!record[{F("BC Site", "status")}]', f'rule!BC_statusColor(status: ri!record[{F("BC Site", "status")}])')},
              {ro("Risk tier", f'ri!record[{F("BC Site", "riskTier")}]')},
              {ro("Certificate", 'if(isnull(local!certificate), "None", local!certificate.number & if(local!certificate.expiresOn < today(), ", expired ", ", expires ") & text(local!certificate.expiresOn, "d mmm yyyy"))')}
            }}
          )
        )
      }}
    ),
    a!gridField(
      label: "Equipment",
      data: a!recordData(recordType: {R("BC Asset")}, filters: a!queryFilter(field: {F("BC Asset", "siteId")}, operator: "=", value: local!id)),
      columns: {{
        a!gridColumn(label: "Name", sortField: {F("BC Asset", "name")}, value: fv!row[{F("BC Asset", "name")}]),
        a!gridColumn(label: "Type", sortField: {F("BC Asset", "assetType")}, value: fv!row[{F("BC Asset", "assetType")}]),
        a!gridColumn(label: "Where", value: fv!row[{F("BC Asset", "location")}]),
        a!gridColumn(label: "Last inspected", sortField: {F("BC Asset", "lastInspectedOn")}, value: fv!row[{F("BC Asset", "lastInspectedOn")}]),
        a!gridColumn(
          label: "Next due",
          sortField: {F("BC Asset", "nextDueOn")},
          value: a!richTextDisplayField(value: a!richTextItem(text: fv!row[{F("BC Asset", "nextDueOn")}], color: if(fv!row[{F("BC Asset", "nextDueOn")}] < today(), "NEGATIVE", "STANDARD")))
        )
      }},
      pageSize: 10
    ),
    a!gridField(
      label: "Open findings",
      data: a!recordData(
        recordType: {R("BC Finding")},
        filters: a!queryLogicalExpression(
          operator: "AND",
          filters: {{
            a!queryFilter(field: {F("BC Finding", "siteId")}, operator: "=", value: local!id),
            a!queryFilter(field: {F("BC Finding", "status")}, operator: "<>", value: "Closed")
          }}
        )
      ),
      columns: {{
        a!gridColumn(label: "What's wrong", value: fv!row[{F("BC Finding", "description")}]),
        a!gridColumn(label: "Severity", sortField: {F("BC Finding", "severity")}, value: {tag(f'fv!row[{F("BC Finding", "severity")}]', f'rule!BC_severityColor(severity: fv!row[{F("BC Finding", "severity")}])')}),
        a!gridColumn(label: "Status", value: fv!row[{F("BC Finding", "status")}]),
        a!gridColumn(label: "Due", sortField: {F("BC Finding", "dueOn")}, value: fv!row[{F("BC Finding", "dueOn")}])
      }},
      emptyGridMessage: "Nothing open.",
      pageSize: 10
    )
  }}
)""", [("record", T(SITE))], "interface", "Summary of a building: details, certificate, equipment and open findings")

kpi = lambda label, value, color: f"""a!columnLayout(
        contents: a!cardLayout(
          decorativeBarPosition: "START",
          decorativeBarColor: "{color}",
          contents: a!richTextDisplayField(
            labelPosition: "COLLAPSED",
            value: {{a!richTextItem(text: "{label}", color: "SECONDARY"), char(10), a!richTextItem(text: tostring({value}), size: "LARGE", style: "STRONG")}}
          )
        )
      )"""
count = lambda rt, filters: f"""a!queryRecordType(recordType: {R(rt)}, filters: a!queryLogicalExpression(operator: "AND", filters: {{{filters}}}), pagingInfo: a!pagingInfo(1, 1), fetchTotalCount: true).totalCount"""
REPORT = make("processReport", "BC Open Tasks", parent=RULES, description="The tasks waiting for the person looking at it")
update(REPORT, report=dict(openOnly=True, columns=[dict(id=0, name="Task", expr="tp!name"), dict(id=1, name="Process", expr="pp!name"),
    dict(id=2, name="Received", expr="tp!starttime"), dict(id=3, name="Due", expr="tp!deadline"), dict(id=4, name="Task ID", expr="tp!id")]))
make("constant", "BC_TASK_REPORT", parent=RULES, type="Document", value=REPORT, description="The task report the dashboard shows")
open_f = f'a!queryFilter(field: {F("BC Finding", "status")}, operator: "<>", value: "Closed")'
rule("BC_Dashboard", f"""a!localVariables(
  local!tasks: a!queryProcessAnalytics(report: cons!BC_TASK_REPORT, query: a!query(pagingInfo: a!pagingInfo(1, 10, a!sortInfo("c2", false)))),
  {{
    a!columnsLayout(
      columns: {{
      {kpi("Open findings", count("BC Finding", open_f), "#9A5B00")},
      {kpi("Critical, open", count("BC Finding", open_f + ', a!queryFilter(field: ' + F("BC Finding", "severity") + ', operator: "=", value: "Critical")'), "#7A1F1F")},
      {kpi("Equipment overdue", count("BC Asset", 'a!queryFilter(field: ' + F("BC Asset", "nextDueOn") + ', operator: "<", value: today())'), "#B3261E")},
      {kpi("Certificates expiring in 60 days", count("BC Certificate", 'a!queryFilter(field: ' + F("BC Certificate", "expiresOn") + ', operator: "between", value: {today(), today() + 60})'), "#4A6B8A")}
      }}
    ),
    a!columnsLayout(
      columns: {{
        a!columnLayout(
          contents: a!columnChartField(
            label: "Open findings by building",
            data: a!recordData(recordType: {R("BC Finding")}, filters: {open_f}),
            config: a!columnChartConfig(
              primaryGrouping: a!grouping(field: 'recordType!BC Finding.relationships.site.fields.name', alias: "site"),
              secondaryGrouping: a!grouping(field: {F("BC Finding", "severity")}, alias: "severity"),
              measures: a!measure(function: "COUNT", field: {F("BC Finding", "id")}, label: "Findings", alias: "count")
            ),
            stacking: "NORMAL"
          )
        ),
        a!columnLayout(
          contents: a!pieChartField(
            label: "Inspections by result",
            data: {R("BC Inspection")},
            config: a!pieChartConfig(
              primaryGrouping: a!grouping(field: {F("BC Inspection", "status")}, alias: "status"),
              measures: a!measure(function: "COUNT", field: {F("BC Inspection", "id")}, alias: "count")
            )
          )
        )
      }}
    ),
    a!gridField(
      label: "My tasks",
      data: local!tasks.data,
      columns: {{
        a!gridColumn(label: "Task", value: a!linkField(links: a!processTaskLink(label: fv!row.c0, task: fv!row.c4))),
        a!gridColumn(label: "For", value: fv!row.c1),
        a!gridColumn(label: "Received", value: fv!row.c2),
        a!gridColumn(label: "Due", value: fv!row.c3)
      }},
      emptyGridMessage: "Nothing waiting for you."
    ),
    a!gridField(
      label: "Coming up: inspections in the next 30 days",
      data: a!recordData(
        recordType: {R("BC Inspection")},
        filters: a!queryLogicalExpression(
          operator: "AND",
          filters: {{
            a!queryFilter(field: {F("BC Inspection", "status")}, operator: "=", value: "Scheduled"),
            a!queryFilter(field: {F("BC Inspection", "scheduledFor")}, operator: "<=", value: today() + 30)
          }}
        )
      ),
      columns: {{
        a!gridColumn(
          label: "Date",
          sortField: {F("BC Inspection", "scheduledFor")},
          value: a!richTextDisplayField(
            value: if(
              fv!row[{F("BC Inspection", "scheduledFor")}] < today(),
              a!richTextItem(text: text(fv!row[{F("BC Inspection", "scheduledFor")}], "mmm d, yyyy") & " (late)", color: "NEGATIVE", style: "STRONG"),
              text(fv!row[{F("BC Inspection", "scheduledFor")}], "mmm d, yyyy")
            )
          )
        ),
        a!gridColumn(label: "Building", value: a!linkField(links: a!recordLink(label: fv!row['recordType!BC Inspection.relationships.site.fields.name'], recordType: {R("BC Site")}, identifier: fv!row[{F("BC Inspection", "siteId")}]))),
        a!gridColumn(label: "Equipment", value: fv!row['recordType!BC Inspection.relationships.asset.fields.name']),
        a!gridColumn(label: "Requirement", value: fv!row['recordType!BC Inspection.relationships.requirement.fields.code']),
        a!gridColumn(label: "Inspector", value: user(fv!row[{F("BC Inspection", "inspector")}], "firstName"))
      }},
      initialSorts: a!sortInfo(field: {F("BC Inspection", "scheduledFor")}, ascending: true),
      pageSize: 10,
      emptyGridMessage: "Nothing scheduled."
    )
  }}
)""", kind="interface", description="What needs attention: open and critical findings, overdue equipment, expiring certificates, my tasks and what's coming up")

# ---- Processes ----
pv = lambda n, t, p=False: dict(name=n, type=t, parameter=p, required=False, hidden=False)
param = lambda name, ty, expr="", save="", custom=False: dict(name=name, type=ty, expr=expr, value=None, saveTo=save, custom=custom)
node = lambda i, kind, name, x, y, to, **k: dict(id=i, kind=kind, name=name, x=x, y=y, to=[dict(to=t, label=l, chained=False) for t, l in to], **k)
WRITE = "internal3.write_records_to_source_23r3"
write = lambda i, name, x, y, to, records, out=None: node(i, WRITE, name, x, y, to, params=[param("Records", "Any Type", records)], outputs=[dict(target=out, expr="ac!RecordsUpdated[1]")] if out else [])
email = lambda i, name, x, y, to, who, subject, body: node(i, "internal.sendemail2", name, x, y, to, params=[param("To", "Any Type", who), param("Subject", "Text", subject), param("BodyText", "Text", body)])
form = lambda expr: dict(expression=expr, interface=None, inputs=[])
g = lambda u: dict(kind="group", value=u)
LANE_H = 220
lane = lambda label, color, assign=False, who=(): dict(label=label, size=LANE_H, color=color, assign=assign, assignees=list(who))
row = lambda n: LANE_H * n + LANE_H // 2

# Corrective action: the site manager plans a fix, a compliance officer verifies it, and sends it back until it's right
CA = make("processModel", "BC Corrective Action", parent=RULES, description="One finding: the site manager plans the fix, compliance verifies it, until it's accepted")
m = call("GET", f"objects/{CA}")["model"]
m["pvs"] = [pv("finding", FIND_T, True), pv("manager", "User", True), pv("plan", "Text"), pv("plannedFor", "Date"), pv("verified", "Boolean"), pv("note", "Text")]
m["processName"] = f'="Fix: " & pv!finding[{F("BC Finding", "description")}]'
m["lanes"] = [lane("Site manager", "#DCE8F7", True, [dict(kind="expression", value="pv!manager")]), lane("Compliance", "#DDF1E6", True, [g(OFFICERS)])]
sev = f'pv!finding[{F("BC Finding", "severity")}]'
upd = lambda base, pairs: "a!update(" * len(pairs) + base + "".join(f", {F('BC Finding', k)}, {v})" for k, v in pairs)
m["nodes"] = [
    node(0, "core.0", "Start", 80, row(0), [(2, "")], lane=0),
    node(2, "internal.17", "Plan the corrective action", 240, row(0), [(3, "")], lane=0, notify=True,
         deadline=dict(amount=f"rule!BC_slaDays(severity: {sev})", unit="days", absolute=""),
         escalations=[dict(amounts=[["days", f"rule!BC_slaDays(severity: {sev})"]], reassign=[], email=[g(OFFICERS)], message="A corrective action is past its due date")],
         form=form("rule!BC_PlanForm(finding: pv!finding, plan: ac!plan, plannedFor: ac!plannedFor)"),
         params=[param("plan", "Text", save="plan", custom=True), param("plannedFor", "Date", save="plannedFor", custom=True)]),
    node(3, "internal.16", "Record the plan", 400, row(0), [(4, "")], lane=0, outputs=[dict(target="finding", expr=upd("pv!finding", [("status", '"Action planned"'), ("correctiveAction", "pv!plan"), ("plannedFor", "pv!plannedFor")]))]),
    write(4, "Save the plan", 560, row(0), [(5, "")], "pv!finding", "finding") | dict(lane=0),
    node(5, "internal.17", "Verify the fix", 720, row(1), [(6, "")], lane=1, notify=True,
         form=form("rule!BC_VerifyForm(finding: pv!finding, verified: ac!verified, note: ac!note)"),
         params=[param("verified", "Boolean", save="verified", custom=True), param("note", "Text", save="note", custom=True)]),
    node(6, "core.4", "Accepted?", 880, row(1), [(7, "Yes"), (9, "No")], lane=1, rules=[dict(expr="pv!verified", to=7)], defaultTo=9),
    node(7, "internal.16", "Close the finding", 1040, row(1), [(8, "")], lane=1, outputs=[dict(target="finding", expr=upd("pv!finding", [("status", '"Closed"'), ("closedOn", "today()")]))]),
    write(8, "Save it closed", 1200, row(1), [(1, "")], "pv!finding", "finding") | dict(lane=1),
    node(1, "core.1", "Fixed", 1360, row(1), [], lane=1),
    node(9, "internal.16", "Reopen it", 880, row(0), [(10, "")], lane=0, outputs=[dict(target="finding", expr=upd("pv!finding", [("status", '"Reopened"'), ("correctiveAction", 'pv!plan & " (sent back: " & pv!note & ")"')]))]),
    write(10, "Save it reopened", 720, row(0) - 90, [(2, "")], "pv!finding", "finding") | dict(lane=0),
]
update(CA, model=m)

# The inspection: scheduled, carried out, findings saved and fixed, critical ones reviewed twice at once, then a certificate when the site is compliant
PM = make("processModel", "BC Inspection", parent=RULES, description="Schedules and carries out one inspection, then follows up what it found")
m = call("GET", f"objects/{PM}")["model"]
START = [("siteId", "Integer"), ("assetId", "Integer"), ("requirementId", "Integer"), ("scheduledFor", "Date"), ("inspector", "User")]
m["pvs"] = [pv(n, t, True) for n, t in START] + [pv("site", T(SITE)), pv("asset", T(ASSET)), pv("requirement", T(REQ)), pv("inspection", T(INSP)),
    pv("answers", "Text?list"), pv("notes", "Text"), pv("findings", FIND_T + "?list"), pv("critical", "Boolean"),
    pv("structural", "Text"), pv("structuralNote", "Text"), pv("fire", "Text"), pv("fireNote", "Text"), pv("compliant", "Boolean"), pv("certificate", T(CERT))]
m["processName"] = f'="Inspect " & pv!asset[{F("BC Asset", "name")}] & ", " & pv!site[{F("BC Site", "name")}]'
m["startForm"] = form("rule!BC_ScheduleForm(" + ", ".join(f"{n}: pv!{n}" for n, _ in START) + ")")
m["lanes"] = [lane("Inspection", "#DCE8F7"), lane("Structural and fire safety", "#F7E6D6"), lane("Compliance", "#DDF1E6")]
byid = lambda rt, v: f"a!queryRecordByIdentifier(recordType: {R(rt)}, identifier: {v})"
I = lambda f: F("BC Inspection", f)
findings_out = f"""a!forEach(
  items: pv!findings,
  expression: {R("BC Finding")}(
    {F("BC Finding", "description")}: fv!item[{F("BC Finding", "description")}],
    {F("BC Finding", "severity")}: fv!item[{F("BC Finding", "severity")}],
    {F("BC Finding", "inspectionId")}: pv!inspection[{I("id")}],
    {F("BC Finding", "siteId")}: pv!siteId,
    {F("BC Finding", "assetId")}: pv!assetId,
    {F("BC Finding", "status")}: "Open",
    {F("BC Finding", "owner")}: pv!site[{F("BC Site", "manager")}],
    {F("BC Finding", "dueOn")}: today() + rule!BC_slaDays(severity: fv!item[{F("BC Finding", "severity")}])
  )
)"""
review = lambda i, who, discipline, d, n, x: node(i, "internal.17", f"{discipline} review", x, row(1), [(14, "")], lane=1, assignees=[g(who)], notify=True,
    deadline=dict(amount="1", unit="days", absolute=""),
    escalations=[dict(amounts=[["hours", "8"]], reassign=[], email=[g(OFFICERS)], message=f"A {discipline.lower()} review of a critical finding is waiting")],
    form=form(f'rule!BC_ReviewForm(discipline: "{discipline}", site: pv!site, findings: pv!findings, decision: ac!decision, note: ac!note)'),
    params=[param("decision", "Text", save=d, custom=True), param("note", "Text", save=n, custom=True)])
m["nodes"] = [
    node(0, "core.0", "Scheduled", 80, row(0), [(2, "")], lane=0),
    node(2, "internal.16", "Look it all up", 220, row(0), [(3, "")], lane=0, outputs=[
        dict(target="site", expr=byid("BC Site", "pv!siteId")), dict(target="asset", expr=byid("BC Asset", "pv!assetId")),
        dict(target="requirement", expr=byid("BC Requirement", "pv!requirementId")),
        dict(target="inspection", expr=f'{R("BC Inspection")}({I("siteId")}: pv!siteId, {I("assetId")}: pv!assetId, {I("requirementId")}: pv!requirementId, {I("scheduledFor")}: pv!scheduledFor, {I("inspector")}: pv!inspector, {I("status")}: "Scheduled")')]),
    write(3, "Save the inspection", 360, row(0), [(4, "")], "pv!inspection", "inspection") | dict(lane=0),
    node(4, "internal.17", "Carry out the inspection", 520, row(0), [(5, "")], lane=0, notify=True, assignees=[dict(kind="expression", value="pv!inspector")],
         deadline=dict(amount="", unit="days", absolute="todatetime(pv!scheduledFor + 1)"),
         escalations=[dict(amounts=[["days", "3"]], reassign=[], email=[g(OFFICERS)], message="An inspection is late")],
         exceptions=[dict(amounts=[["days", "30"]], to=20, absolute="")],
         form=form("rule!BC_InspectionForm(site: pv!site, asset: pv!asset, requirement: pv!requirement, answers: ac!answers, findings: ac!findings, notes: ac!notes)"),
         params=[param("answers", "Text?list", save="answers", custom=True), param("findings", FIND_T + "?list", save="findings", custom=True), param("notes", "Text", save="notes", custom=True)]),
    node(5, "internal.16", "Work out the results", 680, row(0), [(6, "")], lane=0, outputs=[
        dict(target="findings", expr=findings_out),
        dict(target="critical", expr=f'contains(touniformstring(index(a!defaultValue(pv!findings, {{}}), {F("BC Finding", "severity")}, {{}})), "Critical")'),
        dict(target="inspection", expr=f'a!update(a!update(a!update(a!update(pv!inspection, {I("status")}, if(length(a!defaultValue(pv!findings, {{}})) = 0, "Passed", "Failed")), {I("completedOn")}, today()), {I("score")}, rule!BC_score(answers: pv!answers)), {I("notes")}, pv!notes)'),
        dict(target="asset", expr=f'a!update(a!update(pv!asset, {F("BC Asset", "lastInspectedOn")}, today()), {F("BC Asset", "nextDueOn")}, rule!BC_nextDue(from: today(), frequencyDays: pv!requirement[{F("BC Requirement", "frequencyDays")}]))')]),
    write(6, "Save the inspection results", 840, row(0), [(7, "")], "pv!inspection") | dict(lane=0),
    write(7, "Save the equipment's dates", 1000, row(0), [(8, "")], "pv!asset") | dict(lane=0),
    node(8, "core.4", "Anything found?", 1160, row(0), [(9, "Yes"), (15, "No")], lane=0, rules=[dict(expr="length(a!defaultValue(pv!findings, {})) > 0", to=9)], defaultTo=15),
    node(9, WRITE, "Save the findings", 1320, row(0), [(10, "")], lane=0, params=[param("Records", "Any Type", "pv!findings")], outputs=[dict(target="findings", expr="ac!RecordsUpdated")]),
    node(10, "internal.38", "Start a corrective action for each", 1480, row(0), [(11, "")], lane=0, multi=dict(kind=2, expr="pv!findings"),
         sub=dict(model=CA, asynchronous=True, inputs=[dict(target="finding", expr="pv!findings[tp!instanceindex]"), dict(target="manager", expr=f'pv!site[{F("BC Site", "manager")}]')], outputs=[])),
    node(11, "core.4", "Critical?", 1640, row(0), [(12, "Yes"), (15, "No")], lane=0, rules=[dict(expr="pv!critical", to=12)], defaultTo=15),
    node(12, "core.2", "Both reviews", 1640, row(1), [(13, ""), (16, "")], lane=1),
    review(13, ENGINEERS, "Structural", "structural", "structuralNote", 1800),
    review(16, FIRE, "Fire safety", "fire", "fireNote", 1800) | dict(y=row(1) + 90),
    node(14, "core.2", "Both done", 1960, row(1), [(17, "")], lane=1),
    node(17, "internal.16", "Decide how the building is used", 2120, row(1), [(18, "")], lane=1, outputs=[dict(target="site", expr=f'a!update(pv!site, {F("BC Site", "status")}, if(or(pv!structural = "Restrict", pv!fire = "Restrict"), "Restricted", "Attention"))')]),
    write(18, "Save the building", 2280, row(1), [(15, "")], "pv!site", "site") | dict(lane=1),
    node(15, "internal.16", "Check compliance", 1960, row(2), [(19, "")], lane=2, outputs=[dict(target="compliant", expr="rule!BC_siteCompliant(siteId: pv!siteId)")]),
    node(19, "core.4", "Compliant?", 2120, row(2), [(21, "Yes"), (25, "No")], lane=2, rules=[dict(expr="pv!compliant", to=21)], defaultTo=25),
    node(21, "internal.16", "Prepare a certificate", 2280, row(2), [(22, "")], lane=2, outputs=[
        dict(target="certificate", expr=f'{R("BC Certificate")}({F("BC Certificate", "siteId")}: pv!siteId, {F("BC Certificate", "number")}: "BC-" & pv!siteId & "-" & text(today(), "yyyymmdd"), {F("BC Certificate", "issuedOn")}: today(), {F("BC Certificate", "expiresOn")}: today() + cons!BC_CERTIFICATE_DAYS, {F("BC Certificate", "issuedBy")}: pp!initiator, {F("BC Certificate", "status")}: "Valid")'),
        dict(target="site", expr=f'a!update(pv!site, {F("BC Site", "status")}, "Compliant")')]),
    write(22, "Issue the certificate", 2440, row(2), [(23, "")], "pv!certificate", "certificate") | dict(lane=2),
    write(23, "Mark the building compliant", 2600, row(2), [(24, "")], "pv!site", "site") | dict(lane=2),
    email(24, "Tell the site manager", 2760, row(2), [(1, "")], f'pv!site[{F("BC Site", "manager")}]',
          '="Certificate issued for " & pv!site[' + F("BC Site", "name") + ']', '="Certificate " & pv!certificate[' + F("BC Certificate", "number") + '] & " is valid until " & text(pv!certificate[' + F("BC Certificate", "expiresOn") + '], "d mmmm yyyy") & "."') | dict(lane=2),
    email(25, "Tell the site manager what's open", 2280, row(2) + 90, [(26, "")], f'pv!site[{F("BC Site", "manager")}]',
          '="Inspection results for " & pv!site[' + F("BC Site", "name") + ']', '="The inspection of " & pv!asset[' + F("BC Asset", "name") + '] & " found " & length(a!defaultValue(pv!findings, {})) & " problem(s). Each has a corrective action waiting for you." & if(pv!critical, char(10) & "Structural review: " & pv!structural & ". " & a!defaultValue(pv!structuralNote, "") & char(10) & "Fire safety review: " & pv!fire & ". " & a!defaultValue(pv!fireNote, ""), "")') | dict(lane=2),
    node(1, "core.1", "Certified", 2920, row(2), [], lane=2),
    node(26, "core.1", "Follow-up open", 2440, row(2) + 90, [], lane=2),
    node(20, "internal.16", "Mark it missed", 680, row(0) + 110, [(27, "")], lane=0, outputs=[dict(target="inspection", expr=f'a!update(pv!inspection, {I("status")}, "Missed")')]),
    write(27, "Save it missed", 840, row(0) + 110, [(28, "")], "pv!inspection") | dict(lane=0),
    node(28, "core.1", "Missed", 1000, row(0) + 110, [], lane=0),
]
update(PM, model=m)

# ---- Records: views, actions, filters, security ----
update(SITE, lists=dict(views=[dict(name='"Summary"', url="summary", ui="rule!BC_SiteSummary(record: rv!record)")],
    filters=[dict(name="City", field=ids[SITE]["city"], label="City"), dict(name="Status", field=ids[SITE]["status"], label="Status")]))
update(INSP, lists=dict(actions=[dict(key="schedule", title="Schedule inspection", target=PM, context="", visible="true()", list=True)],
    filters=[dict(name="Status", field=ids[INSP]["status"], label="Status")]))
progress = f"""a!recordFilterList(
  name: "Progress",
  options: {{
    a!recordFilterListOption(id: 1, name: "Still open", filter: a!queryFilter(field: {F("BC Finding", "status")}, operator: "<>", value: "Closed")),
    a!recordFilterListOption(id: 2, name: "Closed", filter: a!queryFilter(field: {F("BC Finding", "status")}, operator: "=", value: "Closed"))
  }},
  defaultOption: "Still open"
)"""
update(FIND, lists=dict(filters=[dict(name="Progress", expr=progress), dict(name="Severity", field=ids[FIND]["severity"], label="Severity")]))

def lst(rt, cols):
    return "a!gridField(columns: {" + ", ".join(f'a!gridColumn(label: "{l}", sortField: {F(rt, f)}, value: {v or f"fv!row[{F(rt, f)}]"})' for l, f, v in cols) + "})"
sev_tag = tag(f'fv!row[{F("BC Finding", "severity")}]', f'rule!BC_severityColor(severity: fv!row[{F("BC Finding", "severity")}])')
update(SITE, change=dict(fields=dict(listViewTemplateExpr=lst("BC Site", [("Building", "name", "a!linkField(links: a!recordLink(label: fv!row['recordType!BC Site.fields.name'], recordType: 'recordType!BC Site', identifier: fv!identifier))"), ("City", "city", None), ("Used as", "occupancyClass", None), ("Floors", "floors", None),
    ("Status", "status", tag(f'fv!row[{F("BC Site", "status")}]', f'rule!BC_statusColor(status: fv!row[{F("BC Site", "status")}])'))]))))
update(INSP, change=dict(fields=dict(listViewTemplateExpr=lst("BC Inspection", [("Date", "scheduledFor", None), ("Building", "siteId", "a!linkField(links: a!recordLink(label: fv!row['recordType!BC Inspection.relationships.site.fields.name'], recordType: 'recordType!BC Site', identifier: fv!row['recordType!BC Inspection.fields.siteId']))"),
    ("Equipment", "assetId", "fv!row['recordType!BC Inspection.relationships.asset.fields.name']"), ("Score", "score", None),
    ("Status", "status", tag(f'fv!row[{F("BC Inspection", "status")}]', f'rule!BC_statusColor(status: fv!row[{F("BC Inspection", "status")}])'))]))))
update(FIND, change=dict(fields=dict(listViewTemplateExpr=lst("BC Finding", [("What's wrong", "description", None), ("Building", "siteId", "a!linkField(links: a!recordLink(label: fv!row['recordType!BC Finding.relationships.site.fields.name'], recordType: 'recordType!BC Site', identifier: fv!row['recordType!BC Finding.fields.siteId']))"),
    ("Severity", "severity", sev_tag), ("Status", "status", None), ("Due", "dueOn", None)]))))

# Site managers see their own buildings, and only what belongs to them; everyone else on the team sees everything
everyone_else = [OFFICERS, INSPECTORS, ENGINEERS, FIRE]
mine = lambda path: f'a!queryFilter(field: {path}, operator: "=", value: loggedInUser())'
for u, path in [(SITE, F("BC Site", "manager")), (FIND, "'recordType!BC Finding.relationships.site.fields.manager'"),
                (INSP, "'recordType!BC Inspection.relationships.site.fields.manager'"), (ASSET, "'recordType!BC Asset.relationships.site.fields.manager'"),
                (CERT, "'recordType!BC Certificate.relationships.site.fields.manager'")]:
    update(u, lists=dict(rowSecurity=[dict(groups=everyone_else, expr=""), dict(groups=[MANAGERS], expr=mine(path))]))

# A sensor in a building reports an alarm: it becomes a finding at once
ALARM = make("webApi", "BC Sensor Alarm", url="building-sensor-alarm", method="POST", description='A building sensor reports a problem, as JSON like {"siteId": 1, "description": "Sprinkler pressure low", "severity": "High"}', expression=f"""a!localVariables(
  local!body: a!fromJson(http!request.body),
  local!severity: index(local!body, "severity", "Medium"),
  if(
    or(a!isNullOrEmpty(index(local!body, "siteId", null)), a!isNullOrEmpty(index(local!body, "description", null)), not(contains(cons!BC_SEVERITIES, local!severity))),
    a!httpResponse(statusCode: 400, body: "Send siteId, description and a severity of Low, Medium, High or Critical"),
    a!writeRecords(
      records: {R("BC Finding")}(
        {F("BC Finding", "siteId")}: local!body.siteId,
        {F("BC Finding", "description")}: "Sensor: " & local!body.description,
        {F("BC Finding", "severity")}: local!severity,
        {F("BC Finding", "status")}: "Open",
        {F("BC Finding", "dueOn")}: today() + rule!BC_slaDays(severity: local!severity)
      ),
      onSuccess: a!httpResponse(statusCode: 201, headers: a!httpHeader(name: "Content-Type", value: "application/json"), body: a!toJson(fv!recordsUpdated[1])),
      onError: a!httpResponse(statusCode: 500, body: "Couldn't save the finding")
    )
  )
)""")

SITE_PAGE = make("site", "Compliance", url="compliance", description="Buildings, inspections, findings and certificates")
DASH = next(o["uuid"] for o in call("GET", "objects") if o["name"] == "BC_Dashboard")
update(SITE_PAGE, lists=dict(pages=[
    dict(name="Dashboard", url="dashboard", target=DASH, targetType="interface", visible="", icon="f080"),
    dict(name="Buildings", url="buildings", target=SITE, targetType="recordType", visible="", icon="f1ad"),
    dict(name="Inspections", url="inspections", target=INSP, targetType="recordType", visible="", icon="f00c"),
    dict(name="Findings", url="findings", target=FIND, targetType="recordType", visible="", icon="f071"),
    dict(name="Schedule", url="schedule", target=PM, targetType="processModel", icon="f073", visible="a!isUserMemberOfGroup(loggedInUser(), {cons!BC_OFFICERS, cons!BC_INSPECTORS})")]))

# ---- Who can use what ----
view, edit = dict(groups=[STAFF]), dict(groups=["SYSTEM_GROUP_ROLE_DESIGNERS"])
update(APP, roles={"administrators": edit})
for u in (SITE, REQ, ASSET, INSP, FIND, CERT): update(u, roles={"record_type_viewer": view, "record_type_administrator": edit})
update(SITE_PAGE, roles={"site_viewer": view, "site_administrator": edit})
update(PM, roles={"INITIATOR": dict(groups=[OFFICERS, INSPECTORS]), "ADMIN_OWNER": edit})
update(CA, roles={"INITIATOR": view, "ADMIN_OWNER": edit})
update(RULES, roles={"readers": view, "administrators": edit})
update(REPORT, roles={"readers": view, "administrators": edit})
update(ALARM, roles={"web_api_viewer": dict(groups=[OFFICERS]), "web_api_administrator": edit})

out = sys.argv[1] if len(sys.argv) > 1 else os.path.join(os.path.dirname(__file__), "..", "examples", "building-compliance.zip")
open(out, "wb").write(call("GET", f"export/{APP}", raw=True))
print("wrote", os.path.normpath(out), "application", APP)
