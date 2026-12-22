# Case management

Case Management is a Papillon application made only of ordinary objects: twelve record types, rules, interfaces, an optional AI Ability, fifteen process models and three sites. Managers change how cases run by editing records in a site, never by opening Papillon Workbench (Designer). It moves to another Papillon (or, untested, to Appian) as one package: `examples/case-management.zip`, built by `tools/build_cases.py`.

## Try it

Start `./demo.sh` and sign in with password `papillon-demo`:

| Who | Is | Opens |
|---|---|---|
| rita | a requester | [Requests](http://localhost:8080/suite/sites/requests): New Request, and My Requests to follow hers |
| nate | a case worker on the North team | [Case Workspace](http://localhost:8080/suite/sites/cases): Overview, My Cases, Team Cases, All Cases, New Case |
| wendy | a case worker on the Maintenance team | the same workspace, with her team's cases |
| maria | a case manager for Buildings | [Case Kit](http://localhost:8080/suite/sites/case-setup): dashboard, categories, case types, fields and task blocks |

A walk through it:

1. **rita** opens a Repair in North Hall. The questions come from three places: *Contact number* is asked of every case, *Building* of every case in Buildings, and *Fault* only of repairs.
2. The routing rule on Repair sends North Hall cases to the North team, so **nate** sees it under Team Cases, unclaimed; wendy doesn't see it at all. Its first task, *Check the details*, is in nate's tasks.
3. nate claims it, confirms the details, chooses who fixes it and attaches a photo. Each task is one step of the Repair workflow: the blocks *Triage*, *Fix it* and *Tell them*. The last one emails rita, and the case closes.
4. The case page shows the next task and its due date, with tabs for tasks, notes, documents and history. rita sees her case, the notes shared with her, and nothing the team kept to itself.
5. **maria** adds a case type in Case Kit, puts task blocks in order and adds routing rules. The next case of that type follows the new workflow; cases already open keep the one they started with.

## Case briefing

As **nate**, open the North Hall repair and choose **Summarize case**. With AI off, the page points to Notes and Documents. To enable the [demo provider](EVALUATE.md#optional-ai-suggestions), use fictional cases and files.

The button appears for the case team and case administrators. The CM_Briefing integration gets the title, status, priority, current task, category and type answers, the latest 50 visible notes (up to 2,000 characters each) and the latest 20 visible attachments. Global fields such as Contact number are omitted. Notes and files can still contain personal information. Check the [service and supported formats](AI.md) before sending them.

Compare the result with the originals. **Dismiss summary** clears it from the screen. No note, decision or task change is made. Opening a case alone sends nothing.

## How it's built

| Part | Objects |
|---|---|
| Setup | `CM Category`, `CM Case Type`, `CM Field`, `CM Block` (task block), `CM Step` (a task in a block), `CM Placement` (a block's place in a type's workflow), `CM Routing Rule` |
| Cases | `CM Case`, `CM Value` (one answer), `CM Task` (one task, copied from the workflow when the case opened), `CM Note` (notes and documents), `CM Event` (history) |
| Opening | `CM New Case` shows the form and calls `CM Create Case`, which numbers the case, saves its answers, picks the team with `CM_route`, copies its tasks with `CM_plan`, and starts `CM Run Case` |
| Running | `CM Run Case` takes the next task, works out its due date with `CM_dueOn`, and calls the process for its kind: `CM Task Confirm`, `CM Task Decision`, `CM Task Upload`, `CM Task Open Case`, `CM Task Email`, `CM Task Go Back` or `CM Task Go Forward`. When nothing is left it closes the case |
| Email | `CM Case From Email`, started by a mailbox from the admin console |
| Public requests | `CM Case From Portal`, started from the `CM_PublicRequest` form on the **CM Public Requests** portal |
| Case actions | `CM Rate Case`, `CM Claim Case`, `CM Change Case` (owner or priority), `CM Add Note`, `CM Cancel Case`, offered on the case page to the people allowed |
| Setup actions | `CM Save Category`, `CM Save Case Type`, `CM Save Field`, `CM Save Task Block`, each checking again who is asking before it saves |

**Who sees what.** Groups under `CM Everyone`: `CM Administrators`, `CM Managers` (one group per set of categories, such as `CM Facilities`), `CM Workers` (one group per team) and `CM Requesters`. Record-level security on cases and everything belonging to them lets workers see their teams' cases and the ones they own, requesters the ones they opened or that are for them, and only shared notes. Managers set up only categories their group owns, and only administrators change fields every case shares. Being a manager doesn't open any case. The accounts in `CM Email Intake` and `CM Public Requests` see only the cases they opened, because the case's workflow runs as the account that opened it.

**Service levels.** A step can allow a number of days. The task is due that many days after it starts, counting only working days of the business calendar (Admin console > Business calendar: weekdays, hours and holidays) when the case type says so. Overdue tasks show in red in the workspace and on the case, and at the due time the team is emailed.

**Tasks that depend on a decision or an answer.** A step can say *Only when*, such as `Choose who fixes it = A contractor` or `Building <> North Hall`. The name is an earlier decision, or else a question asked when the case was opened; `=` and `<>` compare its value, ignoring case. Join conditions with `and`, or give alternatives with `or` (`and` is checked first): `Building = North Hall and Fault = Leak or Priority = High`. So a value can't contain the words *and* or *or*, and a part without `=` or `<>` never holds. When the case gets there, the step runs only if the condition holds; otherwise it's marked Skipped and the case moves on. A task block in a case type's workflow can have its own *Only when* too, which applies to every task in it. In the sample, *Get a contractor quote* runs only when a contractor does the repair.

**Ratings.** When a case closes, the person it was for can choose **Rate this case** on it, once, from 1 to 5 with a comment. The Overview shows the average over the last 90 days.

**Cases from email.** `CM Case From Email` opens a case for each email a mailbox receives. In the admin console, under **Incoming mail**, add the mailbox with that process and an account in the group `CM Email Intake` (an ordinary user, nothing else). Write a case type's prefix in brackets in the subject, such as `[ROOM] Projector for Friday`, to choose the type; otherwise it's the type whose prefix is in the constant `CM_EMAIL_PREFIX` (`REP` in the sample). Set the trusted mail server ID as described in [Incoming mail](OPERATIONS.md#start-a-process-from-incoming-mail). Only when the gateway reports a DMARC pass for the From domain does a matching user get the case in My Requests. Otherwise the mailbox account keeps the case. The email's text and attachments become notes. The check covers the domain. Verify the individual before acting on sensitive requests.

**What the requester sees.** The person a case is for sees its status, tasks, shared notes and the history meant for them. The team's notes, documents attached to tasks, decisions, skipped steps and the reasons for a change of owner stay with the team.

**Cancelling** marks the case's waiting tasks Cancelled. A task that was already open can still be submitted, but nothing is saved from it. Claim, Change and Cancel work from the case as it is when they're submitted, so a form left open can't reopen a finished case or take one someone else has claimed.

**Going forward.** In Case Kit, open *Task Blocks*, choose *Go forward* as the task kind and pick the block to jump to. For example, a step in *Triage* can jump to *Tell them* when `Needs repair = No`. The case skips every remaining task before the first task of that later block. Each gets a completion time, a reason and an internal history entry. The destination's own *Only when* still applies. Blocks are reusable, so the process checks the destination against the tasks planned for this case. If the destination is the current block or has no later tasks in the plan, the step records *No jump* and work continues in order.

**Going back.** A *Go back* step names a block of the case's workflow. When the case reaches it, and its *Only when* holds, a fresh copy of that block's tasks comes next: for example, a failed inspection sends the repair round again (`Did it pass = Failed`). Decisions in the copy replace the earlier ones for later conditions. A step goes back at most three times. Every step of the block runs again, including emails and linked cases.

**Linked cases.** An *Open case* step opens a case of another type in the manager's own categories. A chain of linked cases stops at three: a fourth step is marked as not opened, so types that open each other can't go on for ever.

**Routing rules** compare one answer with a value (is, is not, contains, is more than, is less than). They're records Case Kit edits, worked out by the rule `CM_route`, rather than a decision object, so managers change them without Workbench.

On another Papillon server, run `papillon deploy import examples/case-management.zip`, then optionally `examples/case-management.sql` once against the same database for the sample setup. The SQL looks groups up by name. Import creates the tables' constraints (Papillon exports keep the [constraint declarations](COMPATIBILITY.md#deliberate-differences); don't assume Appian applies them). To rebuild the package, run `CASES_OUT=target/new-cases.zip tests/all.sh quick` with an unused output path.

**Public requests.** The **CM Public Requests** portal has one page, *Ask for help*, where anyone with its address asks for a case without an account: name, email address, what they need, a subject, the case type's own questions, details and optional attachments. Only case types marked *Offered on the public request form* (on the case type, next to *Open for new cases*) are offered; the sample offers Repair. `CM Case From Portal` checks the type again before opening the case, and keeps only answers to that type's questions, since a form's choices are only what a visitor was shown. The case's requester is the portal's account, which sees no cases: the visitor's name and address are in its description, and the team answers by email.

Visitors can send up to five files (PDF, PNG or JPEG, up to 10 MB each). **Send request** files them in **CM Public Uploads** before starting the process. The process checks each document against that folder, ignores any others and moves the accepted files to a private folder for this request. The team sees them on the case as notes, just like email attachments. The visitor gets a thank you and no link to the case or files.

To turn it on, an administrator creates a basic user, adds it to **CM Public Requests** and nothing else, then opens the portal in Workbench, chooses that user as its service account, enables uploads and publishes it. The group has Editor rights on **CM Public Uploads** alone. The folder creation and move steps run as the model designer. Consider hCaptcha on the portal (see OPERATIONS.md), since anyone can send requests.

## Application plan

Build one example application in `examples/`, packaged like Equipment Requests. Use ordinary Papillon record types, interfaces, groups, a decision, process models and sites. Managers change the way cases run by editing records, not by editing process models. Export to Appian remains untested.

## 1. People and screens

**Case managers — Dashboard.** Case Kit opens on a dashboard of the case types the manager looks after: open, unclaimed and overdue cases, cases closed in the last 90 days, the average days to close and rating for each type, and how many open cases each person holds. Managers can read the cases of their own categories (not their notes, tasks or answers), so they can follow up.

**Case workers — Workspace.** Overview counts open, unclaimed and overdue cases, the average rating, and charts open cases by kind and average days to close, all over the cases the person can see. My Cases lists cases I own. Team Cases also shows unclaimed work and cases owned by teammates. Both lists show number, title, status, priority, owner and next deadline. A worker can claim an unowned case or open **New Case**, choose a type and fill in the fields that apply.

The case page puts the next task beside the case details. **Tasks** shows assignments, deadlines and outcomes. **Notes** and **Documents** distinguish internal material from items shared with the requester. **History** shows who opened, routed, claimed or closed the case and when each task finished.

**Case managers — Case Kit.** Managers create categories and manage only categories their group owns. Within a category they define types, fields and reusable task blocks. For each type they arrange blocks in order, set deadlines and routing rules, preview the intake form and publish. Only application administrators change fields shared by every category.

**Requesters — My Cases.** Signed-in requesters see cases they opened, check status and add notes or files. Opening a case for someone else records that person separately; it does not automatically grant them access.

Use group membership and record security, not hidden buttons. Workers handle their teams’ cases but cannot change setup. Manager rights alone do not grant access to case contents. Apply the same restrictions to related records and downloads. No role above needs Workbench.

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

**Run case.** One process walks the blocks and steps in order. Each step calls one reusable process: confirm work, record a decision, collect a document, open a linked child case or send an email. Save the outcome before advancing. A decision records the choice, and later tasks can depend on it (see below). Claiming sets the owner and status to In progress. **Change owner or priority** gives the case to someone else on its team, or back to the team: tasks that start afterwards go to the new owner, while an open task stays with whoever has it (they can reassign it from the task). After the last successful step, set Closed and record the time.

**Watch deadlines.** Calculate due time when a task starts. Use the business calendar for types counting working days. A timer checks whether the task is still open, flags it overdue in Workspace and notifies the escalation group once if configured.

**Receive email.** Map the shared address to a type, use the subject as title, retain the sender and message in a note, link attachments and call Open case. Route missing required details to a worker for intake before starting the workflow. A sender address alone grants no access.

**Platform work when needed:** record events for History, document access checks before sharing files, a business calendar for deadlines and incoming mail to start processes. Anonymous intake and AI assistance are separate decisions, outside this plan.
