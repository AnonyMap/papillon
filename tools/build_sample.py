#!/usr/bin/env python3
"""Builds examples/equipment-requests.zip by driving Papillon Designer's API.

Usage: PAPILLON_URL=http://localhost:8080 PAPILLON_API_KEY=... tools/build_sample.py [output.zip]
The key's user must be an administrator. Run it against an empty environment.
"""
import json, os, sys, urllib.request, urllib.error

URL, KEY = os.environ.get("PAPILLON_URL", "http://localhost:8080"), os.environ["PAPILLON_API_KEY"]

def call(method, path, body=None, raw=False):
    r = urllib.request.Request(f"{URL}/suite/api/studio/{path}", method=method, data=None if body is None else json.dumps(body).encode(),
                               headers={"appian-api-key": KEY, "content-type": "application/json"})
    try:
        d = urllib.request.urlopen(r).read()
    except urllib.error.HTTPError as e:
        sys.exit(f"{method} {path}: {e.read().decode()}")
    return d if raw else json.loads(d)

def make(kind, name, **k): return call("POST", "objects", dict(kind=kind, name=name, app=APP, **k))["uuid"]
def update(u, **k): return call("PUT", f"objects/{u}", dict(version=call("GET", f"objects/{u}")["version"], **k))

APP = ""
APP = make("application", "Equipment Requests", description="Ask for equipment, get larger requests approved, and see what is outstanding")
RULES = make("rulesFolder", "EQ Rules", description="Rules and interfaces for Equipment Requests")
APPROVERS = make("group", "EQ Approvers", description="People who approve requests over the limit")
USERS = make("group", "EQ Users", description="People who can ask for equipment")

CATEGORY = make("recordType", "EQ Category", plural="EQ Categories", table="eq_category", description="Kinds of equipment", fields=[
    dict(name="id", label="ID", type="Integer", key=True), dict(name="name", label="Name", type="Text"), dict(name="active", label="Active", type="Boolean")])
REQUEST = make("recordType", "EQ Request", plural="EQ Requests", table="eq_request", description="One request for equipment", fields=[
    dict(name="id", label="ID", type="Integer", key=True), dict(name="title", label="Title", type="Text"), dict(name="categoryId", label="Category ID", type="Integer"),
    dict(name="quantity", label="Quantity", type="Integer"), dict(name="cost", label="Estimated cost", type="Decimal"), dict(name="neededBy", label="Needed by", type="Date"),
    dict(name="reason", label="Reason", type="Text"), dict(name="status", label="Status", type="Text"), dict(name="requestedBy", label="Requested by", type="User"),
    dict(name="createdOn", label="Created on", type="DateTime"), dict(name="decisionNote", label="Decision note", type="Text")])
cat = {f["name"]: f["uuid"] for f in call("GET", f"objects/{CATEGORY}")["data"]["fields"]}
req = {f["name"]: f["uuid"] for f in call("GET", f"objects/{REQUEST}")["data"]["fields"]}
update(REQUEST, lists=dict(relationships=[dict(name="category", target=CATEGORY, type="MANY_TO_ONE", **{"from": req["categoryId"]}, to=cat["id"])]))
RECORD = "{urn:com:appian:recordtype:datatype}" + REQUEST

def rule(name, expr, params=(), kind="rule", description=""):
    return make(kind, name, parent=RULES, expression=expr, description=description, params=[dict(name=n, type=t) for n, t in params])

make("constant", "EQ_APPROVAL_LIMIT", parent=RULES, type="Decimal", value="500", description="Requests that cost more than this need approval")
make("constant", "EQ_STATUSES", parent=RULES, type="Text?list", value=["Submitted", "Approved", "Rejected"], description="Every status a request can have")
make("constant", "EQ_APPROVERS", parent=RULES, type="Group", value=APPROVERS, description="The group that approves requests")

