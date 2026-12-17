"""Build Tideworks in an empty Designer using demo_api credentials."""
from pathlib import Path
from demo_api import call


def make(kind, name, **values):
    return call("POST", "objects", dict(kind=kind, name=name, app=app, **values))["uuid"]


def update(uid, **values):
    path = "objects/" + uid
    call("PUT", path, dict(version=call("GET", path)["version"], **values))


app = ""
app = make("application", "Tideworks", prefix="TW", description="Harbor operations")
users = dict(groups=[make("group", "TW Operators")])
edit = dict(groups=["SYSTEM_GROUP_ROLE_DESIGNERS"])
folder = make("rulesFolder", "TW Rules")
calls = make("recordType", "TW Arrival", plural="Arrivals", table="tw_arrival",
             fields=[dict(name="id", label="ID", type="Integer", key=True)] +
                    [dict(name=n, label=n.title(), type="Text") for n in ("vessel", "berth", "stage", "cargo", "agent")] +
                    [dict(name="units", label="Containers", type="Integer")])
make("interface", "TW_Manifest", parent=folder,
     params=[dict(name="ship", type="{urn:com:appian:recordtype:datatype}" + calls)],
     expression="""a!cardLayout(style: "#112D45", padding: "MORE", contents: {
  a!richTextDisplayField(value: a!richTextItem(text: "ARRIVAL MANIFEST   /   " & upper(ri!ship.berth), color: "#68E4D1", style: "STRONG")),
  a!headingField(text: ri!ship.vessel, color: "#FFFFFF", size: "EXTRA_LARGE"),
  a!richTextDisplayField(value: a!richTextItem(text: ri!ship.stage & "   /   " & ri!ship.units & " containers of " & ri!ship.cargo, color: "#FFFFFF")),
  a!richTextDisplayField(value: a!richTextItem(text: "Dock lead   /   " & ri!ship.agent, color: "#68E4D1"))
})""")
update(calls, lists=dict(views=[dict(name='"Manifest"', url="manifest", ui="rule!TW_Manifest(ship: rv!record)")]))
update(calls, roles={"record_type_viewer": users, "record_type_administrator": edit})
board = make("interface", "TW_Watch", parent=folder, expression="""a!localVariables(
  local!stage: "All",
  local!ships: a!queryRecordType(recordType: 'recordType!TW Arrival', pagingInfo: a!pagingInfo(1,100)).data,
  local!stages: {"Inbound","Unloading","Cleared"},
  local!counts: a!forEach(items: local!stages, expression: length(where(index(local!ships,"stage",{}) = fv!item))),
  local!berths: {"East","West","South","North"},
  local!loads: a!forEach(items: local!berths, expression:
    sum(index(index(local!ships,"units",{}),where(index(local!ships,"berth",{}) = fv!item),0))),
  a!headerContentLayout(backgroundColor: "#E8EFF5", contentsWidth: "WIDE", contentsPadding: "MORE", contents: {
    a!richTextDisplayField(value: a!richTextItem(text: "PORT 08    /    MORNING WATCH    •    10:00", color: "#126761", style: {"SPACED","STRONG"},size: "SMALL")),
    a!headingField(text: "Harbor operations", color: "#112D45", size: "LARGE_PLUS"),
    a!columnsLayout(columns: a!forEach(items: {0,2}, expression: a!localVariables(
      local!offset: fv!item,
      a!columnLayout(contents: a!columnsLayout(stackWhen: "NEVER", columns: a!forEach(items: {1,2}, expression: a!localVariables(
        local!i: local!offset + fv!item,
        a!columnLayout(contents: a!cardLayout(style: index({"#112D45","#164783","#006760","#55408F"},local!i,""),
          padding: "STANDARD", shape: "SEMI_ROUNDED", showBorder: false, contents: {
            a!richTextDisplayField(value: a!richTextItem(text: index({"VESSELS","CONTAINERS","UNLOADING","CLEARED"},local!i,""), color: "#FFFFFF", style: "STRONG", size: "SMALL")),
            a!headingField(text: tostring(index({length(local!ships),sum(local!loads),local!counts[2],local!counts[3]},local!i,0)), color: "#FFFFFF", size: "LARGE_PLUS")
          }))
      ))))
    ))),
    a!columnsLayout(columns: {
      a!columnLayout(contents: a!cardLayout(style: "#FFFFFF", shape: "SEMI_ROUNDED", showBorder: false, contents: {
        a!headingField(text: "Crane moves per hour", size: "MEDIUM", color: "#112D45"),
        a!areaChartField(categories: {"04","05","06","07","08","09","10"}, series: {
          a!chartSeries(label: "Today", data: {12,28,21,44,38,59,53},color: "#087F75"),
          a!chartSeries(label: "Yesterday", data: {8,19,25,15,33,32,41},color: "#7162CF")
        })
      })),
      a!columnLayout(contents: a!cardLayout(style: "#FFFFFF", shape: "SEMI_ROUNDED", showBorder: false, contents: {
        a!headingField(text: "Containers by berth", size: "MEDIUM", color: "#112D45"),
        a!columnChartField(categories: local!berths, series: a!chartSeries(label: "Containers", data: local!loads, color: "#216BC2"))
      })),
      a!columnLayout(contents: a!cardLayout(style: "#FFFFFF", shape: "SEMI_ROUNDED", showBorder: false, contents: {
        a!headingField(text: "Vessel status", size: "MEDIUM", color: "#112D45"),
        a!pieChartField(series: a!forEach(items: local!stages, expression:
          a!chartSeries(label: fv!item, data: local!counts[fv!index],color: index({"#E98428","#087F75","#7162CF"},fv!index,""))))
      }))
    }),
    a!cardLayout(style: "#FFFFFF", shape: "SEMI_ROUNDED", showBorder: false, padding: "STANDARD", contents: {
      a!headingField(text: "Arrival register", color: "#112D45", size: "MEDIUM_PLUS"),
      a!buttonArrayLayout(align: "START", buttons: a!forEach(items: {"All","Inbound","Unloading","Cleared"}, expression:
        a!buttonWidget(label: fv!item, color: "#164783", style: if(local!stage = fv!item,"SOLID","OUTLINE"), saveInto: a!save(local!stage,fv!item)))),
      a!gridField(data: a!recordData(recordType: 'recordType!TW Arrival', filters: a!queryFilter(
        field: 'recordType!TW Arrival.fields.stage', operator: "=", value: local!stage, applyWhen: local!stage <> "All")),
        columns: {
          a!gridColumn(label: "Vessel", sortField: 'recordType!TW Arrival.fields.vessel', value:
            a!linkField(links: a!recordLink(label: fv!row['recordType!TW Arrival.fields.vessel'], recordType: 'recordType!TW Arrival', identifier: fv!identifier))),
          a!gridColumn(label: "Berth", value: fv!row['recordType!TW Arrival.fields.berth']),
          a!gridColumn(label: "Status", value: fv!row['recordType!TW Arrival.fields.stage']),
          a!gridColumn(label: "Units", align: "END", value: fv!row['recordType!TW Arrival.fields.units'])
        })
    })
  })
)""")
site = make("site", "Tideworks", url="tide")
update(site, change=dict(fields=dict(headerBackgroundColorExpr='"#112D45"', accentColorExpr='"#164783"',
                                     pageBackgroundColorExpr='"#E8EFF5"')),
       lists=dict(pages=[dict(name="Watch", url="watch", target=board, targetType="interface", visible=""),
                         dict(name="Arrivals", url="arrivals", target=calls, targetType="recordType", visible="")]))
update(site, roles={"site_viewer": users, "site_administrator": edit})
update(app, roles={"administrators": edit})
update(folder, roles={"readers": users, "administrators": edit})
Path("examples/tideworks.zip").write_bytes(call("GET", "export/" + app, raw=True))
