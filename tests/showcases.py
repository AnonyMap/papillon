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


def phones(browser, person, url, output):
    for user, slug, ready in [
        (None, "press", "2 of 6 ready for pickup"),
        (None, "rail", "Service status"),
        (None, "fund", "Make room for each other."),
        ("ana", "equipment", "Cost by category"),
        ("rita", "requests", "Cases you opened"),
        ("nate", "cases", "Open cases by kind"),
        ("maria", "case-setup", "By case type"),
        ("val", "grants", "Funding overview"),
        ("carla", "compliance", "Open findings"),
        ("ellis", "ledger", "File an invoice"),
        ("remy", "county", "Delivery register"),
        ("remy", "sunny", "Where’s my parcel?"),
        ("remy", "vector", "Route 07"),
    ]:
        size = dict(width=390, height=844)
        page = person(user, **size) if user else browser.new_page(viewport=size)
        page.goto(f"{url}/suite/{'sites' if user else 'portal'}/{slug}")
        expect(page.get_by_text(ready, exact=False).first).to_be_visible()
        page.evaluate("document.fonts.ready")
        if output:
            page.screenshot(path=f"{output}/{slug}-390.png", full_page=True)
        assert page.evaluate("document.documentElement.scrollWidth <= innerWidth"), slug
        if user:
            assert page.locator(".site-bar nav").evaluate("nav => nav.scrollWidth <= nav.clientWidth"), slug
        expect(page.locator(".chart svg[aria-label='']")).to_have_count(0)
        page.close()


def tour(page, url, sample=False):
    page.goto(url + "/")
    links = page.locator("#showcases a")
    expect(links).to_have_count(6)
    for i, path in enumerate(["portal/fund", "portal/rail", "portal/press", "sites/ledger", "sites/county"]):
        who = {3: "?as=ellis", 4: "?as=remy"}.get(i, "") if sample else ""
        expect(links.nth(i)).to_have_attribute("href", "suite/" + path + who)
    expect(links.last).to_have_attribute("href", "https://github.com/AnonyMap/papillon/blob/main/docs/TUTORIAL.md")
    page.wait_for_function("Array.from(document.querySelectorAll('#showcases img')).filter(i => i.naturalWidth).length === 6")
    assert page.evaluate("document.documentElement.scrollWidth <= innerWidth")