rule("EQ_needsApproval", "/* Cost is for the whole request, not each item */\ntodecimal(ri!cost) > cons!EQ_APPROVAL_LIMIT", [("cost", "Decimal")], description="True when a request costs more than the limit")
rule("EQ_statusColor", 'a!match(\n  value: ri!status,\n  equals: "Approved", then: "#1B7F5C",\n  equals: "Rejected", then: "#B3261E",\n  default: "#9A5B00"\n)', [("status", "Text")], description="Colour for a status tag")
rule("EQ_getCategories", """a!queryRecordType(
  recordType: recordType!'EQ Category',
  filters: a!queryFilter(
    field: 'recordType!EQ Category.fields.active',
    operator: "=",
    value: true
  ),
  pagingInfo: a!pagingInfo(
    startIndex: 1,
    batchSize: 100,
    sort: a!sortInfo(field: 'recordType!EQ Category.fields.name', ascending: true)
  )
).data""".replace("recordType!'EQ Category'", "'recordType!EQ Category'"), description="Active categories, by name")

rule("EQ_RequestForm", """a!localVariables(
  local!categories: rule!EQ_getCategories(),
  a!formLayout(
    label: "Request equipment",
    instructions: "Requests over " & dollar(cons!EQ_APPROVAL_LIMIT) & " go to an approver.",
    contents: {
      a!sectionLayout(
        label: "What do you need?",
        contents: {
          a!textField(
            label: "Title",
            value: ri!title,
            saveInto: ri!title,
            characterLimit: 100,
            required: true,
            placeholder: "Two monitors for the support desk"
          ),
          a!columnsLayout(
            columns: {
              a!columnLayout(
                contents: a!dropdownField(
                  label: "Category",
                  placeholder: "Choose a category",
                  choiceLabels: index(local!categories, "name", {}),
                  choiceValues: index(local!categories, "id", {}),
                  value: ri!categoryId,
                  saveInto: ri!categoryId,
                  required: true
                )
              ),
              a!columnLayout(
                contents: a!integerField(
                  label: "Quantity",
                  value: ri!quantity,
                  saveInto: ri!quantity,
                  required: true,
                  validations: if(
                    and(a!isNotNullOrEmpty(ri!quantity), ri!quantity < 1),
                    "Ask for at least one",
                    null
                  )
                )
              ),
              a!columnLayout(
                contents: a!floatingPointField(
                  label: "Estimated cost",
                  value: ri!cost,
                  saveInto: ri!cost,
                  required: true
                )
              )
            }
          ),
          a!richTextDisplayField(
            value: a!richTextItem(text: "This request will need approval.", style: "STRONG", color: "ACCENT"),
            showWhen: rule!EQ_needsApproval(cost: ri!cost)
          )
        }
      ),
      a!sectionLayout(
        label: "Details",
        contents: {
          a!dateField(
            label: "Needed by",
            value: ri!neededBy,
            saveInto: ri!neededBy,
            validations: if(
              and(a!isNotNullOrEmpty(ri!neededBy), ri!neededBy < today()),
              "Choose today or a later date",
              null
            )
          ),
          a!paragraphField(label: "Reason", value: ri!reason, saveInto: ri!reason, height: "MEDIUM")
        }
      )
    },
    buttons: a!buttonLayout(
      primaryButtons: a!buttonWidget(label: "Send request", submit: true, style: "SOLID")
    )
  )
)""", [("title", "Text"), ("categoryId", "Integer"), ("quantity", "Integer"), ("cost", "Decimal"), ("neededBy", "Date"), ("reason", "Text")], "interface", "Form for a new request")

rule("EQ_ApprovalForm", """a!formLayout(
  label: "Approve equipment?",
  contents: {
    a!sectionLayout(
      contents: {
        a!textField(label: "Request", labelPosition: "ADJACENT", value: ri!request.title, readOnly: true),
        a!textField(label: "Quantity", labelPosition: "ADJACENT", value: ri!request.quantity, readOnly: true),
        a!textField(label: "Estimated cost", labelPosition: "ADJACENT", value: dollar(ri!request.cost), readOnly: true),
        a!textField(label: "Reason", labelPosition: "ADJACENT", value: ri!request.reason, readOnly: true)
      }
    ),
    a!paragraphField(
      label: "Note",
      instructions: "The requester can read this.",
      value: ri!note,
      saveInto: ri!note
    )
  },
  buttons: a!buttonLayout(
    primaryButtons: {
      a!buttonWidget(label: "Approve", value: true, saveInto: ri!approved, submit: true, style: "SOLID"),
      a!buttonWidget(label: "Reject", value: false, saveInto: ri!approved, submit: true, style: "OUTLINE", color: "NEGATIVE")
    }
  )
)""", [("request", RECORD), ("approved", "Boolean"), ("note", "Text")], "interface", "Form for the approver")

