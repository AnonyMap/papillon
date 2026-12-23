# How Papillon works

```
crates/expr      the expression language: reading, running, readable and stored forms
crates/package   ZIP packages and object XML, changed in place
crates/process   process models and the engine that advances them
crates/server    HTTP, database, records, security, command line
crates/pglite    stands in for the PostgreSQL client in the browser sample
web/             the browser side: plain JavaScript modules, no build step
```

The first three know nothing about databases or HTTP. They call back through small traits (`Host` in `expr` and `process`), which is how tests run them alone.

## Expressions

Source becomes tokens, then a tree, and the tree is walked directly. There are two forms of the text. Stored code refers to objects by UUID (`#"_a-0000..."`), so renaming never breaks it. People see names (`rule!EQ_statusColor`). `refs.rs` converts between them.

A saved value can't be a plain value, because `saveInto: ri!cost` must remember *where* `ri!cost` lives. So each variable carries its target, and a rule's input points back to whatever the caller passed.

## A screen

1. The server evaluates the interface into a tree of components and sends it as JSON. Code never reaches the browser.
2. You type. The browser queues events and sends the component's ID, the new value and the last screen revision it received. Under the screen row lock, the server rejects stale revisions with HTTP 409 before running any saves. A missing revision counts as zero.
3. The server checks that this component exists on this screen, isn't disabled, and offered this choice. Then it runs the save and evaluates everything again.
4. The browser redraws what changed.

The server never trusts the browser about what is allowed. A screen's variables are kept in PostgreSQL between steps, so the next click can go to another node.

Upload and signature fields accept only documents uploaded by the signed-in user or already present in that field's server-side value.

Uploaded documents are readable by their uploader and administrators. A typed document reference also grants access through a readable record, a process the reader started, or inputs of an open task assigned to the reader. Package documents use object permissions instead.

Papillon Workbench (Designer) lists file versions separately from object XML history. Uploading a file with the same extension keeps its ID and locks the document until the previous bytes are archived. Packages carry only the current file. Importing changed bytes creates a local version even when the XML matches. For standalone uploads only the uploader and administrators can use the versions API. Access through a record or process grants the current file only.

Lock document and Unlock document take a Document input. The uploader or an administrator can lock an upload. Package documents require a designer with edit access. Locks belong to the running user and persist after the process ends. The owner with continued access or an administrator can unlock. While locked, even the owner must unlock before replacing or deleting the file. Reads, moves and property edits continue.

Integration hooks require saveInto. A failed integration response runs onError, including a rejected address, an OAuth token failure or a multipart encoding failure. A bad expression or database failure aborts the save. An integration used as the value in a!save runs in save mode too.

When a button validates, the server checks the current group's editable plug-in fields for missing or nonempty setValidations reports. A browser can falsify a report. Put mandatory business rules in the component's server-evaluated validations expression. Runtime folder searches inherit read access from a visible parent, up to 64 levels. Document reads and writes keep their own checks.

Saved grid filters belong to the signed-in account. The browser imports the old local entry the first time it opens each grid and removes it only after the server has the same choices. Each write locks the account row, checks the previous presets and applies the account quota. Applying a preset still goes through the usual grid event and choice checks.

Grid downloads use a private copy of the screen in one repeatable-read transaction. A cached local value can predate a change in row or field permissions. Download evaluations use a separate dependency hash for query initializers, including queries in referenced rules. They can reuse the fresh result across pages. Paging changes only the private start index. Downloads never invoke save expressions. A task download also checks current assignment and the screen’s model version.

## A process

Running processes are rows with tokens marking where they are. Advancing one takes a row lock, runs steps until everything is waiting, then commits. Each step has a savepoint, so a failing step undoes only its own work and the process stops there until someone retries it. Waiting for a time means adding a job for an engine node.

On a node’s General tab, Run as defaults to whoever advances the process (the initiator after a timer). Choose Whoever designed this process model to use the current permissions of the account that saved this model version, including when retrying or evaluating outputs after a wait. On import that is the importing account. Review designer-run steps before deploying with a privileged account. A missing or inactive designer blocks execution. The process initiator, task assignment, form user and submitter stay unchanged. Subprocess and Start Process steps ignore the choice: the process they start runs as whoever moved this one on, so editing the other model never borrows this designer's rights. The choice travels as papillonRunAsDesigner in package XML.

