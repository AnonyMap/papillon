"""Builds a small application in Designer with a real browser, as a designer. Used by browser.py."""
import re
from playwright.sync_api import expect


def studio(g, url, tag, shot, done, network=True):
    """network=False for the sample on GitHub Pages: its requests never reach the network, so they can't be held back or changed."""
    dlg = lambda: g.locator("dialog[open]").last
    button = lambda n, within=None: (within or g).get_by_role("button", name=n, exact=True)
    press = lambda n: button(n, dlg()).click()
    code = lambda: g.evaluate("window.getSelection, document.querySelector('.code-pane textarea, .stage.flat textarea')?.value")
    keep = lambda: (g.locator(".ed-head .btn.primary", has_text="Save").click(), expect(g.locator(".ed-head .saved")).to_be_visible())
    def save():
        keep(); g.reload(); expect(g.locator(".ed-head h1")).to_be_visible()
    def fill(box, text): box.fill(text); g.keyboard.press("Tab")
    def review():  # Objects that don't take security from a folder ask for it
        g.wait_for_timeout(500)
        if dlg().count() and "Security" in dlg().locator("header").inner_text(): shot(g, "designer-security"); (button("Save", dlg()).or_(button("OK", dlg())).or_(button("Done", dlg()))).first.click()
    def create(kind, name, **fields):
        g.goto(app); button("New").click(); g.locator(".mega").get_by_role("menuitem", name=kind, exact=True).click(); dlg().get_by_label("Name", exact=True).fill(name)
        for k, v in fields.items():
            e = dlg().get_by_label(k.replace("_", " ")); e.select_option(label=v) if e.evaluate("e => e.tagName") == "SELECT" else e.fill(v)
        press("Create"); review(); expect(g.locator(".ed-head h1")).to_have_text(name)
        return g.url.split("/")[-1]
    canvas = g.locator(".canvas"); pal = lambda n: g.locator(".tiles2 button", has_text=re.compile(f"^{n}$")).first; field = lambda n: canvas.locator(f"[data-t={n}]")
    cfg = lambda n: g.locator(".props .cfg-tabs").get_by_role("button", name=n).click()
    prop = lambda k: g.locator(f".prop[data-k={k}]")

    # An application, and data for it. Objects open in their own tab; here they stay in this one
    g.add_init_script("window.open = () => null")
    g.goto(url + "/suite/studio"); expect(g).to_have_url(re.compile("/suite/design$")); button("New Application").click(); dlg().get_by_label("Name", exact=True).fill(f"App {tag}"); dlg().get_by_label("Prefix").fill(tag); press("Create"); expect(dlg()).to_contain_text("Process Models"); shot(g, "designer-new-app"); button("Close", dlg()).first.click()
    expect(g.get_by_text("Explore Your Application")).to_be_visible(); expect(g.get_by_text("Get started")).to_be_visible(); shot(g, "designer-explore"); g.get_by_role("link", name="Build").click(); expect(g.locator(".objects tbody tr")).to_have_count(5); app = g.url; shot(g, "designer-build"); done("an application starts with its folders")
    create("Translation Set", f"{tag}_Messages")
    button("Add locale").click(); dlg().get_by_label("Locale").fill("fr"); press("Add")
    button("Add string").click(); g.get_by_label("Key 1").fill("hello")
    g.get_by_label("en_US 1").fill("Hello"); g.get_by_label("fr 1").fill("Bonjour")
    button("Remove fr").click(); expect(g.get_by_label("fr 1")).to_have_count(0)
    button("Undo").click(); expect(g.get_by_label("fr 1")).to_have_value("Bonjour")
    save(); expect(g.get_by_label("fr 1")).to_have_value("Bonjour")
    done("translation strings survive undo and reload")
    create("Record Type", f"{tag} Job"); part = lambda n: g.locator(".rail.in").get_by_role("button", name=n).click(); expect(g.get_by_text("Data Source")).to_be_visible(); part("Data Model"); g.get_by_role("button", name="New field").click()
    dlg().get_by_label("Display name").fill("Due date"); dlg().get_by_label("Type").select_option("Date"); expect(dlg().get_by_label("Name", exact=True)).to_have_value("dueDate"); press("Add")
    keep(); expect(g.locator(".ed-head .saved")).to_have_text("Version 2"); expect(g.get_by_text("due_date").or_(g.locator("code", has_text=re.compile("^dueDate$")))).to_be_visible()
    part("Data Preview"); expect(g.get_by_text("There are no records yet")).to_be_visible(); expect(g.get_by_text("0 records in all")).to_be_visible(); shot(g, "designer-record"); done("a record type gains a field, and its table follows")

    # A data type: fields are added, typed, saved and still there after a reload
    create("Data Type", f"{tag}_Part".replace(" ", "")); rows = g.locator(".dt-fields tbody tr"); expect(rows).to_have_count(1)
    g.get_by_role("button", name="Add field").click(); rows.nth(1).get_by_label("Name of field 2").fill("label")
    g.get_by_role("button", name="Add field").click(); rows.nth(2).get_by_label("Name of field 3").fill("weight"); rows.nth(2).get_by_label("Type").select_option("Decimal")
    rows.nth(2).get_by_label("weight is a list").check(); save(); expect(rows).to_have_count(3)
    expect(rows.nth(2).get_by_label("Type")).to_have_value("Decimal"); expect(rows.nth(2).get_by_label("weight is a list")).to_be_checked(); shot(g, "designer-datatype")
    rows.nth(1).get_by_label("Name of field 2").fill("bad name"); g.locator(".ed-head .btn.primary", has_text="Save").click(); expect(g.get_by_text(re.compile("Field names start with a letter"))).to_be_visible()
    g.keyboard.press("Control+z"); g.wait_for_timeout(300); done("a data type is made, given fields and saved; a bad field name is explained")

    # A document in an imported application without folders: the folder is made with it
    g.goto(url + "/suite/design"); g.get_by_role("link", name="Equipment Requests").first.click(); expect(g.get_by_text("Explore Your Application")).to_be_visible(); g.get_by_role("link", name="Build").click(); button("New").click(); g.locator(".mega").get_by_role("menuitem", name="Document", exact=True).click()
    expect(dlg().get_by_label("New folder")).to_have_value(re.compile("Documents$")); dlg().get_by_label("File").set_input_files({"name": "notes.txt", "mimeType": "text/plain", "buffer": b"hello"})
    expect(dlg().get_by_label("Name", exact=True)).to_have_value("notes"); press("Create"); review()
    expect(g.get_by_text("notes created")).to_have_count(1); done("a document can be added before any folder exists, and the folder is made too")
    if network:
        with g.expect_popup() as popup:
            g.get_by_role("link", name="notes", exact=True).click()
        doc = popup.value
        doc.get_by_label("New version").set_input_files({"name":"notes.txt", "mimeType":"text/plain", "buffer":b"revised"})
        button("Upload new version", doc).click()
        expect(doc.get_by_text("Download version 2")).to_be_visible()
        doc.reload()
        with doc.expect_download() as download:
            doc.get_by_text("Download version 1").click()
        assert download.value.path().read_bytes() == b"hello"
        doc.close()
        done("Designer preserves the original document across uploads and reload")
    g.get_by_role("link", name="Explore").click(); expect(g.locator(".xp-card").first).to_be_visible()  # Designer remembers the view for next time

    g.goto(url + "/suite/design"); g.get_by_role("link", name="Equipment Requests").click()
    with g.context.expect_page() as tab: g.locator(".xp-card a", has_text="EQ Category").click()
    tab.value.close(); g.goto(url + g.locator(".xp-card a", has_text="EQ Category").get_attribute("href")); part("Data Preview"); total = g.get_by_text(re.compile(r"^\d+ records? in all$")); expect(total).to_be_visible()
    n = int(total.inner_text().split()[0]); assert n > 1; expect(g.locator(".stage tbody tr")).to_have_count(min(n, 50)); part("Overview"); expect(g.locator(".stat").first).to_contain_text(str(n)); done("objects open in a new tab, and the data preview shows every record")

    # A user filter, added in Designer and used on the live record list
    g.goto(url + "/suite/design"); g.get_by_role("link", name="Equipment Requests").first.click(); g.goto(url + g.locator(".xp-card a", has_text=re.compile("^EQ Request$")).get_attribute("href"))
    part("Record Events"); track = g.get_by_label("Track record events")
    expect(track).not_to_be_checked(); track.check()
    label = g.get_by_label("Updated label")
    fill(label, "Request changed")
    button("Undo").click(); expect(label).to_have_value("")
    button("Redo").click(); expect(label).to_have_value("Request changed")
    save(); part("Record Events"); expect(track).to_be_checked()
    expect(label).to_have_value("Request changed")
    done("record event tracking is saved with the type")
    part("User Filters"); g.get_by_role("button", name="New user filter").click(); dlg().get_by_label("Name", exact=True).fill("Status"); dlg().get_by_label("Field").select_option(label="Status"); press("Add")
    keep(); expect(g.get_by_role("button", name="Status", exact=True)).to_be_visible(); shot(g, "designer-user-filter")
    g.goto(url + "/suite/sites/equipment/page/requests"); rows = g.locator("table.table tbody tr"); expect(rows.first).to_be_visible(); every = rows.count()
    status = g.get_by_label("Status", exact=True); expect(status).to_be_visible(); choice = status.locator("option").nth(1).get_attribute("value"); status.select_option(choice)
    expect(g.get_by_role("button", name="Clear filters")).to_be_visible(); expect(status).to_have_value(choice); shot(g, "record-list-filtered")
    for r in rows.all(): expect(r).to_contain_text(choice)
    g.get_by_role("button", name="Clear filters").click(); expect(rows).to_have_count(every); done("a user filter added in Designer narrows the record list, and clears")

    # Interface: template, palette, moving, settings, undo
    create("Interface", f"{tag}_Form"); g.locator(".templates").get_by_role("button", name=re.compile("^Simple form")).click(); expect(field("textField")).to_be_visible()
    field("textField").click(); prop("label").locator("input").fill('A "quoted" é'); g.keyboard.press("Control+s")
    expect(g.locator(".ed-head .saved")).to_have_text("Version 2")
    g.reload(); expect(canvas.get_by_text('A "quoted" é')).to_be_visible(); field("textField").click()
    done("Ctrl+S includes the focused interface property")
    pal("Paragraph").click(); expect(field("paragraphField")).to_be_visible(); pal("Columns").drag_to(field("textField"), target_position={"x": 60, "y": 3}); expect(field("columnLayout")).to_have_count(2)
    field("paragraphField").drag_to(field("columnLayout").first); expect(field("columnLayout").first.locator("[data-t=paragraphField]")).to_be_visible(); done("components are added, and dragged into columns")
    g.keyboard.press("Control+z"); expect(field("columnLayout").first.locator("[data-t=paragraphField]")).to_have_count(0); g.keyboard.press("Control+Shift+z"); expect(field("columnLayout").first.locator("[data-t=paragraphField]")).to_be_visible()
    g.keyboard.press("Control+d"); expect(field("paragraphField")).to_have_count(2); g.keyboard.press("Delete"); expect(field("paragraphField")).to_have_count(1); done("undo, redo, duplicate and delete work from the keyboard")
    g.get_by_role("button", name="Add rule input").click(); dlg().get_by_label("Name", exact=True).fill("title"); press("Add"); field("textField").click(); cfg("Data"); prop("value").get_by_role("button", name=re.compile("^Use a variable")).click(); g.get_by_role("menuitem", name="ri!title").click()
    expect(prop("value").locator("textarea")).to_have_value("ri!title"); expect(prop("saveInto").locator("textarea")).to_have_value("ri!title"); cfg("Content")
    button("Test").click(); dlg().get_by_role("textbox", name="Test value for title").fill('"Hello"'); press("Test"); expect(canvas.locator("input").first).to_have_value("Hello"); expect(g.get_by_role("button", name="Value of title")).to_have_text("Hello")
    g.get_by_role("button", name="Add local variable").click(); dlg().get_by_label("Name", exact=True).fill("extra"); dlg().locator("textarea").fill("1 + 2"); press("Add"); expect(g.get_by_role("button", name="Value of extra")).to_have_text("3"); shot(g, "designer-interface"); done("inputs and variables show their values")
    g.get_by_label("Preview", exact=True).check(); canvas.locator("input").first.fill("Typed"); g.keyboard.press("Tab"); expect(g.get_by_role("button", name="Value of title")).to_have_text("Typed"); g.get_by_label("Preview", exact=True).uncheck()
    width = lambda n: (button("Preview width").click(), g.get_by_role("menuitem", name=re.compile("^" + n)).click())
    width("Phone, portrait"); assert canvas.bounding_box()["width"] < 400; shot(g, "designer-phone"); width("Fit"); button("Preview branding").click(); g.get_by_role("menuitem", name="Equipment").first.click(); done("a screen is previewed on a phone and with a site’s branding")
    button("Structure").click(); expect(g.locator(".tree-name", has_text="Columns")).to_be_visible(); button("Components").click(); field("textField").click(); button("Change component type").click(); g.get_by_role("menuitem", name="Integer", exact=True).click(); expect(field("integerField")).to_be_visible(); g.keyboard.press("Control+z"); expect(field("textField")).to_be_visible()
    button("Expression mode").click(); box = g.locator(".code-pane textarea"); box.focus(); g.keyboard.press("Control+a"); good = box.input_value(); g.keyboard.type("a!textFi"); expect(g.locator(".suggest [role=option]").first).to_contain_text("a!textField"); g.keyboard.press("Escape"); g.keyboard.type("("); expect(g.locator(".stage .notice")).to_contain_text("can’t be shown"); shot(g, "designer-mistake")
    box.fill("a!gridField(label: \"Requests\", data: 'recordType!EQ Request', columns: {a!gridColumn(label: \"Title\", value: fv!row['recordType!EQ Request.fields.title'])})"); button("Design mode").click(); field("gridField").click(); cfg("Data")
    prop("userFilters").get_by_label("Status").check(); button("Expression mode").click(); expect(g.locator(".code-pane textarea")).to_have_value(re.compile(r"userFilters: \{'recordType!EQ Request\.filters\.Status'\}")); g.locator(".code-pane textarea").fill(good); button("Design mode").click(); done("a record grid's user filters are ticked in Designer")
    button("Expression mode").click(); box = g.locator(".code-pane textarea")
    box.fill(good); expect(field("paragraphField")).to_be_visible(); button("Design mode").click(); save(); expect(field("paragraphField")).to_be_visible(); done("an interface is saved and opens again")
    button("Expression mode").click(); box = g.locator(".code-pane textarea"); good = box.input_value()
    box.fill('a!localVariables(local!s, {a!gaugeField(label: "Done", percentage: 75), a!gaugeField(label: "Steps", percentage: 50, primaryText: a!gaugeFraction(denominator: 8)), a!signatureField(label: "Sign here", value: local!s, saveInto: local!s)})')
    expect(canvas.locator(".gauge-main").first).to_have_text("75%"); expect(canvas.locator(".gauge-main").nth(1)).to_have_text("4/8")
    g.get_by_label("Preview", exact=True).check(); pad = canvas.locator(".sign-pad"); b = pad.bounding_box()
    g.mouse.move(b["x"] + 20, b["y"] + 40); g.mouse.down(); g.mouse.move(b["x"] + 120, b["y"] + 90, steps=8); g.mouse.move(b["x"] + 220, b["y"] + 30, steps=8); g.mouse.up()
    canvas.get_by_role("button", name="Use this signature").click(); expect(canvas.get_by_text("Signed:")).to_be_visible(); shot(g, "designer-gauge-signature")
    g.get_by_label("Preview", exact=True).uncheck(); box.fill(good); button("Design mode").click(); done("gauges are drawn and a signature is saved as a document")
    button("Expression mode").click(); box = g.locator(".code-pane textarea"); good = box.input_value()
    box.fill('a!localVariables(local!n, local!e, a!wizardLayout(label: "Join", steps: {a!wizardStep(label: "You", contents: a!textField(label: "Your name", value: local!n, saveInto: local!n, required: true)), a!wizardStep(label: "Contact", contents: a!textField(label: "Your email", value: local!e, saveInto: local!e, required: true))}, primaryButtons: a!buttonWidget(label: "Join now", submit: true)))')
    g.get_by_label("Preview", exact=True).check(); canvas.get_by_role("button", name="Next").click()
    expect(canvas.get_by_text("Your name is required")).to_be_visible(); expect(canvas.get_by_label("Your email")).to_have_count(0)
    canvas.get_by_label("Your name").fill("Ana"); canvas.get_by_label("Your name").blur(); expect(canvas.get_by_text("Your name is required")).to_have_count(0); canvas.get_by_role("button", name="Next").click(); expect(canvas.get_by_label("Your email")).to_be_visible(); shot(g, "designer-wizard-step")
    g.get_by_label("Preview", exact=True).uncheck(); box.fill(good); button("Design mode").click(); done("a wizard checks each step before the next")
    create("Interface", f"{tag}_JobForm"); g.locator(".templates").get_by_role("button", name="Builders").click(); g.locator(".templates").get_by_role("button", name=re.compile("^From a record type")).click(); dlg().get_by_role("button", name=re.compile(f"^{tag} Job")).click(); press("Build"); expect(field("dateField")).to_be_visible(); expect(canvas.get_by_text("Title", exact=True)).to_be_visible()
    for n in ("Number cards", "Title with a button"): button("Patterns").click(); g.locator(".tiles2 button", has_text=n).click()
    expect(canvas.get_by_text("118")).to_be_visible(); shot(g, "designer-from-record"); save(); done("a form is built from a record type, with patterns added")

    # A valid interface in a stale tab isn't an expression error.
    other = g.context.new_page(); other.goto(g.url)
    other.get_by_role("button", name="Expression mode", exact=True).click()
    draft = other.locator(".code-pane textarea"); draft.fill('a!textField(label: "My draft")')
    button("Expression mode").click(); editor = g.locator(".code-pane textarea")
    editor.fill(editor.input_value() + "\n/* saved first */"); keep()
    # The sample on GitHub Pages answers inside the page, so the conflict shows only in what it says
    other.locator(".ed-head .btn.primary").click()
    expect(other.get_by_role("dialog", name="Changes not saved")).to_contain_text("Copy them before reloading")
    other.get_by_role("button", name="Keep editing").click()
    expect(draft).to_have_value('a!textField(label: "My draft")'); expect(other.locator(".ed-head .dirty")).to_be_visible()
    other.close(); done("two-tab conflict explains how to keep edits without reporting a syntax error")

    # Rule with test cases
    rule = create("Expression Rule", f"{tag}_Double"); g.get_by_role("button", name="Add rule input").click(); dlg().get_by_label("Name", exact=True).fill("n"); dlg().get_by_label("Type", exact=True).select_option("Integer"); press("Add")
    g.locator(".stage textarea").fill("ri!n * 2"); g.get_by_role("textbox", name="Test value for n").fill("21"); button("Test Rule").click(); expect(g.locator(".result .out")).to_have_text("42")
    button("Test Cases").click(); button("New Test Case").click(); dlg().get_by_label("Name", exact=True).fill("doubles"); dlg().get_by_label("Passes when").select_option("output"); dlg().get_by_role("textbox", name="Check").fill("42"); press("Save"); button("New Test Case").click(); dlg().get_by_label("Name", exact=True).fill("wrong"); dlg().get_by_label("Passes when").select_option("expression"); dlg().get_by_role("textbox", name="Check").fill("test!output > 100"); press("Save")
    button("Run All Tests").click(); expect(g.get_by_text("Passed", exact=True)).to_be_visible(); expect(g.get_by_text("Failed", exact=True)).to_be_visible(); shot(g, "designer-rule"); save(); done("a rule is tested with saved cases")
    g.locator(".stage textarea").fill(""); g.get_by_role("button", name="Query").click(); dlg().get_by_label("Record type").select_option("EQ Request"); dlg().get_by_role("button", name="Add filter").click()
    dlg().get_by_label("Field of filter 1").select_option("cost"); dlg().get_by_label("Operator of filter 1").select_option(">="); dlg().get_by_label("Value of filter 1").fill("0"); dlg().get_by_label("Sort by").select_option("cost")
    expect(dlg().locator(".qb-code")).to_contain_text("operator: \">=\", value: 0"); button("Preview", dlg()).click(); expect(dlg().locator(".qb-out")).to_contain_text("row"); expect(dlg().locator(".qb-out .bad")).to_have_count(0); shot(g, "designer-query"); press("Insert")
    expect(g.locator(".stage textarea")).to_have_value(re.compile(r"^a!queryRecordType\(")); done("the query editor writes and previews a query")
    g.locator(".stage textarea").fill("ri!n * 3"); keep(); expect(g.locator(".ed-head .saved")).to_have_text("Version 3")
    menu = lambda n: (g.get_by_role("button", name="Object settings").click(), g.get_by_role("menuitem", name=re.compile("^" + n)).click())
    menu("Versions"); button("Compare", dlg()).click(); expect(dlg().locator(".diff .add")).to_have_text("+ ri!n * 3"); expect(dlg().locator(".diff .del")).to_have_text("- ri!n * 2"); shot(g, "designer-versions"); dlg().get_by_role("row", name=re.compile("^2 ")).get_by_role("button", name="Restore").click(); press("Restore"); expect(g.locator(".stage textarea")).to_have_value("ri!n * 2"); done("versions are compared and restored")
    menu("Properties"); dlg().get_by_label("Name", exact=True).fill(f"{tag}_Twice"); press("Save"); expect(g.locator(".ed-head h1")).to_have_text(f"{tag}_Twice"); menu("Duplicate"); press("Duplicate"); g.wait_for_timeout(300); expect(g.locator(".ed-head h1")).to_have_text(f"{tag}_Twice_copy"); menu("Delete"); press("Delete"); expect(g.locator(".objects")).to_be_visible(); expect(g.get_by_role("link", name=f"{tag}_Twice_copy")).to_have_count(0)
    g.goto(url + "/suite/design/deleted"); g.get_by_role("row", name=re.compile(f"{tag}_Twice_copy")).get_by_role("button", name="Restore").click(); dlg().get_by_label("Add it to").select_option(label=f"App {tag}"); press("Restore"); expect(g.get_by_role("row", name=re.compile(f"{tag}_Twice_copy"))).to_have_count(0); done("objects are renamed, duplicated, deleted and brought back")

    # Decision
    create("Decision", f"{tag}_Level"); button("Add row").click()
    g.get_by_role("columnheader").get_by_role("button", name=re.compile("Text|Integer")).first.click(); dlg().get_by_label("Name", exact=True).fill("cost"); dlg().get_by_label("Type").select_option("Integer"); press("Done")
    g.get_by_label("Row 1, cost, comparison").select_option("GREATER_THAN"); fill(g.get_by_label("Row 1, cost", exact=True), "1000"); out = g.locator("tbody td.outp input"); fill(out.first, "director"); fill(g.locator("tr.else td.outp input").first, "manager")
    g.get_by_role("textbox", name="Test value for cost").fill("5000"); button("Test", g.locator(".ed-tools")).click(); expect(g.locator(".pane dd")).to_contain_text("director"); g.get_by_role("textbox", name="Test value for cost").fill("10"); button("Test", g.locator(".ed-tools")).click(); expect(g.locator(".pane dd")).to_contain_text("manager"); shot(g, "designer-decision"); save(); expect(g.get_by_label("Row 1, cost", exact=True)).to_have_value("1000"); done("a decision table is filled in, tested and saved")

    # Connected system and integration
    create("Connected System", f"{tag} Server", Base_URL="http://localhost:8080"); g.get_by_label("Method").select_option("key"); g.get_by_label("Key", exact=True).fill("s3cret"); keep(); expect(g.get_by_text("Stored encrypted. It can’t be read back")).to_be_visible(); assert "s3cret" not in g.content(); shot(g, "designer-connected"); done("a connected system keeps its key hidden")
    create("Integration", f"{tag}_Ping", Connected_system=f"{tag} Server"); g.get_by_label("Relative path", exact=True).fill("/suite/api/me"); button("Add parameter").click(); g.get_by_label("Parameter name").fill("q"); g.get_by_label("Parameter value", exact=True).fill("1"); button("Send test request").click(); expect(g.locator(".pane .up, .pane .down, .pane .notice.bad").first).to_be_visible(); shot(g, "designer-integration"); save(); expect(g.get_by_label("Parameter name")).to_have_value("q"); done("an integration is described, and reports what happened")
    timeout = g.get_by_label("Timeout in seconds")
    timeout.fill("21"); expect(button("Save", g.locator(".ed-head"))).to_be_enabled()
    g.keyboard.press("Control+s"); expect(g.locator(".ed-head .saved")).to_have_text("Version 3")
    g.reload(); expect(timeout).to_have_value("21"); done("integration timeout saves without leaving the field")

    g.get_by_label("Method", exact=True).select_option("POST")
    g.get_by_label("Content type", exact=True).select_option("multipart/form-data")
    button("Add part").click()
    g.get_by_label("Part name").fill("comment")
    g.get_by_label("Part value", exact=True).fill("Hello")
    save()
    expect(g.get_by_label("Part value", exact=True)).to_have_value("Hello")
    done("multipart fields survive saving and reloading")

    # Web API: save from the focused address field, without blurring first.
    create("Web API", f"{tag} Endpoint")
    path = tag.lower() + "-changed"
    address = g.get_by_label("Web address", exact=True)
    address.fill(path); g.keyboard.press("Control+s")
    expect(g.locator(".ed-head .saved")).to_have_text("Version 2")
    expect(g.locator(".pane code").first).to_have_text(re.compile("/suite/webapi/" + re.escape(path) + "$"))
    g.reload(); expect(address).to_have_value(path); done("Ctrl+S saves the Web API address while typing")

    # Process
    create("Process Model", f"{tag} Flow"); expect(g.locator(".node")).to_have_count(2); g.locator(".node").first.press("Space")
    expect(g.locator(".node.on")).to_be_focused()
    step = lambda n: g.locator(".pane .pal button", has_text=n).first
    step("Script task").click(); expect(g.locator(".node")).to_have_count(3); g.locator(".node.on").dblclick(); expect(dlg()).to_be_visible(); button("General", dlg()).click(); dlg().get_by_label("Name", exact=True).fill("Work it out"); press("Done"); expect(g.locator(".node", has_text="Work it out")).to_be_visible()
    g.get_by_role("button", name="Edit variables").click(); press("Add variable"); dlg().get_by_label("Name", exact=True).fill("total"); dlg().get_by_label("Type", exact=True).select_option("Integer"); press("Add"); press("Done"); expect(g.locator(".pane td", has_text="total")).to_be_visible()
    g.locator(".node", has_text="Work it out").dblclick(); button("Data", dlg()).click(); dlg().get_by_role("button", name="Add value").last.click(); dlg().get_by_label("Variable").select_option("total"); dlg().get_by_label("Value", exact=True).fill(f"rule!{tag}_Twice(n: 4)"); shot(g, "designer-step"); press("Done"); expect(g.locator(".flow")).to_have_count(2)
    step("XOR gateway").click(); g.keyboard.press("Escape"); button("Validate").click(); expect(g.locator(".issues")).to_contain_text("no path for when no condition is true"); g.locator(".modeler").focus(); g.keyboard.press("Control+z"); expect(g.locator(".node")).to_have_count(3); expect(g.locator(".issues")).to_contain_text("No problems")
    keep(); g.locator(".menubar").get_by_role("button", name="File").click(); shot(g, "designer-process-menu"); g.get_by_role("menuitem", name=re.compile("^Start Process for Debugging")).click(); press("Start"); expect(g.locator(".pane .up")).to_have_text("Completed"); expect(g.locator(".pane .val").first).to_have_text("8"); expect(g.locator(".node.done")).to_have_count(3); shot(g, "designer-process"); g.reload(); expect(g.locator(".node")).to_have_count(3); done("a process is drawn, checked, saved and watched while it runs")

    g.locator(".pane .pal").get_by_text("OR gateway", exact=True).click()
    def incoming():
        g.locator(".node.on").dblclick(); button("General", dlg()).click()
        return dlg().get_by_label("Incoming flows")
    incoming().select_option("all"); press("Cancel")
    expect(incoming()).to_have_value("each")
    dlg().get_by_label("Incoming flows").select_option("first"); press("Done")
    expect(incoming()).to_have_value("first"); press("Cancel")
    g.locator(".modeler").focus(); g.keyboard.press("Control+z")
    expect(incoming()).to_have_value("each"); press("Cancel")
    g.locator(".modeler").focus(); g.keyboard.press("Control+z"); expect(g.locator(".node")).to_have_count(3)
    done("OR join settings can be cancelled and undone")
    for label, inputs in [("Receive message", ["Correlation"]), ("Send message", ["ProcessModel", "Correlation", "Body"])]:
        step(label).click(); g.locator(".node.on").dblclick(); button("Data", dlg()).click()
        for name in inputs: expect(dlg().get_by_label(name, exact=True)).to_be_visible()
        press("Cancel"); g.locator(".modeler").focus(); g.keyboard.press("Control+z"); expect(g.locator(".node")).to_have_count(3)
    done("receive and send message steps offer correlation inputs and undo")
    step("Remove group members").click(); g.locator(".node.on").dblclick(); button("Data", dlg()).click()
    expect(dlg().get_by_label("UsersAndGroups", exact=True)).to_be_visible()
    expect(dlg().get_by_label("Group", exact=True)).to_be_visible()
    press("Cancel"); g.locator(".modeler").focus(); g.keyboard.press("Control+z"); expect(g.locator(".node")).to_have_count(3)
    done("Remove group members offers both inputs and can be undone")
    step("User input task").click()
    def assignment():
        g.locator(".node.on").dblclick()
        button("Assignment", dlg()).click()
        return dlg().get_by_label("Allow reassignment to another person")
    assignment().uncheck(); press("Cancel")
    expect(assignment()).to_be_checked()
    dlg().get_by_label("Allow reassignment to another person").uncheck()
    button("Time limits", dlg()).click()
    dlg().get_by_label("Deadline", exact=True).select_option("after"); dlg().get_by_label("Deadline: unit").select_option("hours")
    press("Add escalation"); press("Add a time limit"); dlg().get_by_label("Step to go to").select_option(label="Work it out"); shot(g, "designer-task-limits")
    press("Done"); expect(g.locator(".toast").last).to_contain_text("Each escalation"); dlg().get_by_role("button", name="Remove escalation").click(); press("Done")
    expect(g.locator(".flow.exception")).to_have_count(1); done("a task's deadline and time limit are set in the modeler, and the time limit is drawn")
    g.get_by_role("button", name="Edit swim lanes").click(); press("Add lane"); dlg().get_by_label("Name of lane 1").fill("Managers"); press("Add lane"); dlg().get_by_label("Name of lane 2").fill("Staff"); press("Done")
    expect(g.locator(".lane")).to_have_count(2); expect(g.locator(".lane-label").first).to_contain_text("Managers"); shot(g, "designer-lanes"); done("swim lanes are added and drawn")
    file_ = lambda n: (g.locator(".menubar").get_by_role("button", name="File").click(), g.get_by_role("menuitem", name=re.compile("^" + n)).click())
    file_("Save Draft"); expect(g.locator(".ed-head .dirty")).to_have_text("Draft, not published"); g.reload()
    expect(g.locator(".ed-newer")).to_contain_text("This is a draft saved by"); expect(g.locator(".lane")).to_have_count(2); shot(g, "designer-draft")
    g.locator(".node", has_text="User input task").dblclick(); button("Assignment", dlg()).click()
    expect(dlg().get_by_label("Allow reassignment to another person")).not_to_be_checked(); press("Cancel")
    button("Discard Draft").click(); press("Discard"); expect(g.locator(".ed-newer")).not_to_contain_text("draft"); expect(g.locator(".lane")).to_have_count(0); done("a process model's draft is saved, opens again and is discarded")

    create("Process Report", f"{tag} My Tasks"); expect(g.get_by_label("Expression of column 1").first).to_be_visible(); expect(g.get_by_text("c4", exact=True)).to_be_visible(); shot(g, "designer-process-report"); done("a process report is made with starting columns")

    # Constant and site
    create("Constant", f"{tag}_LIMIT", Type="Integer"); g.get_by_label("Value", exact=True).fill("12"); save(); expect(g.get_by_label("Value", exact=True)).to_have_value("12")
    value = g.get_by_label("Value", exact=True)
    if network:
        pending = []
        endpoint = "**/suite/api/studio/objects/" + g.url.split("/")[-1]
        g.route(endpoint, lambda route: pending.append(route) if route.request.method == "PUT" else route.continue_())
        value.fill("13")
        with g.expect_request(lambda r: r.method == "PUT"): button("Save", g.locator(".ed-head")).click()
        value.fill("14")
        expect(button("Save", g.locator(".ed-head"))).to_be_disabled()
        g.keyboard.press("Control+s")
        with g.expect_response(lambda r: r.request.method == "PUT"): pending[0].continue_()
        assert len(pending) == 1, "Ctrl+S submitted the same version twice"
        g.unroute(endpoint)
        expect(g.locator(".toast", has_text="newer edits")).to_be_visible()
        expect(g.locator(".ed-head .dirty")).to_be_visible(); save(); expect(value).to_have_value("14")
        done("edits made during a save stay unsaved until saved again")
    value.fill("15")
    for suffix in ("CAP", "LIMIT"):
        menu("Properties"); dlg().get_by_label("Name", exact=True).fill(f"{tag}_{suffix}"); press("Save")
        expect(g.locator(".stage .kv code")).to_have_text(f"cons!{tag}_{suffix}")
        expect(value).to_have_value("15"); expect(g.locator(".ed-head .dirty")).to_be_visible()
    save(); expect(value).to_have_value("15"); done("renaming updates the constant reference without losing edits")
    create("Site", f"{tag} Site"); button("Add Page").click(); dlg().get_by_label("Type").select_option("recordType"); dlg().get_by_label("Title").fill("Jobs"); expect(dlg().get_by_label("Web Address Identifier")).to_have_value("jobs"); dlg().get_by_label("Content").select_option(label=f"{tag} Job"); button("Change", dlg()).click(); dlg().get_by_role("button", name="star").click(); dlg().get_by_label("Width").select_option("FULL"); press("Add")
    g.locator(".card-row .grow", has_text="Jobs").click()
    dlg().get_by_label("Type").select_option("interface")
    expect(dlg().get_by_label("Content").locator("option:checked")).not_to_have_text("Missing object")
    press("Cancel"); done("changing page type selects content of the new type")
    button("Add Page Group").click(); dlg().get_by_label("Title").fill("More"); press("Add"); g.get_by_role("button", name="Add page to More").click(); dlg().get_by_label("Type").select_option("interface"); dlg().get_by_label("Title").fill("Form"); dlg().get_by_label("Content").select_option(label=f"{tag}_Form"); press("Add"); expect(g.locator(".brand-box nav")).to_contain_text("More")
    button("Mercury").click(); button("Rounded").first.click(); fill(g.get_by_label("Accent Color", exact=True), "#1B7F5C"); expect(g.locator(".brand-box .s-mercury")).to_be_visible(); shot(g, "designer-site"); save(); expect(g.locator(".cards > li:not(.add)")).to_have_count(3)
    g.goto(url + "/suite/"); g.get_by_role("link", name=f"{tag} Site").click(); expect(g.locator(".site-bar nav a[aria-current] .icon")).to_be_visible(); assert "#1b7f5c" in g.locator(".site-root").get_attribute("style").lower()
    g.locator(".site-bar nav").get_by_role("button", name="More").click(); g.get_by_role("menuitem", name="Form").click(); expect(g.get_by_text("A \"quoted\" é")).to_be_visible(); shot(g, "site-mercury"); done("a site gets pages, a page group and branding, and people can open it")
    g.goto(app); g.goto(url + g.get_by_role("link", name=f"{tag} Site", exact=True).get_attribute("href")); button("Sidebar").click(); save(); expect(g.locator(".acc input").first).to_be_attached(); g.goto(url + g.evaluate("'/suite/sites/' + document.querySelector('.acc input[value], .acc input').closest('.pane').querySelectorAll('input')[1].value")); expect(g.locator(".s-side nav")).to_be_visible(); shot(g, "site-sidebar"); done("its pages can be in a sidebar")

    # The grid, and going straight to an object
    g.goto(app); g.locator(".filters label", has_text="Interface").locator("input").check(); expect(g.locator(".objects tbody tr")).to_have_count(2); button("Clear Filters").click(); button("Unreferenced Objects").click(); expect(g.get_by_role("link", name=f"{tag}_Level")).to_be_visible(); expect(g.get_by_role("link", name=f"{tag}_Twice", exact=True)).to_have_count(0); button("All Objects").click()
    pick = lambda n: g.get_by_label(f"Select {tag}_{n}", exact=True).check()
    pick("LIMIT"); expect(g.get_by_text("1 selected")).to_be_visible(); shot(g, "designer-grid"); button("Dependents").click(); expect(dlg()).to_contain_text("Dependents (0)"); g.keyboard.press("Escape"); button("More").click(); g.get_by_role("menuitem", name="Apply Tags").click(); button("Deprecated", dlg()).click(); press("Apply"); expect(g.locator(".tag-mark", has_text="Deprecated")).to_be_visible(); done("objects are filtered, checked for use and tagged")

    # A package, what it lacks, and the rest of the workspace
    g.reload(); pick("JobForm"); button("Add to Package").click(); g.get_by_role("menuitem", name="New package…").click(); dlg().get_by_label("Name", exact=True).fill(f"{tag} release"); press("Create"); expect(g.locator(".objects tbody tr")).to_have_count(1); button("Missing Precedents").click(); expect(dlg()).to_contain_text(f"{tag} Job"); press("Add to package"); expect(g.locator(".objects tbody tr")).not_to_have_count(1); shot(g, "designer-package")
    with g.expect_download() as d: button("Export Package").click()
    assert d.value.suggested_filename.endswith(".zip"); g.get_by_role("link", name="Packages").click(); expect(g.get_by_role("button", name=f"{tag} release")).to_be_visible(); done("a package finds what it lacks, and exports")
    g.get_by_role("link", name="Deploy").click()
    if network:
        checks = []
        g.route("**/studio/apps/*/missing", lambda r: checks.append(r))
        g.route("**/studio/packages/*/missing", lambda r: r.fulfill(json=[]))
        with g.expect_request("**/studio/apps/*/missing"): button("Compare and Deploy").click()
        dlg().get_by_label("Deploy", exact=True).select_option(label=f"Package {tag} release")
        expect(dlg()).to_contain_text("Everything it needs is included")
        with g.expect_request_finished(lambda r: r.url == checks[0].request.url): checks[0].fulfill(json=[{"name": "App only"}])
        g.evaluate("() => new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)))")
        expect(dlg()).to_contain_text("Everything it needs is included")
        g.unroute("**/studio/apps/*/missing"); g.unroute("**/studio/packages/*/missing")
        press("Cancel"); done("a slow application check cannot replace the package result")
        def many_findings(route):
            data = route.fetch().json()
            data["findings"] = [dict(data["findings"][0], text=f"Finding {i}") for i in range(1, 302)]
            route.fulfill(json=data)
        g.route("**/studio/health?app=*", many_findings)
        g.get_by_role("link", name="Monitor").click()
        expect(g.locator(".block tbody tr")).to_have_count(300)
        button("Show more guidance").click(); expect(g.get_by_text("Finding 301", exact=True)).to_be_visible()
        expect(button("Show more guidance")).to_have_count(0); done("guidance beyond row 300 is reachable")
    if network: g.unroute("**/studio/health?app=*")
    else: g.get_by_role("link", name="Monitor").click()
    g.reload(); expect(g.get_by_text("Design Guidance")).to_be_visible(); shot(g, "designer-health"); button("Process Activity").last.click(); expect(g.locator(".dz-scroll tbody tr").first).to_contain_text("Completed"); button("Process Model Metrics").click(); expect(g.get_by_role("link", name=f"{tag} Flow")).to_be_visible(); button("Record Types").last.click(); expect(g.get_by_role("link", name=f"{tag} Job")).to_be_visible(); done("monitoring shows guidance, processes and tables")
    button("Response Times").click()
    expect(g.locator(".dz-scroll time")).to_have_count(6)
    if network: expect(g.locator(".dz-scroll tbody tr").first).to_contain_text("ms")
    button("Health Dashboard").click()
    gear = lambda n: (button("Application settings").click(), g.get_by_role("menuitem", name=re.compile("^" + n)).click()); gear("Application Documentation"); button("Add Link", dlg()).click(); dlg().get_by_label("Name 1").fill("Plan"); dlg().get_by_label("Link 1").fill("https://example.com/plan"); press("Save"); g.wait_for_timeout(300); g.get_by_role("link", name="Explore").click(); expect(g.get_by_role("link", name="Plan")).to_be_visible(); shot(g, "designer-explored"); gear("Security Summary"); expect(dlg()).to_contain_text(f"{tag} Job"); g.keyboard.press("Escape"); gear("Manage Test Cases"); button("Run All", dlg()).click(); expect(dlg()).to_contain_text("1 of 2 passed"); g.keyboard.press("Escape"); done("an application lists its documents, security and test results")
    g.keyboard.press("Control+k"); dlg().get_by_label("Find an object").fill(f"{tag}_lim"); g.keyboard.press("Enter"); expect(g.locator(".ed-head h1")).to_have_text(f"{tag}_LIMIT"); done("an object is found by name")
