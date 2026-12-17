# Building Compliance, the advanced example

Building Compliance keeps six buildings safe and legal. Every fire alarm, sprinkler, lift, boiler, fire door and structure has inspections that a regulation requires. Inspectors record what they find. Each finding becomes a corrective action with a deadline set by its severity. A critical finding goes to a structural engineer and to fire safety at the same time, and either of them can restrict the building. A building gets its certificate only when nothing serious is open and no equipment is overdue.

It's built to use as much of Papillon as a real application would. Read it in Papillon Workbench (Designer) to see how each part is done.

## Start it

The quickest way is in your browser, with nothing to install: [open it as Carla](https://anonymap.github.io/papillon/suite/sites/compliance?as=carla) and use the orange **Sample** button to become someone else. Email is off there, but everything else works.

To run it yourself:

```sh
./demo.sh advanced
```

Open <http://localhost:8080/suite/sites/compliance>. Every password is `papillon-demo`.

| Sign in as | Who they are | What they see |
|---|---|---|
| `carla` | Compliance officer | Every building. Schedules inspections and accepts or sends back fixes |
| `ivan`, `nora` | Inspectors | Every building. Carry out inspections |
| `sam`, `mia` | Site managers | Only their own three buildings. Fix what inspections find |
| `erin` | Structural engineer | Every building. Reviews critical findings |
| `fred` | Fire safety | Every building. Reviews critical findings |

## Walk through it

Use one private browser window per person.

1. **carla** opens the **Dashboard**. It shows open and critical findings, overdue equipment, expiring certificates, her tasks, and the inspections coming up, with late ones marked.
2. **carla** opens **Schedule**. She chooses St Agnes Clinic, then its boiler. Only the equipment of that building is offered, and only the requirements for that kind of equipment. She picks today and **ivan**, then **Schedule**.
3. **ivan** opens the task. The form has three steps. He goes through the checklist and fails the first item. **Next** won't move on until every item has an answer, and the findings step won't let him finish until a failed item has a finding. He adds a finding, makes it **Critical**, and sees that it must be fixed within 2 days. The review step warns him what a critical finding sets off.
4. **erin** and **fred** each get a review at the same time. Fred chooses **Restrict use until fixed**. He has to give reasons. When both have answered, St Agnes Clinic is **Restricted**.
5. **sam** gets the corrective action. He plans the fix, with a date no later than the due date. **carla** sends it back. That needs a note, so she writes one. **sam** sees why it came back, plans again, and **carla** accepts it. The finding is closed.
6. **sam** opens **Buildings** and sees only his three. **mia** sees the other three.

## What it's made of

| Part | Where to look in Workbench |
|---|---|
| Six record types with relationships: buildings, requirements, equipment, inspections, findings, certificates | **BC Site**, **BC Finding** and the others |
| Record-level security: site managers see only their buildings and what belongs to them, including through relationships | Each record type's **Record-Level Security** |
| A custom record field worked out by a decision table: each building's risk tier | **BC Site** > **Risk tier**, and **BC_riskTier** |
| Expression rules with test cases | **BC_slaDays**, **BC_nextDue**, **BC_score** and the colour rules |
| Groups inside a parent group that the application is shared with | **BC Staff** and its groups |
| A start form whose choices depend on earlier answers | **BC_ScheduleForm** |
| A wizard with an editable grid, and checks before moving on | **BC_InspectionForm** |
| A button in a validation group, so only one answer needs a note | **BC_VerifyForm** |
| Swim lanes. A lane that assigns its tasks, including by expression | **BC Inspection** and **BC Corrective Action** |
| Deadlines, escalations that email a group, and a time limit that marks an inspection missed | The tasks in **BC Inspection** |
| One corrective action per finding: a subprocess for each item of a list, not waited for | **Start a corrective action for each** |
| Two reviews at once, joined by an AND gateway | **Both reviews** and **Both done** |
| A loop that sends a fix back until it's accepted | **BC Corrective Action** |
| A dashboard with charts over related records and a task report | **BC_Dashboard** and **BC Open Tasks** |
| User filters, one with a default of only what's still open | **BC Finding** > **User Filters** |
| A web API for building sensors to report alarms | **BC Sensor Alarm** |

## Rebuild it

`tools/build_compliance.py` builds the application through Workbench's API, against an empty environment. `tools/build_compliance_data.py` writes the sample data. The data is the same each time, and its dates count from the day it's loaded.

```sh
PAPILLON_URL=http://localhost:8080 PAPILLON_API_KEY=... tools/build_compliance.py
tools/build_compliance_data.py
```