A process pins the custom data types referenced by its model, subprocess models, rules, forms, integration expressions, entity constants, record relationship paths and typed inputs (including values inside maps and lists). This includes the fields of nested types. The walk follows static references and skips cycles. It cannot anticipate a target selected dynamically after a wait. Task forms, named and positional type constructors and data store operations reuse those definitions after a wait or retry. A deleted type reloads from version history. An upgrade pins today's versions, since the new model version was saved against them. New processes, including subprocesses, take a fresh snapshot. Existing installations pin running instances at migration. Keep physical database columns compatible while old instances run. Data store mappings, rules and permissions remain current.

Scheduled starts use `proc/schedule.rs`. The object save transaction reconciles schedules by model and start node. Unchanged schedules retain their jobs, including the absence of a job for a consumed one-time start. The worker uses the connection holding the job lock for the process, audit and next occurrence. Error alerts in `proc/alerts.rs` use a flag on the failing token so even a dismissed notification stays dismissed across retries. Repairs in `proc/repair.rs` lock the synchronous tree and compare the process row revision before applying typed edits and running the selected step.

Opening a task doesn't reserve it. A shared task can be accepted to make it private. A sole assignee or an administrator can reassign it to an active user, or return it to everyone it was first given to. The step’s Assignment tab says **who can get the task from its owner**: anyone, only the people and groups it was first given to, nobody except all of them again, or nobody at all. This also applies to administrators. Accept and automatic escalations still work, and an escalation’s people become the new original ones. This uses the running process version and Papillon XML extensions (`papillonDisableReassignment` and `papillonHandoff`). Nodes from before 22 December 2026 allow only a return to the group for all but the first choice. Older models allow reassignment. An escalation replaces that assignment. Changing the assignment reopens the form without unsent edits. When two assignees submit separate screens, only the first successful submission records the owner and advances the process. The other gets HTTP 409.

Set group attributes takes Group and an Attributes map such as `a!map(Manager: touser("lee"), Active: true)`. Use the names from the group type. Omitted attributes stay unchanged, and null or empty text clears a value. The model publisher and the running account must both be administrators. The step saves a new group version. Later process steps can read it with getgroupattribute().

Send email checks each Attachments document with the running account's download permissions. The outbox keeps a copy of those bytes until successful delivery, including while mail is held, for at most 30 days. Mail not sent by then is marked failed. ReplyTo accepts addresses, users and groups. Line breaks in addresses stop the step.

On engine nodes a separate worker in `mailbox.rs` claims a due IMAP mailbox for a minute. It releases the database connection before network I/O. Each delivery advances the UID, saves documents and starts the process in one transaction. A new claim or configuration change increments the revision, so an old worker cannot commit another delivery.

For a timer event, **Setup → Until** takes a date expression such as `rule!NextReview()`. A date means midnight UTC. Invalid dates pause the process. Conditions and timers still race, and a relative timer keeps its original deadline across polls.

In **Start and repeat**, choose once for each item and provide a list variable or an expression such as `a!groupMembers(cons!Reviewers)`. Assign the task by expression to `tp!instanceItem` (a Papillon extension). The item and one-based `tp!instanceIndex` are available on the form. Each task has its own escalation and the last completion advances the process. Select **Run one instance at a time** to queue the remaining items in their original order. Each arrival gets a separate batch.

Double-click a connection to enable activity chaining. From a standalone start or task screen, Papillon opens the next private task assigned to the submitter along a single chained path of at most 50 connections through unattended steps and XOR or OR gateways. Every connection taken must be marked, including the selected gateway exit. Shared tasks, forks, repeated activities and longer paths end automatic navigation. Processing continues normally and tasks remain available in the task list. Sites and action dialogs can show the next task in place.

Monitor → Process Activity shows Stuck when a wait-for-all step has received some inputs and a missing one has no remaining route. It checks the running model version, including AND and complex gateways. All future decisions and exceptions are treated as possible, so a condition that will never be true can still hide a dead end. The diagnostic does not change execution or prevent repair.

Task and timer exceptions use the earliest deadline. An ordinary timer wins a tie with an exception. The winning exception interrupts the batch, cancels its outstanding tasks and skips queued items. A late job for a closed task has no effect.

Synchronous subprocesses return named outputs on completion, including after a wait. Workbench checks synchronous output names at save time. If the child later loses a variable, the parent logs a warning and maps null. To serialize cancellation with completion, the server locks the synchronous tree in process ID order before locking tasks. Asynchronous children return no values. Cancelling a process closes its active synchronous descendants and their tasks. Pending timers, messages and escalations are removed, or ignored by workers already holding them. Independently started processes continue.

