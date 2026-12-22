"""Shared showcase workflows for the demo and browser sample."""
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
    expect(links).to_have_count(8)
    for i, path in enumerate(["portal/fund", "portal/rail", "portal/press", "portal/orchard", "sites/ledger", "sites/county", "sites/tide"]):
        who = {4: "?as=ellis", 5: "?as=remy", 6: "?as=ira"}.get(i, "") if sample else ""
        expect(links.nth(i)).to_have_attribute("href", "suite/" + path + who)
    expect(links.last).to_have_attribute("href", "https://github.com/AnonyMap/papillon/blob/main/docs/TUTORIAL.md")
    page.wait_for_function("Array.from(document.querySelectorAll('#showcases img')).filter(i => i.naturalWidth).length === 8")
    assert page.evaluate("document.documentElement.scrollWidth <= innerWidth")


def showcase(page, slug, output=None):
    def button(label):
        return page.get_by_role("button", name=label, exact=True)

    orchard = slug == "orchard"
    expect(page.get_by_text("Meet the night shift." if orchard else "Arrival register", exact=True)).to_be_visible()
    if orchard:
        page.locator("img[alt^='An observatory']").evaluate("img => img.decode()")
    else:
        expect(page.locator(".chart svg")).to_have_count(3)
        expect(page.locator(".chart svg.column")).to_have_attribute("aria-label", "Containers: East 119, West 58, South 192, North 64")
        expect(page.get_by_text("433", exact=True)).to_be_visible()
        expect(page.locator(".table tbody tr")).to_have_count(9)
    page.evaluate("document.fonts.ready")
    assert page.evaluate("document.documentElement.scrollWidth <= innerWidth")
    if output:
        suffix = "-390" if page.viewport_size["width"] == 390 else ""
        page.screenshot(path=f"{output}/{slug}{suffix}.png", full_page=True)
    if orchard:
        rain = page.get_by_text("We move to the next clear Saturday.")
        for visible in (True, False):
            button("What if it rains?").click()
            expect(rain).to_be_visible(visible=visible)
        button("Choose Pair").click()
        expect(button("Selected Pair")).to_be_visible()
        email = page.get_by_label("Email address")
        email.fill("bad")
        email.press("Tab")
        button("Reserve my pass").click()
        expect(page.get_by_text("Enter a valid email address.")).to_be_visible()
        email.fill("sky@example.org")
        email.press("Tab")
        button("Reserve my pass").click()
        expect(page.get_by_text("Your Pair pass is ready.", exact=False)).to_be_visible()
        button("Choose Solo").click()
        expect(email).to_be_visible()
    else:
        button("Unloading").click()
        expect(page.locator(".table tbody tr")).to_have_count(2)
        expect(page.get_by_text("Willow Sea", exact=True)).to_be_visible()
        page.get_by_text("Copper Lark", exact=True).click()
        expect(page.get_by_text("Dock lead / Mina Cole", exact=True)).to_be_visible()
        expect(page.get_by_text("84 containers of ceramic tiles", exact=False)).to_be_visible()
        assert page.evaluate("document.documentElement.scrollWidth <= innerWidth")