rule("EQ_RequestSummary", """a!columnsLayout(
  columns: {
    a!columnLayout(
      width: "WIDE",
      contents: {
        a!sectionLayout(
          label: "Request",
          contents: {
            a!textField(label: "Category", labelPosition: "ADJACENT", readOnly: true, value: ri!record['recordType!EQ Request.relationships.category.fields.name']),
            a!textField(label: "Quantity", labelPosition: "ADJACENT", readOnly: true, value: ri!record['recordType!EQ Request.fields.quantity']),
            a!textField(label: "Estimated cost", labelPosition: "ADJACENT", readOnly: true, value: dollar(ri!record['recordType!EQ Request.fields.cost'])),
            a!textField(label: "Needed by", labelPosition: "ADJACENT", readOnly: true, value: ri!record['recordType!EQ Request.fields.neededBy']),
            a!textField(label: "Reason", labelPosition: "ADJACENT", readOnly: true, value: ri!record['recordType!EQ Request.fields.reason'])
          }
        )
      }
    ),
    a!columnLayout(
      contents: {
        a!cardLayout(
          style: "#F6F3EE",
          contents: {
            a!tagField(
              tags: a!tagItem(
                text: ri!record['recordType!EQ Request.fields.status'],
                backgroundColor: rule!EQ_statusColor(status: ri!record['recordType!EQ Request.fields.status'])
              )
            ),
            a!textField(
              label: "Decision note",
              readOnly: true,
              value: a!defaultValue(ri!record['recordType!EQ Request.fields.decisionNote'], "No note")
            )
          }
        )
      }
    )
  }
)""", [("record", RECORD)], "interface", "Summary of one request")

rule("EQ_Dashboard", """a!localVariables(
  local!status: null,
  local!byStatus: a!queryRecordType(
    recordType: 'recordType!EQ Request',
    fields: a!aggregationFields(
      groupings: a!grouping(field: 'recordType!EQ Request.fields.status', alias: "status"),
      measures: {
        a!measure(function: "COUNT", field: 'recordType!EQ Request.fields.id', alias: "count"),
        a!measure(function: "SUM", field: 'recordType!EQ Request.fields.cost', alias: "cost")
      }
    ),
    pagingInfo: a!pagingInfo(1, 20)
  ).data,
  {
    a!columnsLayout(
      columns: a!forEach(
        items: cons!EQ_STATUSES,
        expression: a!localVariables(
          local!row: index(local!byStatus, wherecontains(fv!item, touniformstring(index(local!byStatus, "status", {}))), {}),
          a!columnLayout(
            contents: a!cardLayout(
              link: a!dynamicLink(value: if(local!status = fv!item, null, fv!item), saveInto: local!status),
              decorativeBarPosition: "START",
              decorativeBarColor: rule!EQ_statusColor(status: fv!item),
              contents: {
                a!richTextDisplayField(
                  labelPosition: "COLLAPSED",
                  value: {
                    a!richTextItem(text: fv!item, color: "SECONDARY"),
                    char(10),
                    a!richTextItem(text: tostring(a!defaultValue(index(index(local!row, 1, {}), "count", null), 0)), size: "LARGE", style: "STRONG"),
                    char(10),
                    a!richTextItem(text: dollar(a!defaultValue(index(index(local!row, 1, {}), "cost", null), 0)), color: "SECONDARY")
                  }
                )
              }
            )
          )
        )
      )
    ),
    a!columnChartField(
      label: "Cost by category",
      data: 'recordType!EQ Request',
      config: a!columnChartConfig(
        primaryGrouping: a!grouping(field: 'recordType!EQ Request.relationships.category.fields.name', alias: "category"),
        measures: a!measure(function: "SUM", field: 'recordType!EQ Request.fields.cost', label: "Cost", alias: "cost")
      )
    ),
    a!gridField(
      label: if(isnull(local!status), "All requests", local!status & " requests"),
      data: a!recordData(
        recordType: 'recordType!EQ Request',
        filters: a!queryFilter(
          field: 'recordType!EQ Request.fields.status',
          operator: "=",
          value: local!status,
          applyWhen: not(isnull(local!status))
        )
      ),
      columns: {
        a!gridColumn(
          label: "Request",
          sortField: 'recordType!EQ Request.fields.title',
          value: a!linkField(
            links: a!recordLink(
              label: fv!row['recordType!EQ Request.fields.title'],
              recordType: 'recordType!EQ Request',
              identifier: fv!identifier
            )
          )
        ),
        a!gridColumn(label: "Category", sortField: 'recordType!EQ Request.relationships.category.fields.name', value: fv!row['recordType!EQ Request.relationships.category.fields.name']),
        a!gridColumn(label: "Cost", align: "END", sortField: 'recordType!EQ Request.fields.cost', value: dollar(fv!row['recordType!EQ Request.fields.cost'])),
        a!gridColumn(label: "Requested by", sortField: 'recordType!EQ Request.fields.requestedBy', value: user(fv!row['recordType!EQ Request.fields.requestedBy'], "firstName") & " " & user(fv!row['recordType!EQ Request.fields.requestedBy'], "lastName")),
        a!gridColumn(
          label: "Status",
          sortField: 'recordType!EQ Request.fields.status',
          value: a!tagField(
            tags: a!tagItem(
              text: fv!row['recordType!EQ Request.fields.status'],
              backgroundColor: rule!EQ_statusColor(status: fv!row['recordType!EQ Request.fields.status'])
            )
          )
        )
      },
      pageSize: 10,
      initialSorts: a!sortInfo(field: 'recordType!EQ Request.fields.id', ascending: false),
      emptyGridMessage: "No requests yet. Use New request to add the first one."
    )
  }
)""", kind="interface", description="Totals by status and the latest requests")

