"""Takes the pictures in docs/images from the sample. Usage: screenshots.py URL folder (see docs/ARCHITECTURE.md)."""
import sys
from playwright.sync_api import sync_playwright
URL, OUT = sys.argv[1:3]
with sync_playwright() as p:
    b = p.chromium.launch()
    def start(who, w=1440, h=860, scale=1.5):
        g = b.new_context(viewport={"width": w, "height": h}, device_scale_factor=scale).new_page(); g.set_default_timeout(20000)
        go(g, f"/suite/?as={who}"); return g
    def go(g, path): g.goto(URL + path); g.locator(".sample-bar").wait_for(timeout=90000); g.add_style_tag(content=".sample-bar{display:none}"); g.wait_for_timeout(1200)
    def shot(g, n): g.mouse.move(2, 400); g.wait_for_timeout(500); g.screenshot(path=f"{OUT}/{n}.png")
    visitor = b.new_page(viewport={"width": 1440, "height": 860}, device_scale_factor=1.5)
    go(visitor, "/suite/portal/fund")
    visitor.get_by_role("heading", name="Make room for each other.").wait_for()
    shot(visitor, "fund")
    val = start("val")
    go(val, "/suite/sites/grants/page/overview")
    val.get_by_text("Budget mix").wait_for()
    val.screenshot(path=f"{OUT}/grants.png", full_page=True)
    for width, name in [(1360, "rail"), (390, "rail-phone")]:
        rail = b.new_page(viewport={"width": width, "height": 900}, device_scale_factor=1.5)
        go(rail, "/suite/portal/rail")
        if width == 390:
            rail.get_by_role("button", name="Alerts only").click()
            rail.get_by_role("button", name="Bay Loop").click()
            rail.get_by_text("Allow 15 extra minutes", exact=False).wait_for()
        rail.screenshot(path=f"{OUT}/{name}.png", full_page=True)
    ana = start("ana", h=760); go(ana, "/suite/sites/equipment/page/dashboard"); shot(ana, "app")
    ph = start("ana", 390, 780, 2); go(ph, "/suite/sites/equipment/page/dashboard"); shot(ph, "phone")
    dee = start("dee")
    objs = dee.evaluate(f"async () => {{ const r = await (await fetch('{URL}/suite/api/studio/objects')).json(); return r.objects || r }}")
    print([(o["kind"], o["name"]) for o in objs if o["name"].startswith("EQ") or o["kind"] in ("application", "site")])
    of = lambda kind, name="": next(o["uuid"] for o in objs if o["kind"] == kind and name in o["name"])
    app = of("application", "Equipment")
    go(dee, f"/suite/design/app/{app}/build"); shot(dee, "build")
    for n, u in (("interface", of("interface", "EQ_RequestForm") if any("EQ_RequestForm" in o["name"] for o in objs) else of("interface", "EQ")), ("process", of("processModel", "EQ ")), ("record", of("recordType", "EQ Request"))):
        go(dee, f"/suite/design/app/{app}/{u}"); shot(dee, n)
    b.close()
