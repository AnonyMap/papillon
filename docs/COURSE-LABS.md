# Build Wheel Desk with Kestrel Cycleworks

You run a bicycle fleet. Dispatchers need to find a bike, mechanics need its service history, and supervisors review repairs costing **150 credits or more**. Build a site for those people, then promote it to a second training environment.

These are independent exercises for the [developer paths](COURSES.md). All names, tables, records and examples are fictional. No course download, cloud account, AI service or outgoing mail is required.

**Check your progress in labs 1–10.** As a system administrator, open **Workbench (Designer) → Kestrel Cycleworks → Explore → Check my lab progress**. The same button appears on **Wheel Desk → Explore**. From the administrator shell, run `papillon starter check` for all ten labs or `papillon starter check --lab 4` for one. On the demo below, use `podman exec wheel-lab-a papillon starter check --all`.

The report looks for **Wheel Desk**, falling back to a single application with prefix **WD**. Use the object names in this guide. A fresh starter should show ten missing labs. The check reads saved work in this environment without running expressions, sending mail or changing data. Keep doing the hands-on tests. Check lab 10 on the **target** after import and repeat lab 2 there for all ten to show **Done**. The source cannot see the target’s deployment history.

## Prepare a training environment

Use a disposable PostgreSQL environment with local sign-in and no SMTP host. Allow pop-ups for the site, because Workbench (Designer) opens editors in new tabs. The hosted browser sample has no administrator shell. If you already run a configured, migrated Papillon, use its node account and `PAPILLON_HOME` and run **one command**.

```sh
papillon starter install
```

