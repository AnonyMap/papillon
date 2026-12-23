"""Print through the real page routes, with small synthetic screen responses."""
import shutil
import subprocess
from playwright.sync_api import expect


def print_pages(g, url):
    def field(label, value, **kwargs):
        return {"#t":"textField", "#id":label, "label":label, "value":value, **kwargs}

    def screen(route):
        kind = route.request.post_data_json["kind"]
        record = dict(type="paper", actions=[dict(title="Change sheet")],
                      views=[dict(name="Summary", url="summary"), dict(name="Other view", url="other")])
        rows = [[f"START{i:03}", "A long description to fill several lines. " * 4 + f"BOTTOM{i:03}",
                 "unbroken" * 9, f"END{i:03}"] for i in range(42)]
        grid = {"#t":"gridField", "#id":"items", "label":"Deliveries", "height":"SHORT",
                "showSearchBox":True, "showRefreshButton":True, "rows":{"cells":[dict(v=row) for row in rows]},
                "columns":[dict(label=c, width="WIDE", sortKey=c) for c in ("Parcel", "Details", "Tracking number", "Depot")]}
        if kind == "record":
            ui = [field("Record reference", "sample " * 60 + "FinalWord"), field("Owner", "Harper", readOnly=True),
                  {"#t":"gridLayout", "#id":"details", "headerCells":[dict(label="Notes")],
                   "rows":[dict(contents=[{"#t":"paragraphField", "#id":"long", "value":"word " * 80 + "FinalNote"}])]}]
        elif kind == "report":
            ui = [{"#t":"columnsLayout", "columns":[{"#t":"columnLayout", "contents":[grid]}]},
                  {"#t":"buttonWidget", "#id":"save", "label":"Start review"}]
        else:
            assert kind == "recordList"
            ui = [grid]
        route.fulfill(json=dict(ui=ui, title="Sheet 24", record=record if kind != "report" else None,
                                screen="paper", revision=0))

    g.route("**/api/screen", screen)
    for path in ("records/paper/24", "reports/summary", "records/paper"):
        g.goto(url + "/suite/" + path)
        record = path.endswith("/24")
        expect(g.locator(".screen .field").first).to_be_visible()
        if record:
            expect(g.get_by_text("Other view")).to_be_visible()
        else:
            expect(g.locator(".grid-fixed tbody tr")).to_have_count(42)
        if path == "records/paper":
            size = g.viewport_size
            g.set_viewport_size(dict(width=320,height=680))
            head = g.locator(".grid-head").first
            assert head.evaluate("""e => {
                const search = e.querySelector('input[type=search]').getBoundingClientRect();
                const refresh = e.querySelector('[aria-label=Refresh]').getBoundingClientRect();
                return refresh.top < search.bottom && search.top < refresh.bottom && e.scrollWidth <= e.clientWidth;
            }""")
            g.set_viewport_size(size)
        g.emulate_media(media="print")
        expect(g.locator("nav:visible,button:visible,.btn:visible,[role=tablist]:visible")).to_have_count(0)
        if not record:
            assert g.locator(".grid-fixed").evaluate("e => e.scrollWidth <= e.clientWidth && e.scrollHeight <= e.clientHeight")
        pdf = g.pdf(format="A4")
        g.emulate_media(media="screen")
        expect(g.locator(".top")).to_be_visible()
        expect(g.locator(".print-value")).to_have_count(0)
        if shutil.which("pdftotext"):
            text = subprocess.check_output(["pdftotext", "-layout", "-", "-"], input=pdf).decode()
            assert all(t not in text for t in ("Other view", "Change sheet", "Start review", "Export CSV", "Sign out"))
            if record:
                assert all(t in text for t in ("Sheet 24", "FinalWord", "Harper", "Notes", "FinalNote"))
            else:
                pages = [page for page in text.split("\f") if page.strip()]
                assert len(pages) > 1 and all("Parcel" in page and "Depot" in page for page in pages)
                for i in range(42):
                    start, end = f"START{i:03}", f"END{i:03}"
                    assert text.count(start) == text.count(end) == 1
                    assert any(start in page and end in page and f"BOTTOM{i:03}" in page for page in pages)
    g.unroute("**/api/screen", screen)