## Records

For a read-only list, choose an expression rule as the Data source in New Record Type. Give readers access to both objects. Papillon reads the rule UUID from the expression source URN. Define fields matching the returned rows, including a unique key. The default fields are id (Integer) and title (Text).

The rule runs as the reader. Declare Any Type inputs named pagingInfo, filters, searchText and identifier as needed. Apply the filters and search before sorting and paging. Field references in filters and sorts arrive as field names. A record view supplies the identifier and an equality filter on the key. Return a data subset with data and totalCount (the filtered count before paging). For example, after selecting the matching rows, return `todatasubset(local!rows, ri!pagingInfo)`. If fetchTotalCount is false, a rule may return -1 for an unknown count. A mismatched key or oversized page fails. Prefer explicit user filter choices for large lists. Field choices require a complete page of up to 10,000 rows.

Enforce visibility inside the rule. Readers subject to additional row restrictions are refused. Writes, history, relationships, aggregation, calculated fields, nested rule sources and batchNumber synchronization are unsupported.

A database record type maps to a table in the `appdata` schema. Queries are built with parameters, and identifiers come only from the record type's definition. Related records load one relationship at a time. Custom grids with `showExportButton: true` send only the screen and component IDs and the file format. The server checks ownership and evaluates the grid again as the viewer. Both CSV and Excel exports replay all pages of the record list in one database snapshot using the saved search, filters, sort and visible columns. Text starting with a spreadsheet formula marker gets a leading apostrophe.

When writing rows, leave the integer key empty for PostgreSQL to generate it. An update leaves the sequence alone so it cannot reuse a key another transaction just reserved. An explicit key ahead of the sequence takes a table writer lock and advances the sequence after the write.

In Workbench, Record Events enables a history table per record type. The setting travels in a Papillon XML processing instruction. Write Records and Delete Records (including steps run by actions) log the acting user, time and operation in the same transaction. The record view pages through 100 events at a time for that key after checking row access. In an interface, both event history list components accept optional Papillon arguments `operations` (Created or Updated), `actors` (users or usernames) and `changedFields` (one or more source field names or field references). An event must match each supplied filter and any one value within it. Creation counts initial values as changes. Removed or remapped fields never match. Filters apply before paging and use the operation name even when its display label changes. Use `pagingInfo` for a one-based start and 1–100 entries. Load more events continues from the configured start and page size. A page request checks the screen revision and current permissions without applying saves. Each eventData source pages independently in batches of 100. The default is newest first. Sort by `at`, `actor` or `operation` with up to three sort descriptors. Ties use newest event sequence first. For example, `changedFields: "status", pagingInfo: a!pagingInfo(1, 10, a!sortInfo("at", true))` shows the first ten status changes. Disabling tracking keeps existing history. Record and data store entity writes and deletes log once for each enabled type backed by the table. Direct SQL is outside this history.

For a comment field in `a!eventData`, `replies.rs` identifies a discussion by event record type, key, comment field and event time, so the replies stay when the comment is edited, as in Appian. A reply to a text that has changed since is refused until the reader sees the new one. A reply request reruns the named component and page under the current reader’s permissions. Only a matching visible comment that allows replies can receive one. The reply and Home alerts commit together. The server checks each recipient’s current access to the event row and field again when reading alerts.

Imported Write Records nodes can also capture events as related records. After writing the parents, `PHost::capture_events` resolves the configured relationship and field UUIDs. `host/events.rs` pairs event inputs by position for each parent. Each event goes through the normal insert checks with the saved parent key, inside the same node savepoint. Only the parents appear in `RecordsUpdated`.

On a tracked update, the writer locks the previous row before saving. History stores old and new values for mapped source fields, excluding keys and calculated fields. Reads check the current row rules and match each field by column and field ID. Papillon grants field access through the record type. A narrower type on the same table has its own history. Keep sensitive fields out of types whose readers should never see their previous values. Old events from before this feature have no field changes.

In Workbench, **Record Events** lets you replace the Created and Updated labels for a type, including earlier entries. The labels travel in the package. Deleting a record ends its visible history, even if the key is later reused.

For data store entity reports, SQL applies filters and aggregation before paging. With batchSize -1 the native server streams the ordered rows or groups from one query. The expression still holds the entire decoded result in memory. Prefer queryAggregation when the report only needs totals.

