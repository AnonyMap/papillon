"""Drive a signed-in clerk against e2e's AI-off and fake OpenAI nodes."""
from pathlib import Path
import sys
from terms import defaults
from playwright.sync_api import expect, sync_playwright


def intake(browser, url, sample, output, ai):
    page = browser.new_page(viewport={"width": 1200, "height": 740})
    page.set_default_timeout(10000)
    page.goto(url + "/suite/")
    page.get_by_label("Username").fill("ellis")
    page.get_by_label("Password").fill("papillon-demo")
    page.get_by_role("button", name="Sign in").click()
    try: expect(page.get_by_role("heading", name="Home")).to_be_visible()
    except AssertionError as e: raise AssertionError("Sign-in ended on: " + page.locator("body").inner_text()[:500]) from e
    page.goto(url + "/suite/sites/ledger")
    page.locator('input[type=file]').set_input_files(str(sample))
    suggest = page.get_by_role("button", name="Suggest fields")
    suggest.click()
    expect(page.get_by_text("AI suggestions ready" if ai else "AI is off", exact=False)).to_be_visible()
    supplier, number, total = [page.get_by_label(s) for s in ("Supplier", "Invoice number", "Total due")]
    for field, value in zip((supplier, number, total), ("Juniper Paper", "JP-042", "645.00")):
        expect(field).to_have_value(value if ai else "")
    page.screenshot(path=f"{output}/invoice-{'review' if ai else 'manual'}.png")
    if not ai:
        supplier.fill("Lake Street Bindery")
        number.fill("LB-207")
    total.fill("invalid")
    total.press("Tab")
    expect(suggest).to_be_disabled()
    submit = page.get_by_role("button", name="Submit invoice")
    submit.click()
    expect(page.get_by_text("Use dollars and cents", exact=False)).to_be_visible()
    total.fill("64.50" if ai else "112.75")
    total.press("Tab")
    submit.click()
    expect(page.get_by_text("Sent", exact=True)).to_be_visible()
    expect(supplier).to_have_value("")
    page.close()


def draft(browser, url, samples, ai):
    g = browser.new_page()
    g.set_default_timeout(10000)
    g.add_init_script("window.open = () => null")
    g.goto(url + "/suite/design")
    g.get_by_label("Username").fill("drafter")
    g.get_by_label("Password").fill("papillon-demo")
    dialog = g.locator("dialog[open]").last

    def click(name, scope=None):
        (scope or g).get_by_role("button", name=name, exact=True).click()

    click("Sign in")
    click("New Application")
    prefix = "VIS" if ai else "OFF"
    dialog.get_by_label("Name", exact=True).fill(prefix + " Forms")
    dialog.get_by_label("Prefix").fill(prefix)
    click("Create", dialog)
    expect(dialog).to_contain_text("Process Models")
    dialog.get_by_role("button", name="Close").first.click()
    g.get_by_role("link", name="Build").click()
    click("New")
    g.get_by_role("menuitem", name="Interface", exact=True).click()
    dialog.get_by_label("Name", exact=True).fill(prefix + "_Intake")
    click("Create", dialog)
    g.locator(".templates button", has_text="Simple form").first.click()
    click("Expression mode")
    editor = g.locator(".code-pane textarea")
    assistant = defaults(g, url)["assistant"]
    original = editor.input_value()
    click(assistant)
    if not ai:
        expect(dialog).to_contain_text(assistant + " is turned off")
        g.context.close()
        return
    file = dialog.locator("input[type=file]")
    preview = dialog.get_by_alt_text("Form preview")
    file.set_input_files(samples / "JP-042.png")
    expect(preview).to_be_visible()
    click("Remove", dialog)
    expect(preview).to_have_count(0)
    expect(file).to_have_value("")
    click("Cancel", dialog)
    expect(editor).to_have_value(original)
    click(assistant)
    dialog.get_by_label("What should it do?").fill("Make a form")
    file.set_input_files(samples / "LB-207.pdf")
    expect(dialog.get_by_text("LB-207.pdf", exact=True)).to_be_visible()
    expect(preview).to_have_count(0)
    click("Draft", dialog)
    expect(dialog).to_contain_text("not PDF files")
    file.set_input_files(samples / "JP-042.png")
    expect(dialog.get_by_text("JP-042.png", exact=True)).to_be_visible()
    click("Draft", dialog)
    expect(dialog.locator("pre")).to_contain_text('label: "Name"')
    expect(editor).to_have_value(original)
    click("Use this draft", dialog)
    expect(editor).to_have_value('a!textField(\n  label: "Name"\n)')
    g.context.close()


