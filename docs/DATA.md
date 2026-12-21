# Data modelling

Record types in Papillon read and write PostgreSQL tables in the `appdata` schema directly. There is no copy of the data to keep in step, so what you see in a record list is what's in the table at that moment. This page covers the patterns that come up as an application grows: many-to-many relationships, views, indexes and large tables.

## Add a choice list

Open a saved record type in its application. In **Data Model → New field**, enter a display name such as Priority. Choose **Choice list (new record type)** and review the lookup name. Enter up to 200 distinct choices, one per line. For example, enter High and Low.

**Add** saves all the changes together. With the name `priority` on a table called `ticket`, this creates the `ticket_priority` table, a record type with an integer key and a title, and two rows. The new `priorityId` field on Ticket stores the key. The `priority` relationship and list filter use the related record. Existing tickets start with no priority. A name or table conflict cancels the whole operation. Like other application data, these rows live in the database. Plan to load the choices in each environment.

For an existing lookup, choose **Data Model → New relationship → Many of these to one of those**. Match the key fields, check **Add a user filter** and save. The filter uses the first ordinary text field on the related type, falling back to the matched field. To choose another field, open the filter under **User Filters**.

## Enter data in Data Preview

These controls write to the live table. Use a development database for samples. Save your model first. Designers need edit access to the record type. Expression sources are read-only.

- **Add row** shows editable fields, marks required columns and offers choices for related keys. Leave optional fields blank to use database defaults. For more than 50 related rows, search by label or page through 50 choices at a time, including past row 5,000. Saving rechecks the selected key with your current permissions. Load the referenced tables first.
- **Generate sample data** adds 1 to 100 rows. The generator uses existing visible related values, your username and an accessible group when available. Document fields stay empty. If the table already contains rows, even hidden ones, choose **Append rows** to confirm or **Cancel** to leave it unchanged.
- Both operations insert through the record writer, recalculate custom fields and log the operation. Enable **Record Events** to see individual creations. A validation error, database constraint or row security rejection rolls back the whole request. Saved rows persist independently of designer undo.

## Design record list columns

Open **List → Design mode**. Select a label to edit that column or choose **Add column**. Select a field on this record or a related record. **Link to record** opens the current list row. Choose a sort field or **No sorting**, set width and alignment, then use the arrows to reorder columns. The trash button removes a column. Keep at least one. Under **Initial sort**, choose a sortable column and direction. Save the record type and open its list to try the links, sorting and filters.

For a second relationship, open **More related fields** and choose a path such as **case › customer**. Choose **case › customer › Region** under **Field** or **Sort by**. Each selection loads another level, up to six relationships.

For a calculated value choose **Custom expression** under **Field**. Enter one expression, for example `upper(fv!row['recordType!Ticket.fields.title'])`. The grid evaluates it for each row. Choose a separate field to sort on if needed. The calculation adds no database column.

**Expression mode** edits the same `a!gridField` text. Design mode works with named arguments and individual `a!gridColumn` calls. Use Expression mode for dynamically generated columns. Related fields and filter values follow the reader’s permissions on the related type.

## Download a grid

Set `showExportButton: true` on a read-only grid for CSV and Excel. For manual paging, use a local variable such as `local!page: a!pagingInfo(1, 25)`, pass it to the query with `fetchTotalCount: true`, and set `pagingSaveInto: local!page` and `pageSize: 25`. The download starts at row one and leaves the screen on its current page. It cannot run custom saves to fetch another page. Reopen an upgraded task before downloading its grid.

## Generate forms and a summary

Open a saved record type from its application. Set up the relationships first.

1. In **Record Actions**, choose **Generate record actions**, select Create, Update or Delete and choose **Generate**. Each selection publishes a process model with its own start form. Create appears above the record list. Open one row to update it or confirm deletion. Cancel ends the process without writing.
2. In **Views**, choose **Generate summary view**. The Summary shows the record fields and a grid for each one-to-many relationship. Enter a hex value such as `#384659` in **Record header background color** and save. Clear it to use the default.
3. Review the new objects in the application's Rules & Constants and Process Models folders. Check **Who sees it** and process security before sharing. The application’s Administrators and Users groups can create and update by default. Delete is limited to application and system administrators. Without configured groups, object permissions control Create and Update and only system administrators see Delete.
4. Edit the generated interfaces and models as needed. They are snapshots. Generation refuses existing names, actions and populated summaries and rolls back the whole request on a conflict.

Create asks for the primary key when the database has no default or identity generator. Enter a unique key. Update keeps the key fixed. If another writer changes a visible stored field while you edit, reopen the form and apply your changes again. Cancel still discards your edits.

Generated Update compares the row’s visible base fields with their opening values. Related records and custom fields such as `now()` are excluded. Papillon checks at submission and locks the row again at Write Records, even after a task or timer. A conflict pauses the process at that step and preserves the newer row. Cancel the stale process and reopen the action to apply the changes again.

Write forms mark required columns and show many-to-one references as dropdowns. The first non-key text field supplies the label when available. The matching target field supplies the value. To change them, select the dropdown in the interface editor and open **Data**. Choose a record type, the label and the value. Radio buttons, checkboxes and multiple dropdowns also support record data.

```
a!dropdownField(
  label: "Department",
  data: 'recordType!HR Department',
  choiceLabel: 'recordType!HR Department.fields.name',
  choiceValue: 'recordType!HR Department.fields.id',
  value: ri!departmentId,
  saveInto: ri!departmentId
)
```

