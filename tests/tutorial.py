"""Walk through docs/TUTORIAL.md with a designer account."""
import re
from terms import defaults
from playwright.sync_api import expect
from accessibility import audit


def tutorial(g, url, shot, prefix="FD"):
    def button(name, scope=None):
        return (scope or g).get_by_role("button", name=name, exact=True)

    def press(name):
        button(name, dialog).click()

    def create(kind, name):
        nonlocal g, dialog
        if g != designer:
            g.close()
        g = designer
        dialog = g.locator("dialog[open]").last
        g.get_by_role("link", name="Build").click()
        button("New").click()
        g.get_by_role("menuitem", name=kind, exact=True).click()
        if kind == "Interface":
            g.route("**/studio/objects", lambda route: route.fulfill(status=400, json={"error": "Use the application prefix"}), times=1)
            dialog.get_by_label("Name", exact=True).fill("Capture")
            dialog.get_by_label("Description").focus()
            press("Create")
            expect(dialog.get_by_role("alert")).to_contain_text("application prefix")
            expect(dialog.get_by_label("Name", exact=True)).to_be_focused()
        dialog.get_by_label("Name", exact=True).fill(name)
        with designer.expect_popup() as tab:
            press("Create")
            if kind != "Interface":
                expect(dialog).to_contain_text("Security")
                press("Save")
        g = tab.value
        g.on("pageerror", lambda e: errors.append(str(e)))
        g.set_default_timeout(10000)
        dialog = g.locator("dialog[open]").last
        expect(g.locator(".ed-head h1")).to_have_text(name)

    def save():
        g.locator(".ed-head .btn.primary", has_text="Save").click()
        expect(g.locator(".ed-head .saved")).to_be_visible()
        g.reload()
        expect(g.locator(".ed-head h1")).to_be_visible()

    designer = g
    errors = []
    dialog = g.locator("dialog[open]").last
    g.get_by_role("link", name=defaults(g, url)["designer"], exact=True).click()
    expect(button("New Application")).to_be_visible()
    audit(g, "Applications")
    search = g.get_by_label("Find an application")
    if g.locator(".objects tbody tr").count():
        search.fill("Missing-" + prefix)
        button("Clear search").click()
        expect(search).to_be_focused()
        expect(search).to_have_value("")
    else:
        expect(g.get_by_text("Create your first application")).to_be_visible()
        expect(g.get_by_text("Import Package", exact=False)).to_have_count(0)
    button("New Application").click()
    expect(dialog.get_by_label("Name", exact=True)).to_be_focused()
    g.keyboard.press("Escape")
    expect(dialog).to_have_count(0)
    expect(button("New Application")).to_be_focused()
    button("New Application").click()
    press("Create")
    expect(dialog.get_by_role("alert")).to_contain_text("Enter a name")
    expect(dialog.get_by_label("Name", exact=True)).to_be_focused()
    dialog.get_by_label("Name", exact=True).fill("Field Desk" if prefix == "FD" else "Field Desk " + prefix)
    dialog.get_by_label("Prefix").fill("F-D")
    press("Create")
    expect(dialog.get_by_label("Prefix")).to_be_focused()
    expect(dialog.get_by_role("alert")).to_contain_text("letters and numbers")
    audit(g, "Create application")
    dialog.get_by_label("Prefix").fill(prefix)
    press("Create")
    expect(dialog).to_contain_text("Process Models")
    button("Close", dialog).first.click()
    expect(g.get_by_text("Get started")).to_be_visible()
    audit(g, "Explore")
    shot(g, "tutorial-start")
    g.get_by_role("link", name="Build").click()
    expect(g.locator(".objects tbody tr")).to_have_count(5)
    audit(g, "Build")
    button("New").press("Enter")
    expect(g.locator(".mega [role=menuitem]").first).to_be_focused()
    g.keyboard.press("Escape")
    expect(button("New")).to_be_focused()
    for name in ("Packages", "Deploy", "Monitor"):
        g.get_by_role("link", name=name, exact=True).click()
        expect(g.get_by_text({"Packages": "No packages yet", "Deploy": "Deployments", "Monitor": "Design Guidance"}[name], exact=False).first).to_be_visible()
        audit(g, name)
    record, form, site = prefix + " Note", prefix + "_Capture", prefix + " Notebook"
    create("Record Type", record)
    g.locator(".rail.in").get_by_role("button", name="Data Model").click()
    expect(g.get_by_role("button", name="New field")).to_be_visible()
    audit(g, "Record")
    shot(g, "tutorial-data")
    create("Interface", form)
    g.locator(".templates button", has_text="Simple form").first.click()
    button("Expression mode").click()
    g.locator(".code-pane textarea").fill(f"""a!localVariables(
  local!note,
  a!formLayout(
    label: "Field note",
    contents: a!textField(label: "Observation", required: true,
      value: local!note, saveInto: local!note),
    buttons: a!buttonLayout(primaryButtons: a!buttonWidget(
      label: "Log note", submit: true, style: "SOLID",
      saveInto: a!writeRecords(records: 'recordType!{record}'(
        'recordType!{record}.fields.title': local!note
      ))
    ))
  )
)""")
    expect(g.locator(".canvas")).to_contain_text("Observation")
    save()
    expect(g.locator(".canvas")).to_contain_text("Observation")
    audit(g, "Interface")
    shot(g, "tutorial-form")
    create("Process Model", prefix + " Visit")
    g.locator(".node").first.press("Space")
    g.locator(".pal button", has_text="User input task").first.click()
    g.locator(".node.on").dblclick()
    press("General")
    dialog.get_by_label("Name", exact=True).fill("Record visit")
    press("Form")
    dialog.locator("textarea").first.fill("rule!" + form + "()")
    press("Done")
    expect(g.locator(".flow")).to_have_count(2)
    save()
    expect(g.locator(".node")).to_have_count(3)
    audit(g, "Model")
    split = g.get_by_role("separator", name="Resize").first
    # Initial render and a constrained pane, before ResizeObserver gets a turn.
    assert g.evaluate("""async () => {
      const {splitter} = await import('/suite/static/core.js');
      const pane = document.createElement('div');
      pane.style.width = '350px';
      document.body.append(pane);
      const value = () => splitter(pane, 'probe', 'right', 200, 400).getAttribute('aria-valuenow');
      const widths = [value()];
      for (const w of [100, 600]) { pane.style.width = w + 'px'; widths.push(value()); }
      pane.remove();
      return widths;
    }""") == ["350", "200", "400"]
    width = int(split.get_attribute("aria-valuenow"))
    split.press("ArrowRight")
    expect(split).to_have_attribute("aria-valuenow", str(width + 20))
    split.press("ArrowLeft")
    expect(split).to_have_attribute("aria-valuenow", str(width))
    shot(g, "tutorial-flow")
    button("File", g.locator(".menubar")).click()
    g.get_by_role("menuitem", name=re.compile("^Start Process for Debugging")).click()
    press("Start")
    expect(g.get_by_text("Record visit: waiting for someone")).to_be_visible()
    g.goto(url + "/suite/")
    g.get_by_role("link", name="Record visit").first.click()
    expect(g.get_by_label("Observation")).to_be_visible()
    audit(g, "Task")
    button("Log note").click()
    expect(g.get_by_label("Observation")).to_have_attribute("aria-invalid", "true")
    expect(g.get_by_label("Observation")).to_be_focused()
    g.get_by_label("Observation").fill("Heron at the east pond")
    button("Log note").click()
    expect(button("Log note")).to_have_count(0)
    create("Site", site)
    button("Add Page").click()
    dialog.get_by_label("Type").select_option(label="Record List")
    dialog.get_by_label("Title").fill("Notes")
    dialog.get_by_label("Content").select_option(label=record)
    press("Add")
    save()
    audit(g, "Site")
    g.goto(url + "/suite/")
    g.get_by_role("link", name=site, exact=True).click()
    g.reload()
    expect(g.locator(".table tbody tr")).to_have_count(1)
    expect(g.locator(".table tbody")).to_contain_text("Heron at the east pond")
    shot(g, "tutorial-result")
    # Extend the notebook in Designer. The saved note should still open from a custom grid.
    create("Record Type", prefix + " Station")
    station_id = g.url.split("/")[-1]
    g.close()
    designer.get_by_role("link", name="Build").click()
    with designer.expect_popup() as tab:
        designer.get_by_role("link", name=record, exact=True).click()
    g = tab.value
    g.set_default_timeout(8000)
    g.on("pageerror", lambda e: errors.append(str(e)))
    dialog = g.locator("dialog[open]").last

    def section(name):
        g.locator(".rail.in").get_by_role("button", name=name).click()

    section("Data Model")
    button("New field").click()
    dialog.get_by_label("Display name").fill("Station ID")
    dialog.get_by_label("Type").select_option("Integer")
    press("Add")
    save()
    section("Data Model")
    # Hold back the related fields. A previous selection must never supply the match.
    path = "**/studio/objects/" + station_id
    def loading(route):
        assert button("Add", dialog).is_disabled()
        expect(dialog.get_by_label("Matches their field").locator("option")).to_have_count(0)
        route.continue_()

    button("New relationship").click()
    g.route(path, lambda route: route.fulfill(status=503, json={"error": "Fields offline"}), times=1)
    dialog.get_by_label("Related record type").select_option(label=prefix + " Station")
    expect(dialog.get_by_role("alert")).to_contain_text("Fields offline")
    dialog.get_by_label("Kind").select_option("ONE_TO_MANY")
    expect(button("Add", dialog)).to_be_disabled()
    expect(dialog.get_by_label("Matches their field")).to_be_disabled()
    g.route(path, loading)
    with g.expect_request(path):
        press("Retry")
    expect(dialog.get_by_label("Matches their field")).to_be_enabled()
    expect(dialog.locator("[role=alert]")).to_be_empty()
    dialog.get_by_label("Matches their field").select_option([])
    expect(button("Add", dialog)).to_be_disabled()
    dialog.get_by_label("Kind").select_option("MANY_TO_ONE")
    expect(button("Add", dialog)).to_be_enabled()
    expect(dialog.get_by_label("Field here").locator("option:checked")).to_have_text("stationID")
    expect(dialog.get_by_label("Matches their field").locator("option:checked")).to_have_text("id")
    g.unroute(path)
    dialog.get_by_label("Name", exact=True).fill("station")
    press("Add")
    section("List")
    button("Build a grid from the fields").click()
    dialog.get_by_label("ID", exact=True).uncheck()
    press("Build")
    section("User Filters")
    button("New user filter").click()
    dialog.get_by_label("Name", exact=True).fill("Observation")
    dialog.get_by_label("Field", exact=True).select_option(label="Title")
    press("Add")
    section("Views")
    button("New view").click()
    dialog.get_by_label("Name", exact=True).fill("Field report")
    dialog.get_by_label("Interface", exact=True).fill(
        f"""a!richTextDisplayField(value: "Observed: " & rv!record['recordType!{record}.fields.title'])""")
    press("Add")
    save()
    section("Data Model")
    expect(button("Actions for station")).to_be_visible()
    g.goto(url + "/suite/")
    g.get_by_role("link", name=site, exact=True).click()
    choice = g.get_by_label("Observation", exact=True)
    choice.select_option(label="Heron at the east pond")
    expect(button("Clear filters")).to_be_visible()
    g.get_by_role("link", name="Heron at the east pond", exact=True).click()
    tab = g.get_by_role("tab", name="Field report")
    expect(tab.or_(g.get_by_text("Observed: Heron at the east pond"))).to_be_visible()
    if tab.count():
        tab.click()
    expect(g.get_by_text("Observed: Heron at the east pond")).to_be_visible()
    g.context.close()
    assert not errors, errors
