"""Build three sites around one delivery tracker using demo_api credentials."""
from pathlib import Path
from demo_api import call


def make(kind, name, **values):
    return call("POST", "objects", dict(kind=kind, name=name, app=app, **values))["uuid"]


def update(uid, **values):
    path = "objects/" + uid
    call("PUT", path, dict(version=call("GET", path)["version"], **values))


app = ""
app = make("application", "Dispatch", prefix="DS")
users = dict(groups=[make("group", "DS Viewers")])
edit = dict(groups=["SYSTEM_GROUP_ROLE_DESIGNERS"])
folder = make("rulesFolder", "DS Rules")
make("interface", "DS_Tracker", parent=folder, params=[dict(name="edition", type="Integer")],
     expression="""a!localVariables(
  local!selected: 2,
  local!e: ri!edition,
  local!bg: index({"#F2F5F7","#FFF2DA","#101722"}, local!e, ""),
  local!ink: index({"#102C46","#432041","#EFF6FF"}, local!e, ""),
  local!accent: index({"#005693","#8D165C","#71EDD3"}, local!e, ""),
  local!stops: {
    a!map(place: "Harbor Hall", code: "DL-301", stage: "Delivered", time: "08:45", note: "Signed for at the front desk."),
    a!map(place: "Orchard House", code: "DL-302", stage: "On the way", time: "11:30", note: "Use the garden entrance on Oak Street."),
    a!map(place: "Cedar Market", code: "DL-303", stage: "Scheduled", time: "14:15", note: "Collection point beside the north gate.")
  },
  local!current: local!stops[local!selected],
  a!headerContentLayout(backgroundColor: local!bg, contentsWidth: "WIDE", contentsPadding: "MORE", contents: {
    a!richTextDisplayField(value: a!richTextItem(style: "STRONG", color: local!accent,
      text: index({"PUBLIC WORKS    /    DISTRICT  07","SUNNY  •  SAME DAY","DISPATCH   /   SECTOR 07   /   03 STOPS"}, local!e, ""))),
    a!headingField(text: index({"Delivery register","Where’s my parcel?","Route 07"}, local!e, ""),
      size: if(local!e = 3,"LARGE","EXTRA_LARGE"), color: local!ink),
    a!horizontalLine(color: local!accent),
    a!cardLayout(style: index({"#FFFFFF","#FFD75B","#1E2C40"}, local!e, ""),
      shape: if(local!e = 2, "ROUNDED", "SQUARED"), padding: "MORE", showBorder: false, contents: {
        a!columnsLayout(columns: {
          a!columnLayout(contents: {
            a!richTextDisplayField(value: a!richTextItem(text: local!current.code & "    /    " & upper(local!current.stage), color: local!accent, style: "STRONG")),
            a!headingField(text: local!current.place, color: local!ink, size: "LARGE"),
            a!richTextDisplayField(value: a!richTextItem(text: local!current.note, color: local!ink))
          }),
          a!columnLayout(width: "NARROW", contents: {
            a!richTextDisplayField(value: a!richTextItem(text: "LOCAL TIME", color: local!accent, style: "STRONG")),
            a!headingField(text: local!current.time, size: "EXTRA_LARGE", color: local!ink)
          })
        })
    }),
    a!headingField(text: index({"Select a delivery","Your drop-offs","Stop sequence"}, local!e, ""), size: "MEDIUM", color: local!ink),
    if(local!e = 1,
      a!forEach(items: local!stops, expression: a!cardLayout(style: "#FFFFFF", showBorder: false, contents:
        a!sideBySideLayout(alignVertical: "MIDDLE", stackWhen: "PHONE", items: {
          a!sideBySideItem(item: a!richTextDisplayField(value: a!richTextItem(text: fv!item.code, color: local!accent, style: "STRONG"))),
          a!sideBySideItem(item: a!richTextDisplayField(value: fv!item.place)),
          a!sideBySideItem(item: a!richTextDisplayField(value: fv!item.stage & "   /   " & fv!item.time)),
          a!sideBySideItem(width: "MINIMIZE", item: a!buttonArrayLayout(buttons:
            a!buttonWidget(label: if(local!selected = fv!index, "Selected", "View") & " 0" & fv!index,
              style: if(local!selected = fv!index, "SOLID", "OUTLINE"), saveInto: a!save(local!selected, fv!index))))
        }))),
    a!columnsLayout(columns: a!forEach(items: local!stops, expression:
      a!columnLayout(contents: a!cardLayout(showBorder: false, padding: "STANDARD",
        style: if(local!e = 3, "#1E2C40", if(local!e = 2, index({"#FBD0D4","#D1F3E1","#DDDBFF"},fv!index,""), "#FFFFFF")),
        shape: if(local!e = 2, "ROUNDED", "SQUARED"), contents: {
          a!richTextDisplayField(value: a!richTextItem(text: fv!item.code & "    /    " & fv!item.time, color: local!accent, style: "STRONG")),
          a!headingField(text: fv!item.place, color: local!ink, size: "MEDIUM"),
          a!buttonArrayLayout(align: "START", buttons: a!buttonWidget(label: if(local!selected = fv!index, "Selected", "View") & " 0" & fv!index,
            style: if(local!selected = fv!index, "SOLID", "OUTLINE"), color: local!accent, saveInto: a!save(local!selected, fv!index)))
        })
      )
    )))
  })
)""")
for i, (name, url, header, accent, bg) in enumerate([
        ("County Service", "county", "#102C46", "#005693", "#F2F5F7"),
        ("Sunny Parcel", "sunny", "#FFB9BC", "#8D165C", "#FFF2DA"),
        ("Vector Ops", "vector", "#182335", "#71EDD3", "#101722")], 1):
    page = make("interface", "DS_" + url.title(), parent=folder, expression=f"rule!DS_Tracker(edition: {i})")
    site = make("site", name, url=url)
    settings = dict(primaryNavLayoutType="SIDEBAR" if i == 3 else "TOPBAR",
                    navigationBarStyle="STYLE2" if i == 2 else "STYLE1",
                    headerBackgroundColorExpr=f'"{header}"', accentColorExpr=f'"{accent}"',
                    selectedTabBackgroundColorExpr=f'"{accent}"', pageBackgroundColorExpr=f'"{bg}"')
    update(site, change=dict(fields=settings),
           lists=dict(pages=[dict(name="Deliveries", url="deliveries", target=page, targetType="interface", visible="")]))
    update(site, roles={"site_viewer": users, "site_administrator": edit})
update(app, roles={"administrators": edit})
update(folder, roles={"readers": users, "administrators": edit})
Path("examples/dispatch.zip").write_bytes(call("GET", "export/" + app, raw=True))