For a data store entity, use dotted fields in filters, sort descriptors and selected columns. For example, use `a!queryFilter(field: "garage.site.bays", operator: ">", value: 9)`. A path can traverse lists inside a stored embedded value. A filter matches if any item passes. An empty list contributes no match. Each filter is independent. The count and identifiers still describe parent rows. Ascending order uses the first child in ascending order (null first), descending the first in descending order (null last). Empty lists sort as null. Selection preserves list order and flattens repeated levels. For example, `a!queryColumn("garage.sites.city", "places")` returns a list under `places`. Without an alias the final field name is used. A `type!` constructor rejects a list in a single-valued field. Entity selections and aggregations require distinct output names, ignoring case and including implicit field names. Papillon checks each field against the data type, then compares the leaf using its declared type before counting and paging. A missing parent gives a null leaf.

Schema 7 adds text columns for top-level lists on published entities. Existing rows start with null in new columns. COUNT, DISTINCT_COUNT, SUM, AVG, MIN and MAX work through list paths. Grouping on a list expands its items, keeping a null row at each empty level. Measures on that same list see every item. For an independent list, a lateral subquery numbers items within each parent by the full set of list grouping keys. Only the first row for each key contributes that parent's separate list to the group. SQL combines the per-parent totals and counts before computing an average. DISTINCT_COUNT checks distinct values across the whole group. Two grouping lists or different expansions of a shared list are ambiguous and rejected.

