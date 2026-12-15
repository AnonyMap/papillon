# Case management

**Available now: categories, case types and field definitions.** Start a fresh `./demo.sh`, sign in as `admin` and open [Case Management](http://localhost:8080/suite/sites/cases) for three read-only lists. Manager group and default team refer to packaged groups. Membership and case permissions are future work.

On another Papillon server, run `papillon deploy import examples/case-management.zip`. Import creates the constraints without sample data. Optionally run `examples/case-management.sql` once against the same PostgreSQL database with empty CM tables. It looks up the groups by name and stores their UUIDs. Papillon exports retain the [constraint declarations](COMPATIBILITY.md#deliberate-differences); don't assume Appian applies them.

Repair and Room booking share Building; only Repair has Fault. Account access belongs to another category. Contact number applies to all three. To build a fresh package from source, run `CASES_OUT=target/new-cases.zip tests/all.sh quick` with an unused output path.

## Application plan

Build one example application in `examples/`, packaged like Equipment Requests. Use ordinary Papillon record types, interfaces, groups, a decision, process models and sites. Managers change the way cases run by editing records, not by editing process models. Export to Appian remains untested.

## 1. People and screens

**Case workers — Workspace.** My Cases lists cases I own. Team Cases also shows unclaimed work and cases owned by teammates. Both lists show number, title, status, priority, owner and next deadline. A worker can claim an unowned case or open **New Case**, choose a type and fill in the fields that apply.

The case page puts the next task beside the case details. **Tasks** shows assignments, deadlines and outcomes. **Notes** and **Documents** distinguish internal material from items shared with the requester. **History** shows who opened, routed, claimed or closed the case and when each task finished.

**Case managers — Control Panel.** Managers create categories and manage only categories their group owns. Within a category they define types, fields and reusable task blocks. For each type they arrange blocks in order, set deadlines and routing rules, preview the intake form and publish. Only application administrators change fields shared by every category.

**Requesters — My Cases.** Signed-in requesters see cases they opened, check status and add notes or files. Opening a case for someone else records that person separately; it does not automatically grant them access.

Use group membership and record security, not hidden buttons. Workers handle their teams’ cases but cannot change setup. Manager rights alone do not grant access to case contents. Apply the same restrictions to related records and downloads. No role above needs Designer.

### Example: a building repair

Facilities owns the **Buildings** category. A manager adds **Repair**, with **Contact number** from all cases, **Building** from Buildings and **Fault** from Repair. A worker reports a leak. Building routes it to the North team. A teammate claims it, confirms the repair and uploads a photo. The final step emails the requester and the case closes.

## 2. Records and processes

Each record has an ID. References below point to records, users, groups or existing Papillon objects. Store field definitions and values as rows so adding a field needs no database migration.

| Record type | Fields |
|---|---|
| Category | Name, manager group |
| Case type | Category, name, default team, business-days flag, published workflow |
| Field | Scope (all, category or type), category or type if applicable, label, data type, choices, required, display order |
| Case | Unique number, title, type, status, priority, opened by, for whom, team, owner, opened at, closed at, workflow version, parent case if any |
| Field value | Case, field, value validated against its data type |
| Workflow / Block placement | Workflow: type, version, draft or published. Placement: workflow, position, task block |
| Task block / Step | Block: category, name, revision. Step: block, position, task kind, instructions or settings, time allowed, escalation group |
| Routing rule | Type, order, field, comparison, value, destination team |
| Case task | Case, step, process reference, assignee, status, due at, escalated at, outcome, completed at |
| Note / Document link | Case, author, timestamp, visibility, note text or uploaded document ID |
| Mailbox | Shared address, case type |

**Open case.** Combine fields from all three scopes, validate input and assign a number. A decision object evaluates ordered routing rules against the submitted values. First match wins; otherwise use the type’s default team. Save the case as Open with no individual owner. Pin the published workflow and its block revisions so later edits affect only new cases.

**Run case.** One process walks the blocks and steps in order. Each step calls one reusable process: confirm work, record a decision, collect a document, open a linked child case or send an email. Save the outcome before advancing. A decision records the choice; the first version has no branching. Claiming sets the owner and status to In progress. After the last successful step, set Closed and record the time.

**Watch deadlines.** Calculate due time when a task starts. Use the business calendar for types counting working days. A timer checks whether the task is still open, flags it overdue in Workspace and notifies the escalation group once if configured.

**Receive email.** Map the shared address to a type, use the subject as title, retain the sender and message in a note, link attachments and call Open case. Route missing required details to a worker for intake before starting the workflow. A sender address alone grants no access.

**Platform work when needed:** record events for History, document access checks before sharing files, a business calendar for deadlines and incoming mail to start processes. Anonymous intake and AI assistance are separate decisions, outside this plan.