def repair_brief():
    """Minimal Word package with a forced page break between intake and reporting."""
    from io import BytesIO
    from zipfile import ZipFile
    doc = BytesIO()
    with ZipFile(doc, "w") as z:
        z.writestr("[Content_Types].xml", """<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
          <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
          <Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
        </Types>""")
        z.writestr("_rels/.rels", """<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
          <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/>
        </Relationships>""")
        z.writestr("word/document.xml", """<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
          <w:body>
            <w:p><w:r><w:t>Repair intake</w:t></w:r></w:p>
            <w:p><w:r><w:t>Collect the ticket title, area, estimate, urgency and due date. Include Workshop as a sample area.</w:t></w:r></w:p>
            <w:p><w:r><w:br w:type="page"/><w:t>Repair reporting</w:t></w:r></w:p>
            <w:p><w:r><w:t>List all tickets and show a dashboard with ticket totals.</w:t></w:r></w:p>
          </w:body>
        </w:document>""")
    return dict(name="repairs.docx", mimeType="application/vnd.openxmlformats-officedocument.wordprocessingml.document",
                buffer=doc.getvalue())


def app_planner(browser, url):
    page = browser.new_page()
    page.goto(url + "/suite/design")
    page.get_by_label("Username").fill("planner")
    page.get_by_label("Password").fill("papillon-demo")
    dialog = page.locator("dialog[open]").last

    def click(name, scope=dialog):
        scope.get_by_role("button", name=name, exact=True).click()

    click("Sign in", page)
    click("New Application", page)
    click("Describe it")
    dialog.get_by_label("Describe your application").fill("Build the repair brief")
    dialog.locator("input[type=file]").set_input_files(repair_brief())
    click("Draft plan")
    expect(dialog.get_by_label("Application name")).to_have_value("Workshop Desk")
    builds = []
    page.on("request", lambda req: builds.append(req.url) if req.url.endswith("/build") and req.method == "POST" else None)
    click("Review build")
    expect(dialog).to_have_accessible_name("Review before building")
    expect(dialog).to_contain_text("WDX Ticket.areaId → new record WDX Area")
    expect(dialog).to_contain_text("WDX Area · 2 fields including id · 1 sample row")
    click("Back to plan")
    assert not builds
    click("Records")
    ticket = dialog.get_by_label("Record name").last
    expect(ticket).to_have_value("Ticket")
    ticket.fill("Job")
    ticket.press("Tab")
    click("Save and close")
    page.reload()
    labels = defaults(page, url)
    click("New Application", page)
    click("Describe it")
    click("Resume draft · Workshop Desk")
    click("Pages")
    expect(dialog.get_by_label("Target").first.locator("option:checked")).to_have_text("Job")
    click("Revisions")
    dialog.get_by_label("Revision instructions").fill("Review the brief")
    file = dialog.locator("input[type=file]")
    file.set_input_files(dict(name="large.png",mimeType="image/png",buffer=bytes((5<<20)+1)))
    click("Ask the " + labels["appPlanner"] + " to revise")
    expect(dialog.get_by_role("status")).to_contain_text("5 MiB")
    file.set_input_files(Path("/samples") / "JP-042.png")
    click("Ask the " + labels["appPlanner"] + " to revise")
    expect(dialog).to_have_accessible_name("Review revision")
    for title in ["Renamed title → summary", "Removed due", "Added owner", "Removed Overview"]:
        card = dialog.locator(".plan-card").filter(has_text=title)
        expect(card).to_be_visible()
        if title != "Added owner":
            card.get_by_label("Keep my version").check()
    click("Accept revision")
    click("Records")
    expect(dialog.get_by_label("Field", exact=True).nth(1)).to_have_value("owner")
    expect(dialog.get_by_label("Field", exact=True).nth(2)).to_have_value("title")
    expect(dialog.get_by_label("Field", exact=True).last).to_have_value("due")
    click("Review build")
    expect(dialog).to_contain_text("WDX Job.areaId → new record WDX Area")
    expect(dialog).not_to_contain_text("WDX Ticket")
    click("Build it")
    expect(page.get_by_text("Explore Your Application")).to_be_visible()
    click("Add with the " + labels["appPlanner"], page)
    expect(dialog).to_contain_text("WDX Job")
    expect(dialog).to_contain_text("areaIdRecord")
    dialog.get_by_label("Describe your application").fill("Add a maintenance log")
    click("Draft plan")
    expect(dialog.get_by_label("Application name")).to_have_count(0)
    click("Records")
    expect(dialog.get_by_label("Record name")).to_have_count(1)
    expect(dialog.get_by_label("Record name")).to_have_value("Log")
    expect(dialog.get_by_label("References")).to_have_value("WDX Area")
    click("Review build")
    expect(dialog).to_contain_text("WDX Log.areaId → existing record WDX Area")
    expect(dialog).not_to_contain_text("New site")
    click("Back to plan")
    click("Pages")
    for label,kind,target in [("Browse","list","WDX Area"),("Request","form","WDX Request Repair")]:
        click("Add page")
        dialog.get_by_label("Page name").last.fill(label)
        dialog.get_by_label("Page type").last.select_option(kind)
        dialog.get_by_label("Target").last.select_option(target)
    click("Review build")
    expect(dialog).to_contain_text("Browse (list) → WDX Area")
    expect(dialog).to_contain_text("Request (form) → WDX Request Repair")
    click("Build it")
    expect(dialog).to_have_count(0)
    assert len(builds) == 2, builds
    page.get_by_role("link", name="Build").click()
    expect(page.get_by_role("cell", name="WDX Log", exact=True)).to_be_visible()
    expect(page.get_by_role("cell", name="WDX Job", exact=True)).to_be_visible()
    page.context.close()


