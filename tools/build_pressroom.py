"""Build Pressroom in an empty Designer using the demo_api environment."""
from pathlib import Path
from demo_api import call


def make(kind, name, **values):
    return call("POST", "objects", dict(kind=kind, name=name, app=app, **values))["uuid"]


app = ""
app = make("application", "Pressroom", prefix="PR", description="A print shop's day board")
readers = make("group", "PR Readers")
folder = make("rulesFolder", "PR Rules")
board = make("interface", "PR_Board", parent=folder, expression="""a!localVariables(
  local!stage: {1,1,2,2,3,3},
  local!jobs: {
    a!map(title: "Night market", stock: "120 posters / cobalt", owner: "Mae"),
    a!map(title: "A field guide to moss", stock: "80 booklets / sage", owner: "Kit"),
    a!map(title: "Open studios", stock: "500 maps / vermilion", owner: "Leo"),
    a!map(title: "River cinema", stock: "60 posters / iris", owner: "Mae"),
    a!map(title: "Paper garden", stock: "200 cards / fern", owner: "Kit"),
    a!map(title: "The Sunday club", stock: "40 menus / ochre", owner: "Leo")
  },
  a!headerContentLayout(backgroundColor: "#F5F2EA", contentsWidth: "WIDE", contentsPadding: "MORE", contents: {
    a!richTextDisplayField(value: a!richTextItem(text: "P R E S S R O O M     /     STUDIO  04", style: "STRONG", color: "#823015")),
    a!headingField(text: "On the press", size: "EXTRA_LARGE", color: "#212834"),
    a!richTextDisplayField(value: a!richTextItem(text: length(where(local!stage = 3)) & " of 6 ready for pickup", size: "LARGE", style: "STRONG", color: "#145849")),
    a!columnsLayout(columns: a!forEach(items: {"Queued","Printing","Ready"}, expression: a!localVariables(
      local!lane: fv!index, local!count: length(where(local!stage = local!lane)),
      local!ink: index({"#943619","#383478","#145849"}, local!lane, ""),
      a!columnLayout(contents: {
        a!cardLayout(style: local!ink, showBorder: false, contents:
          a!richTextDisplayField(value: a!richTextItem(text: fv!item & "   /   " & local!count, style: "STRONG", color: "#FFFFFF", size: "MEDIUM_PLUS"))),
        if(local!count = 0, a!richTextDisplayField(value: "No jobs here"), {}),
        a!forEach(items: local!jobs, expression: a!localVariables(
          local!job: fv!item, local!i: fv!index,
          if(local!stage[local!i] <> local!lane, {},
            a!cardLayout(style: "#FFFFFF", shape: "SEMI_ROUNDED", padding: "STANDARD", contents: {
              a!richTextDisplayField(value: a!richTextItem(text: "0" & local!i & "    /    " & upper(local!job.owner), size: "SMALL", color: local!ink, style: "STRONG")),
              a!headingField(text: local!job.title, color: "#212834", size: "MEDIUM"),
              a!richTextDisplayField(value: local!job.stock),
              a!buttonArrayLayout(align: "START", buttons: {
                if(local!lane < 3, a!buttonWidget(label: if(local!lane = 1,"Print ","Finish ") & "0" & local!i,
                  color: local!ink, style: "SOLID", saveInto: a!save(local!stage[local!i], local!lane + 1)), {}),
                if(local!lane > 1, a!buttonWidget(label: "Back 0" & local!i,
                  saveInto: a!save(local!stage[local!i], local!lane - 1)), {})
              })
            })
          )
        ))
      })
    ))),
    a!horizontalLine(color: "#B7B4AB"),
    a!richTextDisplayField(value: "Practice board   /   Changes stay on this screen. Reload to reset.")
  })
)""")
portal = make("portal", "Pressroom", url="press")
call("PUT", "objects/" + portal, dict(version=1, portal=dict(headerBackgroundColor="#212834",
     backgroundColor="#F5F2EA", accentColor="#383478", pages=[dict(name="Day board", url="day", fullWidth=True, target=board)])))
edit = dict(groups=["SYSTEM_GROUP_ROLE_DESIGNERS"])
call("PUT", "objects/" + app, dict(version=1, roles={"administrators": edit}))
call("PUT", "objects/" + folder, dict(version=1, roles={"readers": dict(groups=[readers]), "administrators": edit}))
Path("examples/pressroom.zip").write_bytes(call("GET", f"export/{app}", raw=True))
