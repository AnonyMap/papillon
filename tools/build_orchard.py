"""Build Night Orchard in an empty Designer using demo_api credentials."""
import base64
from pathlib import Path
from demo_api import call


def make(kind, name, **values):
    return call("POST", "objects", dict(kind=kind, name=name, app=app, **values))["uuid"]


def update(uid, **values):
    path = "objects/" + uid
    call("PUT", path, dict(version=call("GET", path)["version"], **values))


app = ""
app = make("application", "Night Orchard", prefix="NO", description="A dark sky club membership preview")
readers = make("group", "NO Visitors")
folder = make("rulesFolder", "NO Rules")
art = base64.b64encode(Path("examples/orchard.png").read_bytes()).decode()
make("rule", "NO_Moonrise", parent=folder, expression='"data:image/png;base64,' + art + '"')
home = make("interface", "NO_Club", parent=folder, expression="""a!localVariables(
  local!faq: 0, local!plan: "Solo", local!email: "", local!joined: false,
  a!headerContentLayout(backgroundColor: "#FFF6E6", contentsWidth: "WIDE", contentsPadding: "MORE", contents: {
    a!cardLayout(style: "#171433", shape: "SEMI_ROUNDED", showBorder: false, padding: "MORE", contents:
      a!columnsLayout(alignVertical: "MIDDLE", columns: {
        a!columnLayout(contents: {
          a!richTextDisplayField(value: a!richTextItem(text: "✦   NIGHT ORCHARD    /    SKY CLUB", color: "#FFCB85", style: {"STRONG","SPACED"})),
          a!headingField(text: "Meet the night shift.", size: "EXTRA_LARGE", color: "#FFF6E6"),
          a!richTextDisplayField(value: a!richTextItem(size: "MEDIUM_PLUS", color: "#E3D9FF",
            text: "Leave the city lights below. Join a small circle of stargazers in the apple hills every new moon.")),
          a!richTextDisplayField(value: a!richTextItem(text: "SUMMER SERIES   /   JUN – AUG", color: "#FFCB85", style: "STRONG"))
        }),
        a!columnLayout(contents: a!imageField(size: "FIT", images: a!webImage(source: rule!NO_Moonrise(),
          altText: "An observatory silhouetted against an apricot moon above violet hills")))
      })),
    a!columnsLayout(columns: a!forEach(items: {"Ride up","Look closer","Stay warm"}, expression:
      a!columnLayout(contents: a!cardLayout(style: index({"#FFD197","#E3D7FF","#FFBDAA"},fv!index,""), showBorder: false,
        shape: "SEMI_ROUNDED", padding: "MORE", contents: {
          a!richTextDisplayField(value: a!richTextItem(text: "0" & fv!index & "   /   " & index({"19:30","21:00","22:30"},fv!index,""), style: "STRONG",color: "#58264E")),
          a!headingField(text: fv!item, size: "MEDIUM_PLUS", color: "#171433"),
          a!richTextDisplayField(value: index({"Catch the hill shuttle at Lantern Square.","Find Saturn’s rings with a guide at your side.","Share hot cider around the orchard stove."},fv!index,""))
        })))),
    a!headingField(text: "Three nights under the stars", size: "LARGE", color: "#281941"),
    a!columnsLayout(columns: a!forEach(items: {"Solo","Pair"}, expression:
      a!columnLayout(contents: a!cardLayout(style: "#FFFFFF", padding: "MORE", shape: "SEMI_ROUNDED", contents: {
        a!headingField(text: fv!item & if(fv!isLast,"    /    $60","    /    $36"), color: "#58264E"),
        a!richTextDisplayField(value: if(fv!isLast,"Two seats each night. Bring a different friend each time.","One seat for each outing. All gear included.")),
        a!buttonArrayLayout(align: "START", buttons: a!buttonWidget(label: if(local!plan = fv!item,"Selected ","Choose ") & fv!item,
          style: if(local!plan = fv!item,"SOLID","OUTLINE"), color: "#58264E", saveInto: {a!save(local!plan,fv!item),a!save(local!joined,false)}))
      })))),
    a!cardLayout(style: "#281941", padding: "MORE", showBorder: false, shape: "SEMI_ROUNDED", contents: {
      a!richTextDisplayField(value: a!richTextItem(text: "FIELD NOTES   /   LAST SUMMER", color: "#FFCB85", style: "STRONG")),
      a!columnsLayout(columns: a!forEach(items: {"“I saw four tiny moons in a perfect row. I drew them on the bus home.”   —   Uma","“My father and I still call each other when Jupiter comes up.”   —   Kit"},
        expression: a!columnLayout(contents: a!richTextDisplayField(value: a!richTextItem(text: fv!item, color: "#FFF6E6", size: "MEDIUM_PLUS", style: "EMPHASIS")))))
    }),
    a!columnsLayout(columns: {
      a!columnLayout(contents: {
        a!headingField(text: "Before you go", color: "#281941"),
        a!forEach(items: {"What if it rains?","Do I need a telescope?","When do we get back?"}, expression:
          a!cardLayout(style: "#FFFFFF", shape: "SEMI_ROUNDED", link: a!dynamicLink(label: fv!item,
            saveInto: a!save(local!faq,if(local!faq = fv!index,0,fv!index))), contents: {
            a!richTextDisplayField(value: a!richTextItem(text: if(local!faq = fv!index,"−   ","+   ") & fv!item, style: "STRONG", color: "#58264E")),
            if(local!faq = fv!index,a!richTextDisplayField(value: index({"We move to the next clear Saturday.","We supply scopes and binoculars.","The shuttle reaches Lantern Square at midnight."},fv!index,"")),{})
          }))
      }),
      a!columnLayout(contents: a!cardLayout(style: "#FFD197", shape: "SEMI_ROUNDED", padding: "MORE", showBorder: false, contents: {
        a!headingField(text: "Join the club   /   " & local!plan, color: "#281941"),
        a!richTextDisplayField(value: "Practice signup only. Use a fictional address. No charge or email."),
        if(local!joined, a!richTextDisplayField(value: a!richTextItem(text: "Welcome to Night Orchard! Your " & local!plan & " pass is ready.",style: "STRONG")), {
          a!textField(label: "Email address", required: true, value: local!email, saveInto: local!email,
            validations: if(or(a!isNullOrEmpty(local!email),regexmatch("^[^ @]+@[^ @]+[.][^ @]+$",local!email)),{},"Enter a valid email address.")),
          a!buttonArrayLayout(align: "START",buttons: a!buttonWidget(label: "Reserve my pass", color: "#281941", style: "SOLID",validate: true,saveInto: a!save(local!joined,true)))
        })
      }))
    }),
    a!horizontalLine(color: "#A58983"),
    a!richTextDisplayField(align: "CENTER", value: a!richTextItem(text: "✦   NIGHT ORCHARD     /     LANTERN HILLS     /     FICTITIOUS SKY CLUB", color: "#58264E", size: "SMALL", style: "STRONG"))
  })
)""")
portal = make("portal", "Night Orchard", url="orchard")
update(portal, portal=dict(headerBackgroundColor="#171433", backgroundColor="#FFF6E6", accentColor="#FFCB85",
                           pages=[dict(name="Summer passes", url="summer", fullWidth=True, target=home)]))
edit = dict(groups=["SYSTEM_GROUP_ROLE_DESIGNERS"])
update(app, roles={"administrators": edit})
update(folder, roles={"readers": dict(groups=[readers]), "administrators": edit})
Path("examples/night-orchard.zip").write_bytes(call("GET", "export/" + app, raw=True))
