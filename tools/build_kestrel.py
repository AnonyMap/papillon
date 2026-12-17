"""Export the reference app from an empty training server using demo_api credentials.

Rebuilding assigns new UUIDs. Keep the checked-in ZIP for existing installations.
The course installer creates the accounts and loads examples/kestrel.sql separately.
"""
from pathlib import Path
from demo_api import call


def make(kind, name, **values):
    return call("POST", "objects", dict(kind=kind, name=name, app=app, **values))["uuid"]


def update(uid, **values):
    path = "objects/" + uid
    call("PUT", path, dict(version=call("GET", path)["version"], **values))


app = ""
app = make("application", "Kestrel Cycleworks", prefix="KC",
           description="A repair estimate for a shared bicycle fleet.")
crew = dict(groups=[make("group", "KC " + name) for name in ("Dispatchers", "Mechanics", "Supervisors")])
edit = dict(groups=["SYSTEM_GROUP_ROLE_DESIGNERS"])
folder = make("rulesFolder", "KC Workshop")
make("rule", "KC_Review", parent=folder, params=[dict(name="estimate", type="Integer")],
     description="Route estimates of 150 credits or more to the shift lead.",
     expression='if(ri!estimate >= 150, "Supervisor review", "Bench approval")')
board = make("interface", "KC_Quote", parent=folder, description="Try a quote without changing a cycle.",
             expression="""a!localVariables(
  local!estimate: 125,
  a!sectionLayout(label: "Kestrel Cycleworks", contents: {
    a!headingField(text: "Who signs off?", size: "MEDIUM"),
    a!integerField(label: "Repair estimate in credits", value: local!estimate,
      saveInto: local!estimate, required: true),
    a!richTextDisplayField(label: "Route", value: a!richTextItem(
      text: rule!KC_Review(estimate: local!estimate), style: "STRONG")),
    a!richTextDisplayField(value: "Try 149 and 150. This calculator does not submit a repair.")
  })
)""")
site = make("site", "Kestrel Workshop", url="kc-workshop")
update(site, lists=dict(pages=[dict(name="Estimate", url="estimate", target=board,
                                    targetType="interface", visible="")]))
update(site, roles={"site_viewer": crew, "site_administrator": edit})
update(folder, roles={"readers": crew, "administrators": edit})
update(app, roles={"administrators": edit})
Path("examples/kestrel.zip").write_bytes(call("GET", "export/" + app, raw=True))
