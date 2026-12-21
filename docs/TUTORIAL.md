# Build Field Desk in 30 minutes

A visitor to a pond needs to record a sighting. You'll start a visit, enter a note in a task, then find it on a site after reloading. You'll use one designer account for the entire exercise.

Start with an empty development environment and a user with the **Designer** role. The design workspace is called Papillon Workbench (Designer). You can also use [the local demo](../README.md#quick-start) and sign in as **dee** with `papillon-demo`. The demo already has other applications. Use a fresh demo if you already have a table named `fd_note`. Allow new tabs for this site.

## 1. Make a home for the objects · 3 minutes

From Home, choose **Workbench → New Application**. Enter **Field Desk**. Check that **Prefix** is **FD**, keep **Generate folders** selected and choose **Create**. Review the folders and close the dialog. Explore shows the new application.

![Field Desk on Explore with four ways to get started](images/tutorial-start.png)

Choose **Build**. You should see five starter objects. Keep this tab open. Each time you create an object below, replace the whole Name field, including the suggested prefix. Choose **Create**. If the server rejects the name, focus returns to **Name** so you can correct it. When **Review Object Security** appears, keep the defaults and choose **Save**. Each editor opens in a new tab.

## 2. Store a note · 4 minutes

Choose **New → Record Type** and enter **FD Note**. Keep the plural **FD Notes**, data source **Database table** and table **fd_note**. Create the object and select **Data Model**.

![The FD Note data model with id and title](images/tutorial-data.png)

The integer key `id` distinguishes one observation from another. The text field `title` holds the observation. Both already exist. You can close this tab without adding fields.

## 3. Build the form · 8 minutes

In Build choose **New → Interface**. Create **FD_Capture**, choose **Simple form** and switch to **Expression mode**. Select all the text in the editor and replace it with this expression.

```text
a!localVariables(
  local!note,
  a!formLayout(
    label: "Field note",
    contents: a!textField(label: "Observation", required: true,
      value: local!note, saveInto: local!note),
    buttons: a!buttonLayout(primaryButtons: a!buttonWidget(
      label: "Log note", submit: true, style: "SOLID",
      saveInto: a!writeRecords(records: 'recordType!FD Note'(
        'recordType!FD Note.fields.title': local!note
      ))
    ))
  )
)
```

The field stores what you type in `local!note`. The button writes that value to `title`, leaving the ID for the database to assign. The same button submits the task.

When the preview shows **Observation** and **Log note**, choose **Save**. Reload to check that the form is still there. If the preview reports an unknown reference, check the space in `FD Note` and the lowercase field name `title`.

![Saved form with the required Observation field and Log note button](images/tutorial-form.png)

## 4. Give yourself a task · 9 minutes

1. Return to Build. Choose **New → Process Model** and create **FD Visit**.
2. Select the **Start** circle, then click **User input task** in the palette. The new step should sit between Start and End with an arrow on each side.
3. Double-click the new step. Under **General**, set **Name** to **Record visit**. Under **Form**, enter `rule!FD_Capture()`. Leave the assignment at its default. The person starting the process gets the task.
4. Choose **Done**, then **Save & Publish**. Reload and check that both arrows remain.

![FD Visit with Start, Record visit and End connected](images/tutorial-flow.png)

5. In the modeler's **File** menu choose **Start Process for Debugging → Start**. Wait for **Record visit: waiting for someone**. This creates a real task in the development environment.
6. Open Home at `/suite/` in this tab. Choose **Record visit**. Try **Log note** with an empty field. The form should stay open and focus **Observation**. Enter **Heron at the east pond** and choose **Log note** again. The task closes.

## 5. Put the records on a site · 6 minutes

Return to Build and choose **New → Site**. Create **FD Notebook**. Choose **Add Page** and set **Type** to **Record List**, **Title** to **Notes** and **Content** to **FD Note**. Choose **Add**, then **Save**.

Open Home at `/suite/` and choose **FD Notebook**. Reload the page. You should see exactly one row with the observation you entered. If the list is empty, check Home for an unfinished task and confirm the page points to FD Note.

![The Notes page lists Heron at the east pond](images/tutorial-result.png)

To add another sighting, start FD Visit again. The site lists the saved notes. Starting visits still happens in the modeler.

The [browser walkthrough](../tests/tutorial.py) exercises these steps and takes the five screenshots. It uses the FD names on a clean run and a unique prefix when called by the shared demo tests.

## Optional exercise · Schedule and repair a process

1. Create a separate process model called **Morning check**. In **Process Properties → Variables**, add an Integer called `amount`. Under **Alerts**, add the expression `pp!initiator`.
2. Insert an XOR gateway between Start and End. Give its only outgoing flow the condition `pv!amount > 0`. Leave the default empty so this practice instance stops when the amount is missing.
3. Open Start, choose **Timer → Start on a schedule**, and set **Once** for two minutes from now in your time zone. Save and publish. Wait for the start, then refresh Home to find the error notice.
4. As a model administrator, open **Monitor → Process Activity → Repair**. Check the gateway error, change `amount` to `7`, choose **Resume** and apply. Look for **Completed** and check the saved value in **View Details**.

For recurrence, retries, skipping a step and restarting an open task, see [Operations](OPERATIONS.md#schedule-a-process).