# The process: form, optional approval, save, email
PM = make("processModel", "EQ New Request", parent=RULES, description="Collects a request, gets approval when it costs more than the limit, then saves it")
m = call("GET", f"objects/{PM}")["model"]
FIELDS = [("title", "Text"), ("categoryId", "Integer"), ("quantity", "Integer"), ("cost", "Decimal"), ("neededBy", "Date"), ("reason", "Text")]
pv = lambda n, t, p=False: dict(name=n, type=t, parameter=p, required=False, hidden=False)
m["pvs"] = [pv(n, t, True) for n, t in FIELDS] + [pv("request", RECORD), pv("approved", "Boolean"), pv("note", "Text")]
m["processName"] = '="Request: " & pv!title'
m["startForm"] = dict(expression="rule!EQ_RequestForm(" + ", ".join(f"{n}: pv!{n}" for n, _ in FIELDS) + ")", interface=None, inputs=[])
param = lambda name, ty, expr="", save="", custom=False: dict(name=name, type=ty, expr=expr, value=None, saveTo=save, custom=custom)
node = lambda i, kind, name, x, y, to, **k: dict(id=i, kind=kind, name=name, x=x, y=y, to=[dict(to=t, label=l, chained=False) for t, l in to], **k)
RT = "recordType!'EQ Request'"
fields = ",\n  ".join(f"'recordType!EQ Request.fields.{n}': pv!{n}" for n, _ in FIELDS)
m["nodes"] = [
    node(0, "core.0", "Start", 80, 200, [(2, "")]),
    node(2, "internal.16", "Prepare request", 220, 200, [(3, "")], outputs=[dict(target="request", expr=f"""'recordType!EQ Request'(
  {fields},
  'recordType!EQ Request.fields.status': "Submitted",
  'recordType!EQ Request.fields.requestedBy': pp!initiator,
  'recordType!EQ Request.fields.createdOn': now()
)""")]),
    node(3, "internal3.write_records_to_source_23r3", "Save request", 380, 200, [(4, "")],
         params=[param("Records", "Any Type", "pv!request")], outputs=[dict(target="request", expr="ac!RecordsUpdated[1]")]),
    node(4, "core.4", "Over the limit?", 540, 200, [(5, "Yes"), (6, "No")], rules=[dict(expr="rule!EQ_needsApproval(cost: pv!cost)", to=5)], defaultTo=6),
    node(5, "internal.17", "Approve request", 700, 80, [(7, "")], assignees=[dict(kind="expression", value="cons!EQ_APPROVERS")],
         form=dict(expression="rule!EQ_ApprovalForm(request: pv!request, approved: ac!approved, note: ac!note)", interface=None, inputs=[]),
         params=[param("approved", "Boolean", save="approved", custom=True), param("note", "Text", save="note", custom=True)]),
    node(6, "internal.16", "Approve automatically", 700, 320, [(7, "")], outputs=[dict(target="approved", expr="true"), dict(target="note", expr='"Under the limit, so approved automatically"')]),
    node(7, "internal.16", "Record the decision", 860, 200, [(8, "")], outputs=[dict(target="request", expr="""a!update(
  a!update(
    pv!request,
    'recordType!EQ Request.fields.status',
    if(pv!approved, "Approved", "Rejected")
  ),
  'recordType!EQ Request.fields.decisionNote',
  pv!note
)""")]),
    node(8, "internal3.write_records_to_source_23r3", "Save decision", 1020, 200, [(1, "")], params=[param("Records", "Any Type", "pv!request")]),
    node(1, "core.1", "End", 1180, 200, []),
]
update(PM, model=m)