For a fresh [local demo](../README.md#quick-start), run these from the checkout instead. Pick an unused demo name and port. Substitute `docker` for `podman` if that is your engine.

```sh
DEMO_NAME=wheel-lab PAPILLON_IMAGE=localhost/wheel-lab PORT=8091 ./demo.sh
podman exec wheel-lab-a papillon starter install
```

Open [the demo](http://localhost:8091/suite/) as **admin** with `papillon-demo`. On an existing training system, use its own system administrator. The install command needs the same database access as `papillon user add`. It embeds [the reference ZIP](../examples/kestrel.zip) and [the SQL](../examples/kestrel.sql). Installing only the ZIP omits the accounts, memberships and fleet. Run once per database. A conflict rolls the install back. A second install will not reset a student's work. For another attempt use a fresh database.

`papillon starter install` prints a one-time password for each of the three crew accounts. Keep them private, and do the same for the second install in lab 10. Sign in to each account in a separate browser profile and change its password when prompted. Lost one? Use **Admin console → Users → Reset password** on that user's row.

| Account | Group | Job in this lab |
|---|---|---|
| `kc_iona` | KC Dispatchers | Find a cycle and send an estimate |
| `kc_teo` | KC Mechanics | Inspect the visit history |
| `kc_val` | KC Supervisors | Take a review task and see restricted costs |

On Home open **Kestrel Workshop**. Change the estimate from 125 to 150 and tab out. **Bench approval** should change to **Supervisor review**. This calculator saves no repairs. Open the **Kestrel Cycleworks** application as admin to inspect its rule and interface later. Build your work in a separate application.

**Names in both modes.** Throughout the guide **Workbench (Designer)** means the default tab followed by the industry label. **Checkup (Health Check)** and **Artificer (Composer)** follow the same convention. An administrator can change **Admin console → Settings → ui.terminology → Change**, select `industry` or `papillon`, save and reload. See [the complete name table](TERMS.md).

## Associate path

Build the application in labs 1–6. Labs 7–10 turn it into a working site and move it to another environment. Then [operate and test it](#senior-path).

### 1. Create the application

As the administrator choose **Home → Workbench (Designer) → New Application**. To see the application planner, click **Describe it** and check the **Artificer (Composer)** heading. Close it without drafting a plan and choose **New Application** again. Name it **Wheel Desk**, check the prefix **WD**, keep **Generate groups and folders to secure and organize objects** checked and choose **Create**. Review **WD Administrators**, **WD Users**, **WD Rules & Constants** and **WD Process Models**, then choose **Done → Build**.

Keep Build open. For each new object replace the entire suggested name, choose **Create** and, if **Review Object Security** opens, check the WD groups and choose **Save**. Editors open in new tabs. Groups stay in Build. Use an administrator for this lab to create the groups. Designers can generate folders and, when an administrator enables [records.designers-use-existing-tables](ARCHITECTURE.md#existing-database-tables), import existing tables. The setting defaults to false.

Try **Build → New → Group**. Name it **WD Pilot** and leave **Parent group** empty. Under **Person or group**, search for `kc_iona` and select **Iona Finch**. Search again and select **KC Mechanics**. Add **KC Supervisors**, then remove it with **×**. Choose **Create**. In **Admin console → Groups** verify that WD Pilot contains only `kc_iona` and KC Mechanics. This practice group grants no access to Wheel Desk. Its membership stays on this system.

### 2. Give the crews access

In **Build** find **WD Rules & Constants**, **WD Process Models** and **WD Knowledge Center**. The first two are the **Save In** choices you will use for forms and processes. In a second tab open **Admin console → Groups**. On the **WD Users** row choose **Add**, type **KC Dispatchers** under **Person or group** and click the match. Repeat for **KC Mechanics** and **KC Supervisors**. Check all three chips on **WD Users**. Leave **WD Administrators** alone.

The outer group grants runtime access. The inner groups still distinguish jobs. Membership is local to each environment. The reference app and your application can share groups without sharing design permissions.

### 3. Make five record types from existing tables

In **Workbench (Designer) → Wheel Desk → Build → New → Record Type** keep **Data source → Database table**. Choose the table in **Use an existing table**. Wait for the column list and check that `id` says **Primary**. Create and save security. Open **Data Preview** and check the total beneath the grid. Repeat in this order, leaving **WD Cycle** open last.

| Name | Use an existing table | Records in all | What to look for |
|---|---|---:|---|
| WD State | `kc_state` | 4 | Ready, On loan, In workshop, Retired |
| WD Style | `kc_style` | 5 | Courier through Trail |
| WD Hub | `kc_hub` | 3 | Juniper Quay, Bell Foundry, Copper Hollow |
| WD Visit | `kc_visit` | 400 | Cycle key, service date, work and credits |
| WD Cycle | `kc_cycle` | 200 | Wing-001 through Wing-200, acquired in 2024–25 |

Papillon reads PostgreSQL directly. Skip sync and sample generation. The preview shows at most 50 rows. If only `id` and `title` appear on the cycle, check that you selected the existing table instead of defining fields manually.

### 4. Join cycles to labels and visits

In **WD Cycle → Data Model → New relationship** select **Related record type**, wait for the fields, then set **Kind** and **Name**. Check both columns even if Workbench (Designer) guessed them. Choose **Add** for each row. On the state row, check **Add a user filter** before clicking Add.

| Related record type | Kind | Name | Field here | Matches their field |
|---|---|---|---|---|
| WD State | Many of these to one of those | state | state_id | id |
| WD Style | Many of these to one of those | style | style_id | id |
| WD Hub | Many of these to one of those | hub | hub_id | id |
| WD Visit | One of these to many of those | visits | id | cycle_id |

**Save** and reload. Check the four rows under **Data Model** and **state** under **User Filters**. A database foreign key does not create the navigation path in the editor. The collection runs from the parent key to the child's foreign key.

### 5. Generate the actions and summary

Open **Record Actions → Generate record actions**. Read the access notice and **Cancel** once. No actions should appear. Open it again, keep **Create**, **Update** and **Delete**, and choose **Generate**. Then **Views → Generate summary view**. Look for **WD_Cycle_Summary**. Reload and check that all three actions remain.

The generator uses saved relationships for dropdowns and the visit grid. It creates separate forms and process models. Delete is limited to application and system administrators. PostgreSQL protects bikes that have visits. Use only a new test bike for deletion in lab 8.

### 6. Build the estimate form

Return to **Build → New → Interface**, name it **WD_Estimate**, keep **Save In → WD Rules & Constants**, and create it. Choose **Simple form → Expression mode**. Under **Rule Inputs** click **+** (Add rule input). Add `cycleId` of type **Integer**, then `amount` of type **Integer**. Replace the entire expression with this one.

```text
a!formLayout(
  label: "Request a repair",
  contents: {
    a!dropdownField(label: "Bicycle", placeholder: "Choose a cycle",
      data: 'recordType!WD Cycle',
      choiceLabel: 'recordType!WD Cycle.fields.title',
      choiceValue: 'recordType!WD Cycle.fields.id',
      value: ri!cycleId, saveInto: ri!cycleId, required: true),
    a!integerField(label: "Credits", value: ri!amount,
      saveInto: ri!amount, required: true,
      validations: if(ri!amount < 1, "Enter a positive estimate", {}))
  },
  buttons: a!buttonLayout(primaryButtons: a!buttonWidget(
    label: "Send estimate", style: "SOLID", submit: true))
)
```

**Save** and reload. Check that **Bicycle** includes **Wing-200**. The dropdown displays titles and saves integer keys. The preview does not start a process. Papillon uses the input names to wire the next lab.

### 7. Route an estimate through a process

1. In **Build → New → Process Model** create **WD Repair** in **WD Process Models**. In **Review Object Security**, check the **Initiator** row. If empty, click **Add**, search for **WD Users** and select it. Do the same for **Admin owner** with **WD Administrators**. Save. Open **Process Properties → Start form → Choose an interface…**. Find **WD_Estimate** and click it. Check **Variables** for `cycleId` and `amount`, then **Done**.
2. Select **Start** and click **Send email** in the palette. Select **Start** again and click **XOR gateway**. The main line should now read Start → XOR gateway → Send email → End. Double-click **Send email → Data**. Enter the expressions below including quotes and choose **Done**.

   | Input | Expression |
   |---|---|
   | To | `"bench@example.invalid"` |
   | Subject | `"Work cleared for cycle " & pv!cycleId` |
   | BodyHTML | `"Estimate in credits: " & pv!amount` |

3. Select the gateway and click **User input task**. This adds a second route. Move the task below the main line if needed. Drag from the small circle at the task's right edge onto **Send email**. Both paths should now reach the same email. Double-click the task. On **General** name it **Review quote**. In **Assignment**, remove `pp!initiator`, choose **Add person or group…** and select **KC Supervisors**. In **Form** paste this expression and click **Done**.

```text
a!formLayout(
  label: "Review estimate",
  contents: a!richTextDisplayField(
    value: "Cycle " & pv!cycleId & " needs " & pv!amount & " credits."),
  buttons: a!buttonLayout(primaryButtons: a!buttonWidget(
    label: "Clear work", submit: true, style: "SOLID"))
)
```

4. Double-click the gateway. In **Decision → Add condition**, enter `pv!amount >= 150`, choose **Review quote** under **Go to** and **Send email** under **Otherwise go to**. Choose **Done → Validate → Save & Publish**. This model demonstrates approval only. It sends a notice and leaves the fleet unchanged.
5. Test through the site in lab 8. **File → Start Process for Debugging** skips the start form and runs real steps. With no SMTP host, inspect messages in **Admin console → Email**. Leave delivery off throughout the labs.

### 8. Put the list and action on a site

In **Build → New → Site** create **WD Workshop** with web address `wd-workshop`. Choose **Add Page**, set **Type**, **Title** and **Content** in that order and click **Add** for each page.

| Type | Title | Content |
|---|---|---|
| Record List | Fleet | WD Cycle |
| Action | Estimate | WD Repair |

**Save** and open **Home → WD Workshop**. A site is the runtime entry point. Page visibility alone does not grant object access.

- As **kc_teo** click the linked **4** in the visits column beside **Wing-004**. Count four visits. **Wing-005** has none. Try the state filter, then clear it.
- As **kc_iona** open **Estimate**, choose **Wing-001**, enter **149** and **Send estimate**. Check the email queue as admin. Repeat with **150**. This time sign in as **kc_val**, open **Review quote** on Home and choose **Clear work**. Check for the second notice.
- As admin use **Create Cycle**, choose **Ready**, **Courier** and **Juniper Quay**, and **Cancel**. Reopen it and submit **Wing-Lab** with those choices, acquisition date **2025-12-15** and cost **500**. Reload **Fleet**, search for **Wing-Lab** and press Enter. Open its linked ID, choose **Update Cycle**, change notes and **Submit**. Reload to check persistence. Use **Delete Cycle** on **Wing-Lab** only and confirm with **Delete**. Check the total is back to 200 before charting.

### 9. Count acquisitions by year

Create **WD_Acquisitions** under **Build → New → Interface → Simple form → Expression mode**. No inputs are needed. Use the following expression.

```text
a!localVariables(
  local!years: a!queryRecordType(
    recordType: 'recordType!WD Cycle',
    fields: a!aggregationFields(
      groupings: a!grouping(field: 'recordType!WD Cycle.fields.acquired',
        interval: "YEAR", alias: "yr"),
      measures: a!measure(field: 'recordType!WD Cycle.fields.id',
        function: "COUNT", alias: "bikes")),
    pagingInfo: a!pagingInfo(1, 24, a!sortInfo("yr", true))
  ).data,
  a!columnChartField(
    label: "Cycles acquired",
    categories: a!forEach(items: local!years, expression: tostring(fv!item.yr)),
    series: a!chartSeries(label: "Cycles",
      data: a!forEach(items: local!years, expression: fv!item.bikes))
  )
)
```

Check **2024 → 102** and **2025 → 98**. Change `"YEAR"` to `"MONTH"` to see 24 buckets, then restore the yearly view and save. Reopen **WD Workshop → Add Page**. Choose **Interface**, title **Acquisitions**, content **WD_Acquisitions**, then **Add → Save**. This report runs an aggregate query on live rows. The site's **Report** choice is for a separate report object.

### 10. Deploy to a second environment

1. In **Workbench (Designer) → Wheel Desk → Explore** choose **Export application**. Run `mkdir -p lab-out` from the repository root and save the intact ZIP as `lab-out/wheel.zip`. This directory is ignored by Git and survives `cargo clean`. Export the whole application to include generated forms, processes and groups.
2. Prepare a separate training target with the **same starter**. For example, in the checkout run the following. Use a separate browser profile for the target because localhost ports share cookies.

```sh
DEMO_NAME=wheel-test PAPILLON_IMAGE=localhost/wheel-test PORT=8092 ./demo.sh
podman exec wheel-test-a papillon starter install
```

3. Sign in as the target administrator at [port 8092](http://localhost:8092/suite/). Choose **Workbench (Designer) → Deploy → Import Package**. Select `lab-out/wheel.zip` under **Package**, click **Inspect**, resolve missing dependencies or errors and click **Import**. Check **Deploy → View Details** for failed objects. An import can succeed for some objects and fail for others.
4. On the target repeat lab 2. Verify that **WD Pilot** and **WD Users** arrive empty before adding the three crews to WD Users. Leave WD Pilot empty on the target. Test the Fleet total and the 150-credit route with the **target** users. Packages transfer design objects. The starter supplies the database constraints, rows and accounts independently. A test run in the source stays there. Interchange with a live Appian system is unverified.

## Senior path

Continue in the original Wheel Desk environment. Keep the second one for the final review.

### S1. Give a supervisor a task report

1. From **Workbench (Designer) → Wheel Desk → Build → New → Constant** name it **WD_MY_TASKS**, select **Type → Process Report → Choose… → My Tasks** and create it in **WD Rules & Constants**.
2. Create interface **WD_Queue**. Choose **Simple form → Expression mode**, replace everything with `{}`, switch to **Design mode → Patterns → Task Report**, then return to **Expression mode**. Change `report: "My Tasks"` to `report: cons!WD_MY_TASKS`. Save. The pattern works on its own, and this edit practices a reusable reference.
3. Add an **Interface** page named **Queue** to **WD Workshop** targeting **WD_Queue**. Save. Send a fresh 150-credit estimate as Iona and leave it open. As Val check **Queue → All open**, open the task from Home and choose **Accept task**. Reload Queue and choose **Accepted**. After **Clear work**, refresh and check that the row disappears. This report follows the signed-in person's assignments. The administrator's preview can be empty. See [column assumptions](COMPATIBILITY.md#my-tasks-and-the-task-report-pattern).

### S2. Repair a stopped process without repeating a side effect

1. Create a separate **Process Model** called **WD Drill**. Keep it administrator-only. Select Start, insert **XOR gateway** and leave the existing route to End. Choose **Edit variables → Add variable**, name it `amount`, type **Integer**, with **Can be given when the process starts** checked. Click **Add → Done**.
2. In **Decision → Add condition** set `pv!amount > 0` to go to **End**. Set **Otherwise go to** to **Nowhere. The process stops with an error**. Keep that warning for this exercise. **Save & Publish → File → Start Process for Debugging**, enter `0` for `amount` and click **Start**. Expect a stopped instance with no matching path.
3. Choose **Workbench (Designer) → Monitor → Process Activity**. On the WD Drill row click **Repair**, change `amount` to 7 and **Cancel**. Reopen and confirm the old value. Enter 7 again, select **Action → Resume → Apply**. Check **Completed**. This repairs one running instance. Edit and republish the model to give future runs a default. Resuming steps that call external services can repeat work.

### S3. Read the health report

Open **Admin console → Checkup (Health Check)**. Choose **Refresh**, inspect a finding's count, affected objects and suggested action, and **Download JSON**. If there are no findings, keep the clean snapshot. Compare **Workbench (Designer) → Monitor → Health Dashboard → Design Guidance** for object-specific advice such as missing descriptions. Find **WD_Estimate** under **Descriptions**. Open its editor and choose **Object settings → Properties…**. Enter a description, save and refresh Monitor. The recommendation should disappear. [Papillon's thresholds](OPERATIONS.md#checkup-health-check) are its own. The process storage figures refer to PostgreSQL.

### S4. Restrict acquisition costs

As admin open **WD Cycle → Security** and scroll below **Record-Level Security** to **Field-Level Security**. In the `cost` row choose **Only these groups… → KC Supervisors** and **Save**. As Teo reload **Fleet**, check cycle 4 and **Export CSV**. The default grid and CSV can still show the cost heading. The value should be blank for Teo. As Val check that 712 remains visible for the same bike. System administrators can still see it.

The rule applies to this record type. Identifiers and join fields remain visible. Check any other path to the same data separately. The generated form requires a cost on create. Because later creates through the generated form need a cost, before repeating the CRUD exercises remove **KC Supervisors** from the cost row and save to restore visibility. See [field security limits](DATA.md#hide-fields-from-some-people).

### S5. Save boundary tests

Create **New → Expression Rule → WD_NeedsReview**. Add **Rule Inputs → + → amount → Integer → Add**, enter `ri!amount >= 150` and save. Set the test value to `149`, choose **Test Rule** and expect **No** (false). At 150 the result is **Yes** (true). Open **Test Cases → New Test Case**. For each case set its name, input and **Passes when → The output equals…**. Enter the expression in **Check** and save.

| Name | amount | Check |
|---|---:|---|
| Below limit | 149 | `false()` |
| At limit | 150 | `true()` |
| Above limit | 151 | `true()` |

Choose **Run All Tests**. Temporarily change the rule to `ri!amount > 150` and rerun. Only **At limit** should fail. Restore `>=`, save and run again. In **WD Repair** replace the gateway condition with `rule!WD_NeedsReview(amount: pv!amount)`, publish and repeat the two site submissions. The [pipeline test runner](OPERATIONS.md#run-test-cases-in-a-pipeline) executes saved cases. A passing rule cannot verify the gateway wiring.

### S6. Review a deployment

Export the revised application again as `lab-out/wheel.zip`. Inspect the ZIP on the target as in lab 10, then close the dialog without importing. **The review queue covers deployment API requests.** An administrator's interactive import bypasses it.

1. On the target use **Admin console → Users → New user** to create a second training administrator for review. Sign in separately and change its temporary password. Under **Settings → deploy.review → Change** set it to true and save.
2. As the original target administrator choose **Admin console → API keys → New key**. Set **Name** to `wheel-lab`, **Acts as user** to `admin`, **Expires after (days)** to 1 and **Create**. Copy the key privately. In Bash, from the repository root, submit it to the local target.

```bash
read -rsp 'Target API key: ' wheel_key
echo
printf 'appian-api-key: %s\n' "$wheel_key" | curl -fsS -H @- -H 'Action-Type: import' \
  -F 'json={"name":"Wheel review","packageFileName":"wheel.zip"};type=application/json' \
  -F 'file0=@lab-out/wheel.zip' http://localhost:8092/suite/deployment-management/v2/deployments
unset wheel_key
```

3. Check **Admin console → Deployments** for **pending review**. The sender cannot approve the request. As the other administrator click **Reject**, enter a note and confirm. Verify that the new rule is absent. Resubmit, compare the inspected changes and choose **Approve → Note for the audit log → Approve and deploy**. Check **Log**, open the new rule and test 149 and 150 on the target. Open **Test Cases → Run All Tests** on the target and verify that the three S5 cases arrived and pass. Local test edits take precedence on later imports. Revoke the temporary key and restore the prior review setting. See [deployment review](OPERATIONS.md#review-deployments-before-they-run).

## Lead path

The Lead labs deliberately change the Kestrel Cycleworks starter itself (its constant, review rule and site), not only Wheel Desk. Continue after S6 with the same two disposable demos. Keep the source on 8091 and the target on 8092 in separate profiles. Use Bash, curl, Python 3 and the same container engine as before. Run commands from the repository root. On a native installation run node commands with the corresponding `PAPILLON_HOME` and connect psql to its database.

### L1. Promote a custom threshold

The test depot wants to review estimates from 180 credits. The source depot still needs 150. Make one design serve both.

1. On the source open **Workbench (Designer) → Kestrel Cycleworks → Build**. Create a **Constant** named `KC_Limit` in the **KC Workshop** folder. Use **Integer**, value `150` and description “First estimate requiring supervisor review”. Keep the mixed case for L5. Copy its UUID from **Object settings → Properties…** and cancel.
2. Open **KC_Review**. Keep its Integer input `estimate`, replace the expression and save.

```text
if(ri!estimate >= cons!KC_Limit, "Supervisor review", "Bench approval")
```

3. Choose **Explore → Export application**. Save this new export as `lab-out/kestrel.zip`. Leave the starter ZIP in `examples/` alone. On the disposable target start with `deploy.review` at its default false. Create a fresh one-day key acting as **admin** as in S6. Use it only for this target.
4. Run the [promotion script](../examples/kestrel-deploy.sh). It posts the ZIP and properties together to **inspections**, polls the returned UUID and stops on errors or warnings. A clean inspection starts **deployments** with the same files. The script reads the key on standard input. Keep this shell for L2.

```bash
mkdir -p lab-out
read -rp 'Constant UUID? ' limit
read -rsp 'Target key? ' key
echo
promote() (
  printf '%s\n' "$key" | bash examples/kestrel-deploy.sh http://localhost:8092 "$@"
)
printf 'content.%s.VALUE=180\n' "$limit" >lab-out/test.properties
promote
```

Record both UUIDs and check both statuses reach **COMPLETED**. If polling times out, look up the job in **Admin console → Deployments** before sending anything again. On the target open **Home → Kestrel Workshop**, enter 179 and tab out. Expect **Bench approval**. At 180 expect **Supervisor review**. Check 149 and 150 on the source. A green job alone does not prove that you used the right UUID.

### L2. Require a second administrator

Set **deploy.review** to true on the target. Reuse the reviewer from S6. Raise only the target threshold to 200.

```bash
printf 'content.%s.VALUE=200\n' "$limit" >lab-out/test.properties
promote
```

1. Keep the **deployments** UUID from the **PENDING_REVIEW** line. As the sender open **Admin console → Deployments**. There should be no **Approve** button for this request. A fresh target estimate of 180 should still need review.
2. In the other administrator's profile check the package, constant UUID and requested value against the change request. On the pending **Kestrel promotion** row choose **Approve**, enter a note and **Approve and deploy**.
3. Poll the existing job. Omitting the UUID would submit another package.

```bash
read -rp 'Deployment UUID? ' job
promote "$job"
unset key
```

Expect **COMPLETED**. Reopen the target calculator and verify 199 stays on the bench and 200 goes to review. Confirm the source still switches at 150. Restore the prior review setting and revoke the key even if the exercise failed.

### L3. Time a visit list

A safety recall needs the first five matching visits in key order. Start on the **source** after the original 400-visit checks. Load [200,000 synthetic visits](../examples/kestrel-large.sql) once. The script checks the starting count and keeps the previous visits.

```sh
podman exec -i wheel-lab-db psql -X -v ON_ERROR_STOP=1 -U papillon papillon <examples/kestrel-large.sql
```

In **Wheel Desk → WD Visit → Data Preview** check for **200,400** total visits. In **Wheel Desk → Build → New → Interface** create `WD_Recall`, choose **Simple form → Expression mode** and enter this read-only probe.

```text
a!textField(label: "Recall visits", readOnly: true, value: joinarray(
  a!queryRecordType(
    recordType: 'recordType!WD Visit',
    filters: a!queryFilter(field: 'recordType!WD Visit.fields.work',
      operator: "=", value: "Recall 73"),
    pagingInfo: a!pagingInfo(1, 5,
      a!sortInfo('recordType!WD Visit.fields.id', true))
  ).identifiers, ","))
```

Expect `10400,20400,30400,40400,50400`. Choose **Performance** in the right pane. Find the query under the text field. Record five query times by switching back to **Configuration** and reopening **Performance**. Use the middle time after sorting. The parent includes the query, so don't add them together.

Use [Indexes and large tables](DATA.md#indexes-and-large-tables) to investigate. Open the source SQL prompt with `podman exec -it wheel-lab-db psql -X -U papillon papillon`. Run this equivalent list query five times. Record the plan, rows removed by the filter, buffers and median **Execution Time**.

```sql
explain (analyze, buffers, format json)
select * from appdata.kc_visit where work = 'Recall 73' order by id limit 5;
```

A primary key scan can read tens of thousands of visits to return five. A sequential scan can read the entire table. The existing cycle index cannot locate a work label. Give PostgreSQL the equality column first and the desired ordering second.

```sql
create index kc_visit_work_id on appdata.kc_visit (work, id);
analyze appdata.kc_visit;
```

Repeat the SQL and preview measurements. Look for `kc_visit_work_id`, the same five IDs, fewer buffers and a lower median. In one local run SQL went from 3.4 ms to 0.08 ms and the preview query from 14.8 ms to 0.87 ms. Your times depend on the machine. If they do not improve, check the plan, row count and competing work. Consider the extra storage and write cost before keeping an index. Exit psql with `\q` and discard the temporary probe interface.

### L4. Review access

Work on the **source**. Write down the intended permissions first. A dispatcher needs the whole fleet to book work. For this pilot, mechanics cover only bikes 1–4. Supervisors need every bike. Only supervisors and system administrators should see acquisition costs through **WD Cycle**.

1. In **Kestrel Cycleworks → Build → Kestrel Workshop → Object settings → Security…** check **KC Dispatchers** already has Viewer. Simulate an inherited maintenance mistake by adding Iona Finch (`kc_iona`) directly to Viewer too. Save. Under the application's **Monitor → Health Dashboard → Design Guidance**, find **Security**. What would happen if Iona left the group?
2. Remove just `kc_iona` from Viewer, keep the group and save. Reopen Monitor and verify the individual grant finding is gone. As Iona check that the calculator still opens. If a separate warning says no group administers an object, assign the responsible administrator group and recheck before proceeding.
3. Switch to **Wheel Desk → Build → WD Cycle → Security**. Under **Record-Level Security** choose **New rule**, add **KC Mechanics**, choose **Records that match a filter** and replace the filter with this expression.

```text
a!queryFilter(field: 'recordType!WD Cycle.fields.id', operator: "<=", value: 4)
```

4. Add a second rule with **KC Supervisors** and **KC Dispatchers**, leaving **Every record** selected. Matching grants combine. A broad Everyone rule would undo the mechanics' restriction. Under **Field-Level Security** set `cost` to **KC Supervisors** as in S4 and save. Reopen **WD Workshop → Fleet** and export CSV separately for each user.

| Account | Expected rows | Cost on Wing-004 |
|---|---:|---|
| Teo | 4, Wing-001 through Wing-004 | blank |
| Iona | 200 | blank |
| Val | 200 | 712 |

5. As admin open **Admin console → Design changes**. Record the actor, time and object for the creation of **KC_Limit** and the **record.import-table** entry for **WD Cycle** pointing to `appdata.kc_cycle`. Find the two `security-change` entries for **Kestrel Workshop** (roles) and the new **WD Cycle** entry (rows, fields). Compare their version numbers with **Object settings → Versions…** and reopen Security to verify the current grants. [Design changes](ARCHITECTURE.md#security-changes) records categories without listing people or filters. The design log alone cannot establish which rows a user can read. Check other mappings and generated forms separately before using real data.

### L5. Clear the guidance report

Use the source **Kestrel Cycleworks** application throughout. The goal is zero findings in its own Monitor with both severities and every subject displayed.

1. Choose **Application settings → Application Properties…**. Copy the application UUID for L6. Set the blank **Prefix** to `KC` and save. Without a configured prefix, naming advice is skipped even if Build suggests one.
2. In **Build** create an Expression Rule named `ScratchQuote` in **KC Workshop** and close it without adding a caller. Open **Monitor → Health Dashboard**. Find **Naming** on the constant and the site, **Tests** on `KC_Review`, and **Unreferenced** on the draft. Look for missing descriptions too.
3. Open **ScratchQuote → Object settings → Dependents…**. Check for callers outside the application too, including scripts that select rules by name. Only delete this throwaway draft. Choose **Object settings → Delete…** and stop if the confirmation lists users of the rule.
4. Use **Object settings → Properties…** on each flagged object. Rename the constant `KC_LIMIT` and the site **KC Estimate Desk**. Leave the site address `kc-workshop` unchanged. Describe the site as an estimate calculator that saves no repairs. Describe **KC Workshop** as the folder for estimate logic and screens. Add the duties from the opening table to **KC Dispatchers**, **KC Mechanics** and **KC Supervisors**.
5. Open **KC_Review**. Verify the renamed constant still works. As in S5, test each input and save these cases with **The output equals…**. Keep the quotation marks in **Check**.

| Name | estimate | Check |
|---|---:|---|
| Quote 149 | 149 | `"Bench approval"` |
| Quote 150 | 150 | `"Supervisor review"` |

Choose **Run All Tests** and expect two passes. Return to the application Monitor. Expect **Nothing to report.** A clean report counts saved tests. It does not tell you whether they passed.

### L6. Measure load and gate a build

Use the source only. The [Kestrel scenario](../examples/kestrel-load.json) opens the site, opens Estimate, then edits the amount twice. It creates no repair requests. Make two disposable accounts with the same temporary password. Use a new random value, never a person's password.

```bash
export PAPILLON_LOAD_PASSWORD=$(python3 -c 'import secrets; print(secrets.token_urlsafe(24))')
for i in 1 2; do
  printf '%s\n' "$PAPILLON_LOAD_PASSWORD" | podman exec -i wheel-lab-a \
    papillon user add "kc_load$i" --group "KC Mechanics" --password-stdin
done
python3 tools/load.py http://localhost:8091 --scenario examples/kestrel-load.json \
  --prefix kc_load --users 2 --rounds 5
unset PAPILLON_LOAD_PASSWORD
```

Check **10 cycles** and **40 requests**. Workshop and Estimate should each have 10 samples and edit should have 20. Login and logout are outside the timer. Read the **edit** row's p95 as the 19th fastest edit out of 20, in milliseconds. Compare it with p50 and record cycles/s. Repeat before drawing conclusions. Use a longer run on representative infrastructure for capacity planning.

Now run the saved tests as a build step. Use a local `papillon` binary on PATH (or run `cargo build` and use `target/debug/papillon`). Supply a fresh **source** key with access to the application and both tests. For the lab use a one-day admin key. In CI inject it from a secret store and use a designer with the required read access.

```bash
read -rp 'Kestrel application UUID? ' app
read -rsp 'Source key? ' PAPILLON_API_KEY
echo
export PAPILLON_API_KEY PAPILLON_URL=http://localhost:8091
(
  set -e
  mkdir -p lab-out
  papillon test "$app" --junit lab-out/kestrel.xml >lab-out/kestrel.json
  python3 -c 'import json,sys
r = json.load(open("lab-out/kestrel.json"))
sys.exit(0 if r["ok"] and r["total"] == r["passed"] == 2 else 1)'
)
result=$?
unset PAPILLON_API_KEY PAPILLON_URL
echo "Pipeline exit $result"
(exit "$result")
```

Use the subshell's exit status as the CI job result. Publish the private JUnit file even on a test failure. Inspect it for **Quote 149** and **Quote 150**, zero errors and zero failures. The CLI fails an empty suite. The count check also catches a missing case. Revoke the key and retire the load accounts if you keep the demo.

## When you finish

Keep the demos running if you plan to resume. Export any designs you want to keep before removing a demo. Keep any JUnit and JSON reports private. The following commands delete the two named training environments, including their local data, credentials and test cases. Use them only for the names you created above.

```sh
DEMO_NAME=wheel-lab ./demo.sh stop
DEMO_NAME=wheel-test ./demo.sh stop
```
