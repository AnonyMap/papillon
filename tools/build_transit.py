#!/usr/bin/env python3
"""Build the Northline transit portal in an empty Designer, like build_grants.py."""
import sys
from demo_api import call

app = ""
def make(kind, name, **values):
    return call("POST", "objects", dict(kind=kind, name=name, app=app, **values))["uuid"]

def update(uid, **values):
    call("PUT", "objects/" + uid, dict(version=1, **values))

app = make("application", "Northline", prefix="NL", description="Public rail service bulletin")
readers = make("group", "NL Readers")
folder = make("rulesFolder", "NL Rules")
routes = make("recordType", "NL Line", plural="Lines", table="nl_line",
              fields=[dict(name="id", label="ID", type="Integer", key=True)] +
                     [dict(name=n, label=n.title(), type="Text") for n in ("code","route","color","notice","detail")])

board = make("interface", "NL_Board", parent=folder, expression="""a!localVariables(
  local!alerts: false, local!open: 0,
  local!lines: a!queryRecordType(recordType: 'recordType!NL Line',
    pagingInfo: a!pagingInfo(1,100,a!sortInfo('recordType!NL Line.fields.code',true))).data,
  local!issues: length(where(index(local!lines,"notice",{}) <> "On time")),
  a!headerContentLayout(backgroundColor: "#101827", contentsWidth: "MEDIUM", contentsPadding: "MORE", contents: {
    a!richTextDisplayField(value: a!richTextItem(text: "N / L     •     METRO RAIL     /     DEMO", color: "#75F4D7", style: "STRONG", size: "SMALL")),
    a!headingField(text: "Service status", color: "#F5F8FF", size: "LARGE_PLUS"),
    a!richTextDisplayField(value: a!richTextItem(color: "#C0CCE3", text: "Morning bulletin   /   08:15   •   " & local!issues & " of " & length(local!lines) & " lines affected")),
    a!columnsLayout(stackWhen: "NEVER", spacing: "DENSE", columns: a!forEach(items: {"All lines","Alerts only"}, expression:
      a!columnLayout(contents: a!cardLayout(shape: "SEMI_ROUNDED", showBorder: false,
        style: if(local!alerts = fv!isLast,"#75F4D7","#293750"),
        link: a!dynamicLink(label: fv!item, saveInto: {a!save(local!alerts,fv!isLast),a!save(local!open,0)}),
        contents: a!richTextDisplayField(align: "CENTER", value: a!richTextItem(text: fv!item, style: "STRONG",
          color: if(local!alerts = fv!isLast,"#101827","#FFFFFF"))))))),
    a!forEach(items: local!lines, expression: a!localVariables(
      local!line: fv!item, local!expanded: local!open = local!line.id,
      if(and(local!alerts,local!line.notice = "On time"), {},
        a!cardLayout(style: "#1C2940", shape: "SEMI_ROUNDED", showBorder: false, padding: "STANDARD",
          link: a!dynamicLink(label: local!line.route, saveInto: a!save(local!open,if(local!expanded,0,local!line.id))),
          contents: {
            a!sideBySideLayout(alignVertical: "MIDDLE", items: {
              a!sideBySideItem(width: "MINIMIZE", item: a!stampField(text: local!line.code, backgroundColor: local!line.color, contentColor: "#101827", size: "SMALL")),
              a!sideBySideItem(item: a!richTextDisplayField(value: a!richTextItem(text: local!line.route, color: "#FFFFFF", style: "STRONG"))),
              a!sideBySideItem(width: "MINIMIZE", item: a!richTextDisplayField(value: a!richTextItem(
                text: local!line.notice & if(local!expanded,"   −","   +"), size: "SMALL", style: "STRONG",
                color: if(local!line.notice = "On time","#75F4D7","#FFCA77"))))
            }),
            if(local!expanded, {a!horizontalLine(color: "#374960"),
              a!richTextDisplayField(value: a!richTextItem(text: local!line.detail, color: "#DFE8FA"))}, {})
          })
      )
    )),
    a!richTextDisplayField(value: a!richTextItem(text: "Select a line for travel advice. Fictional network and schedules.", size: "SMALL", color: "#AFBDD7"))
  })
)""")
portal = make("portal", "Northline", url="rail")
update(portal, portal=dict(headerBackgroundColor="#101827", backgroundColor="#101827", accentColor="#75F4D7",
                           pages=[dict(name="Network", url="network", fullWidth=True, target=board)]))
edit = dict(groups=["SYSTEM_GROUP_ROLE_DESIGNERS"])
update(app, roles={"administrators": edit})
update(folder, roles={"readers": dict(groups=[readers]), "administrators": edit})
update(routes, roles={"record_type_viewer": dict(groups=[readers]), "record_type_administrator": edit})
with open(sys.argv[1] if len(sys.argv)>1 else "examples/northline.zip", "wb") as out:
    out.write(call("GET", f"export/{app}", raw=True))