update(REQUEST, lists=dict(
    filters=[dict(name="Status", label="Status", field=req["status"], multiple=False)],
    views=[dict(name='"Summary"', url="summary", ui="rule!EQ_RequestSummary(record: rv!record)")],
    actions=[dict(key="newRequest", title="New request", target=PM, context="", visible="true()", list=True)]),
    change=dict(fields=dict(listViewTemplateExpr="")))

SITE = make("site", "Equipment", url="equipment", description="Ask for equipment and follow your requests")
DASH = next(o["uuid"] for o in call("GET", "objects") if o["name"] == "EQ_Dashboard")
update(SITE, lists=dict(pages=[
    dict(name="Dashboard", url="dashboard", target=DASH, targetType="interface", visible=""),
    dict(name="Requests", url="requests", target=REQUEST, targetType="recordType", visible=""),
    dict(name="New request", url="new", target=PM, targetType="processModel", visible="")]))

LIST = make("webApi", "EQ List Requests", url="equipment-requests", method="GET", description="Requests as JSON, optionally by status", expression="""a!httpResponse(
  statusCode: 200,
  headers: a!httpHeader(name: "Content-Type", value: "application/json"),
  body: a!toJson(
    a!queryRecordType(
      recordType: 'recordType!EQ Request',
      filters: a!queryFilter(
        field: 'recordType!EQ Request.fields.status',
        operator: "=",
        value: http!request.queryParameters.status,
        applyWhen: a!isNotNullOrEmpty(http!request.queryParameters.status)
      ),
      pagingInfo: a!pagingInfo(1, 100)
    ).data
  )
)""")
make("webApi", "EQ Add Category", url="equipment-categories", method="POST", description="Adds a category from JSON like {\"name\": \"Phones\"}", expression="""a!localVariables(
  local!body: a!fromJson(http!request.body),
  if(
    a!isNullOrEmpty(index(local!body, "name", null)),
    a!httpResponse(statusCode: 400, body: "Send a name"),
    a!writeRecords(
      records: 'recordType!EQ Category'(
        'recordType!EQ Category.fields.name': local!body.name,
        'recordType!EQ Category.fields.active': true
      ),
      onSuccess: a!httpResponse(
        statusCode: 201,
        headers: a!httpHeader(name: "Content-Type", value: "application/json"),
        body: a!toJson(fv!recordsUpdated[1])
      ),
      onError: a!httpResponse(statusCode: 500, body: "Couldn't save the category")
    )
  )
)""")

# Who can use what
view, edit = dict(groups=[USERS, APPROVERS]), dict(groups=["SYSTEM_GROUP_ROLE_DESIGNERS"])
update(APP, roles={"administrators": edit})
for u in (REQUEST, CATEGORY): update(u, roles={"record_type_viewer": view, "record_type_administrator": edit})
update(LIST, roles={"web_api_viewer": view, "web_api_administrator": edit})
update(SITE, roles={"site_viewer": view, "site_administrator": edit})
update(PM, roles={"INITIATOR": view, "ADMIN_OWNER": edit})
update(RULES, roles={"readers": view, "administrators": edit})
out = sys.argv[1] if len(sys.argv) > 1 else os.path.join(os.path.dirname(__file__), "..", "examples", "equipment-requests.zip")
open(out, "wb").write(call("GET", f"export/{APP}", raw=True))
print("wrote", os.path.normpath(out), "application", APP)
