"""Builds a small application in Studio with a real browser, as a designer. Used by browser.py."""
import re
from playwright.sync_api import expect


def studio(g, url, tag, shot, done):
    dlg = lambda: g.locator("dialog[open]").last
    button = lambda n, within=None: (within or g).get_by_role("button", name=n, exact=True)
    press = lambda n: button(n, dlg()).click()
    code = lambda: g.evaluate("window.getSelection, document.querySelector('.code-pane textarea, .stage.flat textarea')?.value")
    def save():
        button("Save").click(); expect(g.locator(".ed-head .saved")).to_be_visible(); g.reload(); expect(g.locator(".ed-head h1")).to_be_visible()
    def fill(box, text): box.fill(text); g.keyboard.press("Tab")
    def create(kind, name, **fields):
        g.goto(app); button("New").click(); dlg().get_by_role("button", name=re.compile("^" + kind)).click(); dlg().get_by_label("Name", exact=True).fill(name)
        for k, v in fields.items():
            e = dlg().get_by_label(k.replace("_", " ")); e.select_option(label=v) if e.evaluate("e => e.tagName") == "SELECT" else e.fill(v)
        press("Create"); expect(g.locator(".ed-head h1")).to_have_text(name)
        return g.url.split("/")[-1]
    canvas = g.locator(".canvas"); pal = lambda n: g.locator(".tiles2 button", has_text=re.compile(f"^{n}$")).first; field = lambda n: canvas.locator(f"[data-t={n}]")
    prop = lambda k: g.locator(f".prop[data-k={k}]")

    # An application, and data for it
    g.goto(url + "/suite/studio"); button("New application").click(); dlg().get_by_label("Name", exact=True).fill(f"App {tag}"); dlg().get_by_label("Prefix").fill(tag); press("Create")
    expect(g.get_by_role("heading", name=f"App {tag}")).to_be_visible(); app = g.url; shot(g, "studio-build"); done("an application starts with its own rule folder")
    create("Record type", f"{tag} Job"); press_new = lambda: g.get_by_role("button", name="New field").click()
    press_new(); dlg().get_by_label("Display name").fill("Due date"); dlg().get_by_label("Type").select_option("Date"); expect(dlg().get_by_label("Name", exact=True)).to_have_value("dueDate"); press("Add")
    expect(g.locator(".studio table tbody tr").first).to_be_visible(); button("Save").click(); expect(g.locator(".ed-head .saved")).to_have_text("Version 2"); expect(g.get_by_text("due_date").or_(g.locator("code", has_text=re.compile("^dueDate$")))).to_be_visible()
    g.locator(".rail.in").get_by_role("button", name="Data preview").click(); expect(g.get_by_text("There are no records yet")).to_be_visible(); expect(g.get_by_text("0 records in all")).to_be_visible(); shot(g, "studio-record"); done("a record type gains a field, and its table follows")

    g.goto(url + "/suite/studio"); g.get_by_role("link", name="Equipment Requests").click(); g.get_by_role("link", name="EQ Category", exact=True).click(); g.locator(".rail.in").get_by_role("button", name="Data preview").click(); total = g.get_by_text(re.compile(r"^\d+ records? in all$")); expect(total).to_be_visible()
    n = int(total.inner_text().split()[0]); assert n > 1; expect(g.locator(".stage tbody tr")).to_have_count(min(n, 50)); done("the data preview shows every record")

    # Interface: template, palette, moving, settings, undo
    create("Interface", f"{tag}_Form"); button("Simple form").count(); g.locator(".templates").get_by_role("button", name=re.compile("^Simple form")).click(); expect(field("textField")).to_be_visible()
    field("textField").click(); fill(prop("label").locator("input"), 'A "quoted" é'); expect(canvas.get_by_text('A "quoted" é')).to_be_visible()
    pal("Paragraph").click(); expect(field("paragraphField")).to_be_visible(); pal("Columns").drag_to(field("textField"), target_position={"x": 60, "y": 3}); expect(field("columnLayout")).to_have_count(2)
    field("paragraphField").drag_to(field("columnLayout").first); expect(field("columnLayout").first.locator("[data-t=paragraphField]")).to_be_visible(); done("components are added, and dragged into columns")
    g.keyboard.press("Control+z"); expect(field("columnLayout").first.locator("[data-t=paragraphField]")).to_have_count(0); g.keyboard.press("Control+Shift+z"); expect(field("columnLayout").first.locator("[data-t=paragraphField]")).to_be_visible()
    g.keyboard.press("Control+d"); expect(field("paragraphField")).to_have_count(2); g.keyboard.press("Delete"); expect(field("paragraphField")).to_have_count(1); done("undo, redo, duplicate and delete work from the keyboard")
    g.get_by_role("button", name="Add rule input").click(); dlg().get_by_label("Name", exact=True).fill("title"); press("Add"); field("textField").click(); prop("value").get_by_role("button", name=re.compile("^Use a variable")).click(); g.get_by_role("menuitem", name="ri!title").click()
    expect(prop("value").locator("textarea")).to_have_value("ri!title"); expect(prop("saveInto").locator("textarea")).to_have_value("ri!title")
    button("Test").click(); dlg().get_by_role("textbox", name="Test value for title").fill('"Hello"'); press("Test"); expect(canvas.locator("input").first).to_have_value("Hello"); expect(g.get_by_role("button", name="Value of title")).to_have_text("Hello")
    g.get_by_role("button", name="Add local variable").click(); dlg().get_by_label("Name", exact=True).fill("extra"); dlg().locator("textarea").fill("1 + 2"); press("Add"); expect(g.get_by_role("button", name="Value of extra")).to_have_text("3"); shot(g, "studio-interface"); done("inputs and variables show their values")
    button("Preview").click(); canvas.locator("input").first.fill("Typed"); g.keyboard.press("Tab"); expect(g.get_by_role("button", name="Value of title")).to_have_text("Typed"); button("Preview").click()
    g.get_by_label("Preview width").select_option(label="Phone"); assert canvas.bounding_box()["width"] < 400; g.get_by_label("Preview width").select_option(label="Fit")
    button("Structure").click(); expect(g.locator(".tree-name", has_text="Columns")).to_be_visible(); button("Components").click()
    button("Expression").click(); box = g.locator(".code-pane textarea"); box.focus(); g.keyboard.press("Control+a"); good = box.input_value(); g.keyboard.type("a!textFi"); expect(g.locator(".suggest [role=option]").first).to_contain_text("a!textField"); g.keyboard.press("Escape"); g.keyboard.type("("); expect(g.locator(".stage .notice")).to_contain_text("can’t be shown"); shot(g, "studio-mistake")
    box.fill(good); expect(field("paragraphField")).to_be_visible(); button("Design").click(); save(); expect(field("paragraphField")).to_be_visible(); done("an interface is saved and opens again")
    create("Interface", f"{tag}_JobForm"); g.locator(".templates").get_by_role("button", name=re.compile("^From a record type")).click(); dlg().get_by_role("button", name=re.compile(f"^{tag} Job")).click(); press("Build"); expect(field("dateField")).to_be_visible(); expect(canvas.get_by_text("Title", exact=True)).to_be_visible()
    for n in ("Number cards", "Title with a button"): button("Patterns").click(); g.locator(".pal button", has_text=n).click()
    expect(canvas.get_by_text("118")).to_be_visible(); shot(g, "studio-from-record"); save(); done("a form is built from a record type, with patterns added")

    # Rule with test cases
    rule = create("Expression rule", f"{tag}_Double"); g.get_by_role("button", name="Add rule input").click(); dlg().get_by_label("Name", exact=True).fill("n"); dlg().get_by_label("Type", exact=True).select_option("Integer"); press("Add")
    g.locator(".stage textarea").fill("ri!n * 2"); g.get_by_role("textbox", name="Test value for n").fill("21"); button("Test", g.locator(".ed-tools")).click(); expect(g.locator(".result .out")).to_have_text("42")
    button("Test cases").click(); button("New test case").click(); dlg().get_by_label("Name", exact=True).fill("doubles"); dlg().get_by_label("Passes when").select_option("output"); dlg().get_by_role("textbox", name="Check").fill("42"); press("Save"); button("New test case").click(); dlg().get_by_label("Name", exact=True).fill("wrong"); dlg().get_by_label("Passes when").select_option("expression"); dlg().get_by_role("textbox", name="Check").fill("test!output > 100"); press("Save")
    button("Run all").click(); expect(g.get_by_text("Passed", exact=True)).to_be_visible(); expect(g.get_by_text("Failed", exact=True)).to_be_visible(); shot(g, "studio-rule"); save(); done("a rule is tested with saved cases")
    g.locator(".stage textarea").fill("ri!n * 3"); button("Save").click(); expect(g.locator(".ed-head .saved")).to_have_text("Version 3")
    menu = lambda n: (g.get_by_role("button", name="Object settings").click(), g.get_by_role("menuitem", name=re.compile("^" + n)).click())
    menu("Versions"); button("Compare", dlg()).click(); expect(dlg().locator(".diff .add")).to_have_text("+ ri!n * 3"); expect(dlg().locator(".diff .del")).to_have_text("- ri!n * 2"); shot(g, "studio-versions"); dlg().get_by_role("row", name=re.compile("^2 ")).get_by_role("button", name="Restore").click(); press("Restore"); expect(g.locator(".stage textarea")).to_have_value("ri!n * 2"); done("versions are compared and restored")
    menu("Properties"); dlg().get_by_label("Name", exact=True).fill(f"{tag}_Twice"); press("Save"); expect(g.locator(".ed-head h1")).to_have_text(f"{tag}_Twice"); menu("Duplicate"); press("Duplicate"); expect(g.locator(".ed-head h1")).to_have_text(f"{tag}_Twice_copy"); menu("Delete"); press("Delete"); expect(g.locator(".objects")).to_be_visible(); expect(g.get_by_role("link", name=f"{tag}_Twice_copy")).to_have_count(0)
    g.goto(url + "/suite/studio/deleted"); g.get_by_role("row", name=re.compile(f"{tag}_Twice_copy")).get_by_role("button", name="Restore").click(); dlg().get_by_label("Add it to").select_option(label=f"App {tag}"); press("Restore"); expect(g.get_by_role("row", name=re.compile(f"{tag}_Twice_copy"))).to_have_count(0); done("objects are renamed, duplicated, deleted and brought back")

    # Decision
    create("Decision", f"{tag}_Level"); button("Add row").click()
    g.get_by_role("columnheader").get_by_role("button", name=re.compile("Text|Integer")).first.click(); dlg().get_by_label("Name", exact=True).fill("cost"); dlg().get_by_label("Type").select_option("Integer"); press("Done")
    g.get_by_label("Row 1, cost, comparison").select_option("GREATER_THAN"); fill(g.get_by_label("Row 1, cost", exact=True), "1000"); out = g.locator("tbody td.outp input"); fill(out.first, "director"); fill(g.locator("tr.else td.outp input").first, "manager")
    g.get_by_role("textbox", name="Test value for cost").fill("5000"); button("Test", g.locator(".ed-tools")).click(); expect(g.locator(".pane dd")).to_contain_text("director"); g.get_by_role("textbox", name="Test value for cost").fill("10"); button("Test", g.locator(".ed-tools")).click(); expect(g.locator(".pane dd")).to_contain_text("manager"); shot(g, "studio-decision"); save(); expect(g.get_by_label("Row 1, cost", exact=True)).to_have_value("1000"); done("a decision table is filled in, tested and saved")

    # Connected system and integration
    create("Connected system", f"{tag} Server", Base_URL="http://localhost:8080"); g.get_by_label("Method").select_option("key"); g.get_by_label("Key", exact=True).fill("s3cret"); button("Save").click(); expect(g.get_by_text("Stored encrypted. It can’t be read back")).to_be_visible(); assert "s3cret" not in g.content(); shot(g, "studio-connected"); done("a connected system keeps its key hidden")
    create("Integration", f"{tag}_Ping", Connected_system=f"{tag} Server"); g.get_by_label("Relative path", exact=True).fill("/suite/api/me"); button("Add parameter").click(); g.get_by_label("Parameter name").fill("q"); g.get_by_label("Parameter value", exact=True).fill("1"); button("Send test request").click(); expect(g.locator(".pane .up, .pane .down, .pane .notice.bad").first).to_be_visible(); shot(g, "studio-integration"); save(); expect(g.get_by_label("Parameter name")).to_have_value("q"); done("an integration is described, and reports what happened")

    # Process
    create("Process model", f"{tag} Flow"); expect(g.locator(".node")).to_have_count(2); g.locator(".node").first.click(); step = lambda n: g.locator(".pane .pal button", has_text=n).first
    step("Script task").click(); expect(g.locator(".node")).to_have_count(3); g.locator(".node.on").dblclick(); expect(dlg()).to_be_visible(); button("General", dlg()).click(); dlg().get_by_label("Name", exact=True).fill("Work it out"); press("Done"); expect(g.locator(".node", has_text="Work it out")).to_be_visible()
    g.get_by_role("button", name="Edit variables").click(); press("Add variable"); dlg().get_by_label("Name", exact=True).fill("total"); dlg().get_by_label("Type", exact=True).select_option("Integer"); press("Add"); press("Done"); expect(g.locator(".pane td", has_text="total")).to_be_visible()
    g.locator(".node", has_text="Work it out").dblclick(); button("Data", dlg()).click(); dlg().get_by_role("button", name="Add value").last.click(); dlg().get_by_label("Variable").select_option("total"); dlg().get_by_label("Value", exact=True).fill(f"rule!{tag}_Twice(n: 4)"); shot(g, "studio-step"); press("Done"); expect(g.locator(".flow")).to_have_count(2)
    step("XOR gateway").click(); g.keyboard.press("Escape"); g.get_by_role("button", name="Check").click(); expect(g.locator(".issues")).to_contain_text("no path for when no condition is true"); g.locator(".modeler").focus(); g.keyboard.press("Control+z"); expect(g.locator(".node")).to_have_count(3); expect(g.locator(".issues")).to_contain_text("No problems")
    button("Save").click(); expect(g.locator(".ed-head .saved")).to_be_visible(); button("Start to test").click(); press("Start"); expect(g.locator(".pane .up")).to_have_text("Completed"); expect(g.locator(".pane .val").first).to_have_text("8"); expect(g.locator(".node.done")).to_have_count(3); shot(g, "studio-process"); g.reload(); expect(g.locator(".node")).to_have_count(3); done("a process is drawn, checked, saved and watched while it runs")

    # Constant and site
    create("Constant", f"{tag}_LIMIT", Type="Integer"); g.get_by_label("Value", exact=True).fill("12"); save(); expect(g.get_by_label("Value", exact=True)).to_have_value("12")
    create("Site", f"{tag} Site"); button("Add page").click(); dlg().get_by_role("button", name=re.compile(f"^{tag} Job")).click(); button("Change").click(); dlg().get_by_role("button", name="star").click(); g.get_by_label("Width").select_option("FULL"); g.locator(".pal button", has_text="Address and colours").click(); fill(g.get_by_label("Accent colour", exact=True), "#1B7F5C"); shot(g, "studio-site"); save(); expect(g.locator(".items.pages li")).to_have_count(1)
    g.goto(url + "/suite/"); g.get_by_role("link", name=f"{tag} Site").click(); expect(g.locator(".top nav a[aria-current] .icon")).to_be_visible(); assert "#1b7f5c" in g.locator("#app > div").get_attribute("style").lower(); done("a site gets a page, an icon and a colour, and people can open it")

    # The grid, and going straight to an object
    g.goto(app); g.locator(".filters label", has_text="Interface").locator("input").check(); expect(g.locator(".objects tbody tr")).to_have_count(2); button("Show all types").click(); button("Unreferenced").click(); expect(g.get_by_role("link", name=f"{tag}_Level")).to_be_visible(); expect(g.get_by_role("link", name=f"{tag}_Twice", exact=True)).to_have_count(0); button("All objects").click()
    g.get_by_label(f"Select {tag}_LIMIT").check(); expect(g.get_by_text("1 selected")).to_be_visible(); shot(g, "studio-grid"); button("Where used").click(); expect(dlg()).to_contain_text("Used by (0)"); g.keyboard.press("Escape")
    g.keyboard.press("Control+k"); dlg().get_by_label("Find an object").fill(f"{tag}_lim"); g.keyboard.press("Enter"); expect(g.locator(".ed-head h1")).to_have_text(f"{tag}_LIMIT"); done("objects are filtered, checked for use, and found by name")