Entity writes store lists and embedded values as JSON in the existing text column. Schema 6 converts legacy display strings such as `[site=[city=Old, bays=20]]` in published entity tables. Back up before upgrading. [`papillon check-embedded`](OPERATIONS.md#preview-schema-6) streams candidates through the same reader in a read-only snapshot. It flags boundaries after text or blank values and checks rejected strings for either separator. The migration reads up to 100 candidate values at a time and updates each batch in one statement within the schema transaction. After commit, `server.log` and the `papillon migrate` command report converted and skipped counts per affected column. Only text starting with `[` counts as a candidate. The old format had no escaping. Blank values become null, comma-space separates fields, and semicolon-space separates list items. Check text containing those separators against the source. Unrecognized fields, malformed values and lossy casts leave the original text intact. Nested filters treat those rows as missing until re-saved from structured data. This does not infer joins to other tables.

## The same design on every node

Objects are cached in memory. Every save takes a revision number, and each request asks for anything newer, so a change made on one node is seen by the next request on any other.

## In Workbench

Design Guidance points to the call site in the saved expression. A grid column evaluates its value and background color for each row. A query in either argument can multiply database work by the page size. Move the query outside the grid or select the related fields with the grid data. The server follows calls back from querying rules to their callers, including recursive chains. A query inside a loop in a cell gets one warning for both sources of repetition.

Monitor checks saved rules and interfaces for unused inputs and local variables. A save target counts as a use. A nested declaration hides the outer name from that point on, while its initializer can still read the outer value. Quoted text and comments do not count.

The interface editor works directly on the source text. Every component the server draws carries its position in the source, so clicking one finds its code, and changing a property replaces just that argument (`web/source.js`). Comments and layout survive.

Place the caret in an a!queryRecordType or a!queryEntity call and choose Query. Choose a record type or a visible Data Store Entity constant. Checked fields select columns, or group rows when you add measures. Leave them clear for a single total. Preview runs the expression. Update replaces just the call and keeps whether it returns the full result or .data.

The editor reads named arguments in any order, literal first-page paging, a single sort and simple filters. Keep using the expression editor for comments inside the query, dynamic paging, nested logic, custom grouping aliases or other unsupported arguments.

When another editor saves first, Workbench compares your inputs with the saved version you opened and the latest version under the object writer lock. It merges independent properties and edits to stable list items. Two changes to the same expression conflict, even on separate lines, since such a merge can parse and still be wrong. A merged save reloads the editor; if you kept editing while it saved, copy those edits and reload before saving again. Overlapping edits, missing history, security changes and ambiguous list changes require a reload. Copy unsaved changes before reloading. Every successful save creates a version.

Decision tables live inside an expression. Workbench keeps the identifiers of rows and columns when moving or renaming them. For structural changes the writer matches cells by row and column, then patches the imported calls and the corresponding XML declarations. New cells get identifiers above the highest imported identifier in their group. Deleting a member also deletes its settings.

Gateway rules have no stable identifier. The process modeler tracks each condition through moves and undo. On save it sends its position in the published rule list, or null for a new condition, in `ruleSources`. Drafts keep these positions until publication. The XML writer moves the imported rule with the condition and edits the expression and destination inside it. Older clients omit the positions, so the writer matches unchanged rules first.

Other editors send the server what changed, and it edits the stored XML (`crates/package/src/edit.rs`). Testing sends unsaved changes too. The server applies them, runs the object, then undoes any database change. Requests to other systems can't be undone, so only people who can edit an integration can test it.

For data types, data stores and portals, the package editor validates the request with the creation serializer. It takes new members from that XML and patches existing members in their original XML before moving them into the requested order. Entities use UUIDs. Workbench sends `originalName` for a field and `originalUrl` for a page, with null for a new row. These hints travel with the row through undo and reorder. They stay out of exports. Clients that omit the hints match on the submitted name or address, so they should supply the old value on rename. Portal parameters match by name.

| File in `web/` | Holds |
|---|---|
| `terms.js` | [Product names](TERMS.md) shared with the server, selected at startup by `/suite/api/boot` |
| `plan.js`, `plan-diff.js` | Artificer drafts and revision review. Server-side `studio/plan.rs` projects the visible application design, validates additions and creates them with `studio/generate.rs` in one transaction. |
| `studio.js` | The frame around every page and editor, and shared dialogs |
| `views.js` | Applications, Explore, Build, Packages, Deploy, Monitor and application settings |
| `designer.js`, `components.js` | Interface editor, and the components and settings it offers |
| `modeler.js` | Process modeler |
| `objects.js` | Editors for every other object |
| `run.js`, `render.js` | Sites, records and tasks as people see them |
| `expr.js`, `docs.js` | Expression editor, and its help text |

### Security changes

When a Designer save or version restore changes an object's roles or a record type's row or field rules, **Admin console → Design changes** shows a `security-change` entry. The actor, object, resulting version and changed categories are recorded in the same transaction as the edit. The detail omits principals and expressions. A restore checks the version it compared against before writing. Unchanged settings and failed saves add no entry.

A package import that changes those settings on an existing object adds the same entry, marked as a package import. This comparison covers the object's own settings. Review group membership, parent access and other record types on the same table separately. See [the access review lab](COURSE-LABS.md#l4-review-access).

## The sample in a browser

The sample on GitHub Pages has no server behind it. `tools/build_site.sh` compiles `crates/server` to WebAssembly, and `site/worker.js` runs it in a worker beside PGlite, which is PostgreSQL compiled the same way.

- `crates/pglite` has the same functions as the `postgres` crate, but passes protocol messages to the page instead of a socket. There is one connection, so a transaction inside another becomes a savepoint.
- Files that need a network, threads or a command line (`web.rs`, `net.rs`, `cli.rs`) are left out, and `browser.rs` takes their place. Everything else is the same code.
- `site/page.js` answers the page's requests from the worker. `site/sw.js` does the same for pictures and downloads, and makes addresses under `/suite/` work without a server.
- Every tab shares one worker. Changes are saved to the browser's storage before a request is answered. The worker runs the server’s cleanup on its first work tick and every five minutes while active. After a suspended tab resumes, overdue cleanup runs on the next tick.

`tools/publish_site.sh` builds it and puts it on the `gh-pages` branch. `tools/screenshots.py` takes the pictures in `docs/images` from it.

## Landing pages

Start with Header Content Layout in Workbench. The header and footer span the page. Set contentsWidth and contentsPadding for the body and isHeaderFixed to pin the header. Use a billboard with a barOverlay, columnOverlay or fullOverlay. On forms and wizards set titleBar to a!headerTemplateFull(title: "Welcome").

Use a!headerTemplateImage with a web or document image on a form or wizard. Web Content displays external HTTPS pages in a sandboxed frame, including on public portals. The embedded site receives requests from each visitor. Only use trusted sources. Scripts can run, but forms, popups and access to the parent page are blocked. Some sites refuse embedding. News Entry Link opens a post under the signed-in reader’s permissions. Portal visitors see only its label.

Columns stack on phones by default. Side by side items stay in a row. Set stackWhen to "NEVER" or list each page width, for example {"PHONE", "TABLET_PORTRAIT"}. The ranges end at 480, 768, 1024 (TABLET_LANDSCAPE), 1280 (DESKTOP_NARROW) and 1680 (DESKTOP) pixels. Larger pages are DESKTOP_WIDE.

## News

Choose a feed on News to write a post. On a record, expand News and choose a feed to post with that record attached. For the RecordTags input on a process step use a!toRecordIdentifier(recordType, identifier) with one key or a list of keys. The feed, entry viewers and every tagged record must all be readable to see a post, comment or notification. Mention an active @username in a post or comment to leave one dismissible Home notification per thread. This does not send email.

## Existing database tables

Administrators can choose Use an existing table in New Record Type. To give all designers that option, enable `records.designers-use-existing-tables` in Admin console settings (default false). This grants access to the rows of any supported appdata table or view outside the reserved `pp_` prefix. A new mapping has its own security, even if another record type restricts those rows. Enable it only for trusted designers. Disabling it stops new imports and leaves existing mappings in place. Look for `record.import-table` in the audit log for the creator, record type UUID and source. Check the column preview and the new object's security. It reads and writes the original rows. Creation leaves the table unchanged. Subsequent schema edits in Workbench can add columns as usual.

Use lowercase names with letters, digits and underscores and a single primary key column. Supported PostgreSQL types include integers, numeric and floating point (Papillon Decimal), text and character strings, boolean, date, time and timestamp without time zone. Generated expressions, composite keys and unsupported types are refused.

## Chart details

On a scatter chart, referenceLines accepts a list of a!chartReferenceLine values. Each visible threshold uses the Y scale and can have a label, color and style. Explicit axis limits clip thresholds outside the plot. An organisation chart shows active direct reports by default. Set showTotalCounts to true to include indirect reports. Each person counts once per supervisor.

## Common Ground

Run `python3 tools/build_grants.py` from the repository root with an empty environment, PAPILLON_URL and an administrator's PAPILLON_API_KEY. The builder creates the interfaces, decision, records, groups and models in Workbench and exports the ZIP. The demo loads historical data separately and sets the portal account and CSS profiles with `tools/open_grants.py`.

GF_Welcome uses an EXTRA_LARGE heading in a billboard. It scales with the viewport. GF_Desk uses the icon on a!kpiField. On column, bar, line, area and pie charts, colorScheme accepts a!colorSchemeCustom(colors: {"#ED9069", "#24735E"}). Explicit series colors take precedence. The palette repeats when there are more series than colors.

GF_ReviewDraft and CM_Briefing are AI Abilities. An integration in saveInto can supply onSuccess and onError. The expression evaluator runs the selected saves in the caller’s scope with fv!result and fv!error. Integration parameters with those names still take precedence. Suggestions use temporary screen state like any unsent edit. Only the grant form’s Reviewer notes input maps to the process, and only on submission.

## Northline

Run `python3 tools/build_transit.py` against an empty Workbench with the same settings as Common Ground. The NL_Board interface reads NL Line records and keeps the route selection and filter in the visitor’s screen. The demo loads `examples/northline.sql` and calls `python3 tools/open_grants.py rail` to publish the portal with the bulletin account. The browser sample creates the same account and data on first import.

## Night Orchard and Tideworks

Run `python3 tools/build_orchard.py` and `python3 tools/build_tideworks.py` against an empty Workbench with the Common Ground builder settings. Night Orchard embeds `examples/orchard.png` in a rule for a!webImage. The renderer accepts base64 PNG, JPEG, WebP and GIF data URLs for images. After import, the demo publishes the portal as stargazer (NO Visitors). Tideworks loads `examples/tideworks.sql` after importing its record type. Ira belongs to TW Operators.

## Pressroom

Run `python3 tools/build_pressroom.py` against an empty Workbench with the same settings as Common Ground. PR_Board uses a column per stage and one local list of stage numbers indexed by job. Each status button updates a single list entry. Moving a card leaves the other jobs in order. The demo and browser sample publish the portal at `/suite/portal/press` under the printer account. The board stores no shared job data.

### Interface performance

Select **Performance** in the interface editor's right pane. The editor requests a refresh of the current preview and then times each new render until you return to **Configuration**. Indentation shows nested calls. Times in milliseconds include children, so adding all rows double counts work. Repeated calls appear separately. A grid's time includes cell evaluation. Grid column entries time column construction. The trace covers the first 2,000 component, rule and query calls in the preview evaluation context. Database work inside a host query contributes to that query's time. Separate evaluation contexts, browser layout, network time, input saves and event validation are outside the trace.

The evaluator allocates the trace and starts timing only for opted-in designer previews. Only names, nesting and elapsed times go into the trace. It travels with the render response and stays out of saved screen state.