Use `a!recordData(recordType: …, filters: …)` in **Data** to narrow the choices. The query runs with the reader's access. The list offers the first 5,000 rows in the data’s sort order. Search filters only the labels already loaded in the browser. The default `searchDisplay: "AUTO"` shows search for 12 or more choices. Use `"ON"` or `"OFF"` to show or hide it. Saved choices outside the list are looked up separately with the same filters and permissions. Choose a unique, non-null value field.

## Hide fields from some people

In a record type's **Record-Level Security** page, **Field-Level Security** lists the fields. Choose groups for a field, such as Salary for `HR Managers`, and only members of those groups and system administrators see it. For everyone else, the field is left out of record lists, record views, `a!queryRecordType`, related records, user filters, exports and record history. For them, a filter condition on the field matches every row and a sort by it is ignored, so a hidden value can't be found by searching for it, and lists with user filters or saved sorts on it still open. Grouping or measuring by it fails. When they save a record, Write Records leaves the field as it is. When a record type hides any field from someone, all of its custom record fields are hidden from them too, because a custom field can be worked out from any part of the record. The column stays hidden through every other record type, data type or data store entity over the same table, and in related records written along with a parent.

- Only people with administrator rights on the record type change field security.
- The identifier and fields that join a relationship are always shown, so links keep working.
- Record-level security rules can still filter on their own record type's hidden fields, but not on another type's.
- On a record type with field security, only people with administrator rights on it can change its fields, relationships or data source, or restore an older version.
- A custom field on another record type that runs a rule querying this one is worked out with the access of whoever saved that record. Hide such fields with field security on that record type too.
- A process runs as the person who started it, so a process started by someone outside the groups can't read or change the field either. Use a process that runs as its designer for steps that must.
- Record types backed by an expression rule can't hide fields.
- Papillon keeps the settings in a `papillon-field-security` processing instruction in the record type's XML. Appian packages don't carry them.

## Relationships

In a record type's **Data Model**, **New relationship** joins it to another record type:

- **Many to one**: this record holds the other's key, such as a request's `departmentid`. Use it for lookups.
- **One to many**: the other record holds this one's key, such as a vehicle's maintenance visits.
- **One to one**: as many to one, for a record that extends another.

Choose **Kind** to update the suggested fields. If the related fields fail to load, choose **Retry** in the dialog. **Add** becomes available when both fields are selected.

Queries follow relationships with `recordType!Request.relationships.department.fields.name`, and `a!queryRecordType` can filter, sort and group by fields across them.

### Many to many

Papillon, like Appian, models a many-to-many relationship with a joining record type. For employees who work on several projects:

1. Make **Employee** and **Project** as usual.
2. Make **Assignment** with `employeeid`, `projectid`, and anything about the pairing itself, such as `role` or `since`.
3. On **Assignment**, add two **Many to one** relationships: `employee` and `project`.
4. On **Employee** and on **Project**, add a **One to many** relationship to **Assignment**: `assignments`.

An employee's projects are then `recordType!Employee.relationships.assignments.relationships.project.fields.name`. To add someone to a project, write an Assignment record.

Add a unique index so the same pair can't be written twice (see [Database scripts](#change-the-database-with-a-package)):

```sql
create unique index assignment_pair on appdata.assignment (employeeid, projectid);
```

## Record types on a view

Administrators can base a record type on a view as well as a table: in **New → Record Type**, the list of existing tables includes views. A view has no primary key, so it needs a column named `id` that is unique for each row. Use a view to:

- join or summarise tables for a report, such as totals per month;
- show part of a table, such as only open cases;
- present data from another schema your administrator has made available.

PostgreSQL can write through a simple view (one table, no grouping). Writes to any other view fail, so leave Create and Update actions off record types on such views, or put the write in a stored procedure.

## Indexes and large tables

PostgreSQL finds rows quickly when the columns you filter, sort or join on are indexed. A table's primary key is indexed already. Add indexes for:

- **relationship keys**, such as `departmentid` on Request: every related list and every relationship filter uses them;
- **fields in default filters and sorts** of record lists and grids, such as `status` and `createdon`;
- **fields in user filters** people use often.

```sql
create index request_department on appdata.request (departmentid);
create index request_open on appdata.request (createdon desc) where status <> 'Closed';
```

To find slow queries, turn on PostgreSQL's `pg_stat_statements` and look at the queries with the highest total time, or set `log_min_duration_statement` to log any query slower than, say, 500 ms. `explain analyze` on a logged query shows whether it used an index. Papillon's **Monitor → Response Times** shows which rules and screens are slow, which tells you where to look.

For tables that grow without end, such as logs and events:

- Keep record lists paged (grids are, by default) and give them a default filter, such as the last 90 days.
- Aggregate with `a!queryRecordType` groupings and measures rather than fetching rows and counting in an expression.
- Consider partitioning by month with PostgreSQL's declarative partitioning; record types work on a partitioned table as on any other.
- Archive old rows to another table with a scheduled process or a database job.

## Change the database with a package

Create tables, views, indexes, triggers and stored procedures with SQL files in the package's `databaseScripts/` folder. They run once, in order, when the package is deployed, so every environment gets the same database. [OPERATIONS.md](OPERATIONS.md#database-scripts-in-deployments) has the rules. Call a stored procedure from an expression or process with `a!executeStoredProcedureForQuery` and its relatives ([COMPATIBILITY.md](COMPATIBILITY.md#stored-procedures)).
