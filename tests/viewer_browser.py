"""Spreadsheet and Word previews in the document viewer, with small synthetic responses."""
from playwright.sync_api import expect


def spreadsheet_viewer(g, url):
    book = {"#t": "documentViewerField", "#id": "book", "label": "Budget", "document": "b1"}
    late = []

    def screen(route):
        route.fulfill(json=dict(ui=[book], title="Budget", record=None, screen="book", revision=0))

    def document(route):
        query = route.request.url.split("?", 1)[1]
        if query == "preview=card":
            return route.fulfill(json=dict(name="budget", ext="xlsx", size=2048))
        tab = int(query.rsplit("=", 1)[1])
        sheets = ["Plan", "Costs", "Empty", "Broken"]
        answer = [
            dict(rows=[["Item", "Cost"], ["<b>Lamp</b>", "2.50"]] * 40, total=900, more=True, wide=False),
            dict(rows=[[f"C{i} " + "wide " * 6 for i in range(50)]], total=1, more=False, wide=True),
            dict(rows=[], total=0, more=False, wide=False), None][tab]
        if answer is None:
            return route.fulfill(json=dict(note="Invalid worksheet. Download the file to open it."))
        if late and tab == 1:
            late.append(lambda: route.fulfill(json=dict(answer, sheets=sheets, tab=tab)))
            return
        route.fulfill(json=dict(answer, sheets=sheets, tab=tab))

    g.route("**/api/screen", screen)
    g.route("**/api/documents/b1?*", document)
    size = g.viewport_size
    for width in (1400, 390):
        g.set_viewport_size(dict(width=width, height=844))
        late.clear()
        g.goto(url + "/suite/reports/budget")
        shown = g.locator(".sheet-preview")
        expect(shown.get_by_text("<b>Lamp</b>").first).to_be_visible()
        expect(shown.get_by_text("Shows the first 80 rows of 900.")).to_be_visible()
        shown.get_by_role("button", name="Costs").click()
        expect(shown.get_by_role("button", name="Costs")).to_be_focused()
        expect(shown.get_by_text("Shows the first 50 columns.")).to_be_visible()
        assert g.evaluate("document.documentElement.scrollWidth <= innerWidth"), "The sheet scrolls, not the page"
        # A slow sheet must not replace the one chosen after it
        late.append(None)
        with g.expect_request("**/documents/b1?preview=sheet&tab=1"):
            shown.get_by_role("button", name="Costs").click()
        shown.get_by_role("button", name="Empty").click()
        expect(shown.get_by_text("This sheet is empty")).to_be_visible()
        late[1]()
        g.wait_for_timeout(200)
        expect(shown.get_by_text("This sheet is empty")).to_be_visible()
        shown.get_by_role("button", name="Broken").click()
        expect(shown.get_by_text("Download the file to open it.")).to_be_visible()
        expect(g.get_by_role("link", name="Download document")).to_be_visible()
    g.set_viewport_size(size)
    g.unroute("**/api/screen", screen)
    g.unroute("**/api/documents/b1?*", document)


def word_viewer(g, url):
    book = {"#t": "documentViewerField", "#id": "word", "label": "Notes", "document": "w1"}

    def screen(route):
        route.fulfill(json=dict(ui=[book], title="Notes", record=None, screen="word", revision=0))

    def document(route):
        if route.request.url.endswith("preview=card"):
            return route.fulfill(json=dict(name="notes", ext="docx", size=2048))
        assert route.request.url.endswith("preview=word")
        cell = [dict(runs=[dict(text="unbroken"*20)])]
        route.fulfill(json=dict(header="TEST ONLY", more=True, blocks=[
            dict(heading=2, runs=[dict(text="Title")]),
            dict(runs=[dict(text="<img src=x>", bold=True, italic=True)]),
            dict(list="bullet", runs=[dict(text="First")]),
            dict(list="number", runs=[dict(text="Next")]),
            dict(page=True), dict(rows=[[cell]*12])]))

    g.route("**/api/screen", screen)
    g.route("**/api/documents/w1?*", document)
    size = g.viewport_size
    for width in (1400, 360):
        g.set_viewport_size(dict(width=width, height=844))
        g.goto(url + "/suite/reports/notes")
        shown = g.locator(".word-preview")
        expect(shown.locator(".word-header:first-child")).to_have_text("TEST ONLY")
        expect(shown.locator("h2")).to_have_text("Title")
        expect(shown.locator("strong em")).to_have_text("<img src=x>")
        expect(shown.locator("img,iframe")).to_have_count(0)
        expect(shown.locator("ul li")).to_have_text("First")
        expect(shown.locator("ol li")).to_have_text("Next")
        expect(shown.locator("hr")).to_have_count(1)
        expect(shown.locator("td")).to_have_count(12)
        expect(shown.get_by_text("Preview shortened.", exact=False)).to_be_visible()
        assert g.evaluate("document.documentElement.scrollWidth <= innerWidth")
        if width == 360:
            assert shown.locator(".scroll").evaluate("el => el.scrollWidth > el.clientWidth")
    g.set_viewport_size(size)
    g.unroute("**/api/screen", screen)
    g.unroute("**/api/documents/w1?*", document)
