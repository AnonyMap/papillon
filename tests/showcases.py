"""Exercise the same interaction in each Dispatch site."""
from playwright.sync_api import expect


def dispatch(person, url, shot):
    page = person("remy", width=1280, height=800)
    for site in ("county", "sunny", "vector"):
        page.goto(f"{url}/suite/sites/{site}")
        expect(page.get_by_text("Use the garden entrance on Oak Street.")).to_be_visible()
        shot(page, site)
        page.get_by_role("button", name="View 03").click()
        expect(page.get_by_text("Collection point beside the north gate.")).to_be_visible()
        expect(page.get_by_role("button", name="Selected 03")).to_be_visible()
        page.reload()
        expect(page.get_by_role("button", name="Selected 02")).to_be_visible()
    page.close()
