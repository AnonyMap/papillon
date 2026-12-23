# Following Appian developer training in Papillon

Many people learn low-code development through Appian's Associate, Senior and Lead developer learning paths. This guide is for someone working through those courses who wants to do the exercises in Papillon instead. It goes topic by topic, says where each thing is in Papillon, and calls out every place where the steps differ.

Papillon is an independent project, not affiliated with or endorsed by Appian Corporation; Appian is its [trademark](../README.md#license). This guide doesn't reproduce their course material: it describes the kind of task each module asks for, in our own words. Keep the course open beside it.

For a continuous hands-on project, [build Wheel Desk with Kestrel Cycleworks](COURSE-LABS.md). The starter includes 200 bicycles, 400 visits, three lookup tables and three crew accounts. Use the local server for those labs. The labs show both labels, so you can keep the default product names.

## Before you start

1. **Optional: turn on industry names.** By default Papillon uses its own names for a few branded features (Workbench for the designer, Artificer for the AI application planner). An administrator can switch to the names the courses use: **Admin console → Settings → `ui.terminology` → `industry`**. [TERMS.md](TERMS.md) lists every pair. This guide uses the industry names.
2. **Get a Papillon to work in.** The [quick start](../README.md#quick-start) runs one on your machine, or open the [browser sample](https://anonymap.github.io/papillon/) for a quick look (it resets when you close the tab).
3. **Set up users.** The courses have you create a few people in different roles. Do it in **Admin console → Users → New user**.
4. **Know the four differences you'll meet most:**
   - **No data sync.** Record types read PostgreSQL directly, so there is nothing to sync and no sync settings. Course steps about turning sync on, sync schedules or sync limits don't apply.
   - **Visibility is an expression.** Site pages, record views and record actions decide who sees them with an expression, such as `a!isUserMemberOfGroup(loggedInUser(), cons!WD_SUPERVISORS)`, rather than a group picker.
   - **Email waits for a mail server.** Send email nodes work, but messages stay in **Admin console → Email** until an administrator sets `smtp.host`. That's handy for checking what a course exercise sends.
   - **PostgreSQL, not MySQL or MariaDB.** SQL a course gives you may need small changes: use `serial` or `generated always as identity` instead of `AUTO_INCREMENT`, and backticks around names become double quotes. `varchar(n)` and `NOW()` work unchanged; `text` is fine where length doesn't matter.

## Associate developer

| Topic | In Papillon | Status |
|---|---|---|
| Users and groups | Admin console → Users → New user. As an administrator choose Designer → New → Group, select a parent if needed, add users and groups under **Person or group**, then choose **Create** | To change membership later use **Admin console → Groups → Add** or remove a member. Direct memberships added here stay in this environment. |
| Group types | Designer → New → Group Type (administrators), then the type and attribute values on each group's page; `getgroupattribute()` | Supported |
| Application with a prefix, generated groups and folders | Designer → New Application, keep "Generate groups and folders" | Supported |
| Folders and their security | New → Rule Folder / Process Model Folder / Knowledge Center / Folder; Security… on each | Supported. Folders pass their roles down, and Deny wins |
| Constants, including group and list constants | New → Constant, with the type and "List" | Supported |
| Expression rules with rule inputs and test cases | New → Expression Rule; Test Cases → New Test Case; Run All Tests | Supported. Also runs [in a pipeline](OPERATIONS.md#run-test-cases-in-a-pipeline) |
| Record type on an existing table | New → Record Type → Use an existing table | Administrators, plus designers when [records.designers-use-existing-tables](ARCHITECTURE.md#existing-database-tables) is enabled. No sync step |
| Record type with a new table | New → Record Type, then add fields in Data Model | Supported |
| Lookup (choice list) fields that make a related record type | Record type → Data Model → New field → Choice list (new record type) → enter one choice per line → Add | Supported |
| Enter a record | Record type → Data Preview → Add row | Supported |
| Sample data in data preview | Record type → Data Preview → Generate sample data → choose a count → Generate | Supported |
| Relationships (one to many, many to one, one to one) | Record type → Data Model → New relationship | Supported. Many to many uses a joining record type, as in Appian ([DATA.md](DATA.md#many-to-many)) |
| Record events | Record type → Record Events → Track record events | Supported |
| Record list columns | Record type → List → Design mode → Add column or select a column label. Use Expression mode to edit the grid directly | Supported |
| User filters | Record type → User Filters → New user filter | Supported |
| Add a filter with a relationship | Record type → Data Model → New relationship → Many of these to one of those → Add a user filter | Supported |
| Summary view | Record type → Views → Generate summary view. Set Record header background color on the same page | Supported |
| Generated Create, Update and Delete actions | Record type → Record Actions → Generate record actions → choose actions → Generate | Create asks for a key when the database supplies none. Update refuses stale edits. Delete defaults to application and system administrators. |
| Record list and related actions, and their security | Record type → Record Actions; "Who sees it" | Supported, with an expression for who sees it |
| Sites and pages: record lists, actions, interfaces, reports | New → Site, Add Page | Supported |
| Querying record data with filters, paging and aggregation | `a!queryRecordType` in a rule, with the query editor | Supported |
| Interfaces: rule inputs, local variables, layouts, buttons, validation, show when | New → Interface, design or expression mode | Supported |
| Dropdowns filled from a record type | Select the dropdown → Data → Choose a record type → Choice label and Choice value → Apply | The first 5,000 rows appear in sort order. Above 11 choices, search filters the loaded labels in the browser by default. Existing selections still appear if accessible. |
| Interface test scenarios | Test → Save Test Scenario | Supported |
| Start forms that make process variables | Process properties → Start form → Choose an interface | Supported |
| Gateways, Write Records, Send email, script tasks, end events | Process modeler palette | Supported |
| Swim lanes and user input tasks assigned to groups | Edit swim lanes; task Assignment | Supported |
| Timers, escalations and exception flows | Task → Time limits; Timer event | Supported |
| Scheduled process starts | Start node → Timer → Start on a schedule | Once or recurring, with a run account, time zone and optional business calendar. [Schedule a process](OPERATIONS.md#schedule-a-process) |
| Process model alerts | Process Properties → Alerts | Home notification and email for step and scheduled start failures. Admin console → Settings → `process.alerts` sets the default |
| Activity chaining | Flow → Enable activity chaining | Supported |
| Versions, drafts and debugging | Save & Publish, Versions…, File → Start Process for Debugging | Supported |
| Fixing a stopped process | Monitor → Process Activity → Repair or Admin console → Processes → Repair | Edit variables, resume, skip or restart a step as a model or system administrator. [Practice exercise](TUTORIAL.md#optional-exercise--schedule-and-repair-a-process) |
| Grids and charts on record data | Grid and chart components on a record type, with groupings and measures | Supported |
| Task report of a person's open tasks | New → Constant → Process Report → My Tasks, then interface Patterns → Task Report | Supported with [column and constant assumptions](COMPATIBILITY.md#my-tasks-and-the-task-report-pattern) |
| Export and import the application | Application → Export, Import Package | Supported |

## Senior developer

| Topic | In Papillon | Status |
|---|---|---|
| Admin console: users, groups, settings, branding, sign-in, plug-ins | Admin console | Supported |
| Health and risk review | Admin console → [Checkup or Health Check](OPERATIONS.md#checkup-health-check), or `papillon health --json` | Supported with Papillon thresholds |
| Process insights / analytics | Designer → Monitor → Process HQ (Workbench → Monitor → Observatory) | [Analyze a date range](OPERATIONS.md#process-insights), rank steps, inspect paths and repeats, drill into runs and download CSV. Older histories have fewer measurements. |
| Watching processes, errors and memory | Designer → Monitor; Admin console → Processes; metrics | Supported. Memory is PostgreSQL storage here, not heap |
| Archiving and deleting finished processes | Process Properties → Clean-up | Archive or delete after a chosen number of days. Read summaries under Monitor → Archived Processes. [Retention](OPERATIONS.md#automatic-clean-up) |
| Data modelling: many-to-many, views, triggers, stored procedures | Record types and relationships; SQL scripts in the package for views, triggers and procedures | Supported, including record types on a view. See [DATA.md](DATA.md) |
| Record-level security | Record type → Security → Record-Level Security | Supported |
| Field-level security | Record type → Security → Field-Level Security ([Hide fields](DATA.md#hide-fields-from-some-people)) | Supported for database-backed record types |
| Connected systems: basic, API key, OAuth client credentials and authorization code | New → Connected System | Supported |
| Integrations: test, inputs, outputs, errors | New → Integration, Test Request | Supported |
| Web APIs and their security | New → Web API, with API keys | Set Requests per minute per API or inherit the [cluster default](OPERATIONS.md#web-api-rate-limits). Excess calls return 429 with Retry-After. |
| Documents: upload, generate, convert | Document functions and plug-in stand-ins (Word, Excel, PDF) | Supported for the common cases |
| Plug-ins | Admin console → Plug-ins; component plug-ins | Supported for the bundled stand-ins and component plug-ins |
| Encrypted Text | Choose Encrypted Text for rule inputs, process variables and task inputs. Bind an `a!encryptedTextField` to the value. | [Native server only](COMPATIBILITY.md#encrypted-text). Compare with `=`. Text conversion and record writes are masked. |
| Interface performance | Interface editor → [Performance](ARCHITECTURE.md#interface-performance) | Component, rule and query timings for the last preview render |
| Load testing | `tools/load.py --scenario` ([Load testing](OPERATIONS.md#load-testing)) | Supported: script the screens a user goes through, then run them with many users |
| Running rule tests in a pipeline | [papillon test](OPERATIONS.md#run-test-cases-in-a-pipeline) or POST application tests | JSON and JUnit XML for rules and decisions |

## Lead developer

The [lead path](COURSE-LABS.md#lead-path) continues on two local servers after S6. Use the Kestrel starter on both and the Wheel Desk record types on the source. The hosted browser sample has no shell or second environment.

| Topic | In Papillon | Status |
|---|---|---|
| Compare and deploy between environments | Designer → Deploy, `papillon deploy`, deployment API | [L1](COURSE-LABS.md#l1-promote-a-custom-threshold) checks the same calculator on two servers. Inspection checks the package. Use [comparison](OPERATIONS.md#compare-and-promote) to compare object versions. |
| Import customization files | Import with a properties file | [L1](COURSE-LABS.md#l1-promote-a-custom-threshold) overrides a constant by UUID for one environment. |
| Deployment APIs (inspect, deploy, status) | `/suite/deployment-management/v1…v3` | [L1](COURSE-LABS.md#l1-promote-a-custom-threshold) uses curl and v2. Poll each returned UUID separately. |
| Deployment approvals | `deploy.review`, then Admin console → Deployments → Approve or Reject | [L2](COURSE-LABS.md#l2-require-a-second-administrator) requires another administrator. [Review](OPERATIONS.md#review-deployments-before-they-run) applies to API submissions. Interactive imports bypass it. |
| High availability and scaling | Interchangeable nodes, [Kubernetes](KUBERNETES.md) and [Ansible](ANSIBLE.md) | [L6](COURSE-LABS.md#l6-measure-load-and-gate-a-build) measures a local workload. Failover and hosted Appian Cloud controls are outside this exercise. |
| High-volume data design | PostgreSQL indexes, partitions and views | [L3](COURSE-LABS.md#l3-time-a-visit-list) uses SQL to seed 200,000 visits and [check an index](DATA.md#indexes-and-large-tables). Performance measures the preview query. PostgreSQL supplies the plan. |
| Security review of an application | Object security, record and field rules, [authorization](AUTHORIZATION.md), Design changes | [L4](COURSE-LABS.md#l4-review-access) checks actual accounts and exports. Guidance covers object grants. It cannot infer a row or field policy. |
| Governance and naming checks | Monitor → Health Dashboard → Design Guidance | [L5](COURSE-LABS.md#l5-clear-the-guidance-report) configures a prefix, addresses naming, descriptions, unused objects and missing rule tests. The report covers the selected application. |
| Load testing and pipeline checks | `tools/load.py --scenario`, `papillon test --junit` | [L6](COURSE-LABS.md#l6-measure-load-and-gate-a-build) drives HTTP sessions and checks the test count and writes JUnit XML. Tests stay local to the environment. |

## When something doesn't match

If a step can't be done as the course describes and this guide doesn't mention it, please [open an issue](https://github.com/AnonyMap/papillon/issues) with the course, module and step. Those reports decide what we build next.