def review_extension(browser, url, app):
    page = browser.new_page()
    page.goto(url + "/suite/design")
    page.get_by_label("Username").fill("drafter")
    page.get_by_label("Password").fill("papillon-demo")
    page.get_by_role("button", name="Sign in").click()
    expect(page.get_by_role("button", name="New Application")).to_be_visible()
    page.goto(url + "/suite/design/app/" + app)
    page.get_by_role("button", name="Add with the ").click()
    dialog = page.locator("dialog[open]").last
    press = lambda name: dialog.get_by_role("button", name=name, exact=True).click()
    expect(dialog).to_contain_text("summary trimmed")
    expect(dialog).to_contain_text("3D Parts · DP")
    dialog.get_by_label("Describe your application").fill("Route part orders")
    dialog.locator("input[type=file]").set_input_files(Path("/samples") / "JP-042.png")
    press("Draft plan")
    press("Review build")
    expect(dialog).to_contain_text("DP Order Part / Inspect → existing group DP Users")
    expect(dialog).to_contain_text("DP Order.partId → existing record DP Catalog")
    press("Back to plan")
    press("Processes")
    dialog.get_by_label("Persona", exact=True).select_option("DP Administrators")
    press("Review build")
    expect(dialog).to_contain_text("Inspect → existing group DP Administrators")
    expect(dialog).not_to_contain_text("existing group DP Users")
    press("Build it")
    expect(dialog).to_have_count(0)
    page.get_by_role("link", name="Build").click()
    expect(page.get_by_role("cell", name="DP Order", exact=True)).to_be_visible()
    page.context.close()


if __name__ == "__main__":
    with sync_playwright() as p:
        b = p.chromium.launch()
        for ai, filename in enumerate(["LB-207.pdf", "JP-042.png"]):
            intake(b, sys.argv[1 + ai], Path("/samples") / filename, "/out", ai)
        for ai in range(2):
            draft(b, sys.argv[1 + ai], Path("/samples"), ai)
        app_planner(b, sys.argv[2])
        review_extension(b, sys.argv[2], sys.argv[3])
        b.close()
