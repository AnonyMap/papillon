"""Answers that arrive after the person has gone to another page must not open or change anything there. Used by browser.py."""
from playwright.sync_api import expect


def late_browser(g, url):
    """`g` is an administrator's page that nothing else uses."""
    jump = "async p => { (await import('/suite/static/core.js')).go(p); }"
    dialog = g.locator("dialog[open]")
    button = lambda name, within=None: (within or g).get_by_role("button", name=name, exact=True).first
    menu = lambda name: g.get_by_role("menuitem", name=name, exact=True).click()
    objects = g.evaluate("fetch('/suite/api/studio/objects').then(r => r.json())")
    app = next(o["uuid"] for o in objects if o["kind"] == "application" and o["name"] == "Equipment Requests")
    base = "/suite/design/app/" + app
    mine = g.evaluate("a => fetch('/suite/api/studio/objects?app=' + a).then(r => r.json())", app)
    records = next(o for o in mine if o["kind"] == "recordType")
    rule = next(o for o in mine if o["kind"] == "rule")
    portal = next(o for o in objects if o["kind"] == "portal")
    api, name = "**/suite/api/", "Late"
    seen = []

    def late(path, act, pattern, method="GET", answer=None):
        """Holds the first matching answer, goes Home, then lets it through. `answer` stands in for one that would change data."""
        held = []
        def hold(route): held.append(route) if route.request.method == method and not held else route.fallback()
        g.goto(url + path); g.wait_for_load_state("networkidle"); g.route(api + pattern, hold)
        act()
        for _ in range(50):
            if held: break
            g.wait_for_timeout(100)
        assert held, f"nothing asked for {pattern}"
        g.evaluate(jump, "/suite/"); expect(g.get_by_role("heading", name="Home", exact=True)).to_be_visible()
        title = g.title(); held[0].continue_() if answer is None else held[0].fulfill(json=answer); g.wait_for_timeout(700)
        expect(g.get_by_role("heading", name="Home", exact=True)).to_be_visible()
        expect(dialog).to_have_count(0); expect(g.locator(".ctx, .mega")).to_have_count(0)
        assert g.url == url + "/suite/" and g.title() == title and len(g.context.pages) == 1, (pattern, g.url, g.title(), len(g.context.pages))
        g.unroute(api + pattern); seen.append(pattern)

    def named(text, press): dialog.last.get_by_label("Name", exact=True).fill(text); button(press, dialog.last).click()
    def picked(press): g.get_by_label("Select " + records["name"], exact=True).check(); button(press).click()
    def gear(kind, item): button(kind + " settings").click(); menu(item)

    late("/suite/design", lambda: (button("New Application").click(), named(name, "Create")), "studio/apps", "POST", dict(uuid=app, made=[]))
    late(base + "/build", lambda: (button("New").click(), menu("Constant")), "studio/tags")
    late(base + "/build", lambda: button("Go to an object (Ctrl+K)").click(), "studio/objects")
    late(base + "/build", lambda: button("Navigation menu").click(), "home")
    late(base + "/build", lambda: picked("Delete"), "studio/objects/*/uses")
    late(base + "/build", lambda: gear("Application", "Security Summary…"), "studio/apps/*/security")
    late(base + "/explore", lambda: (button("Create package").click(), named(name, "Create")), "studio/packages", "POST", dict(id="late"))
    late(f"{base}/{records['uuid']}", lambda: gear("Object", "Versions…"), "studio/objects/*/versions")
    late(f"{base}/{records['uuid']}", lambda: (gear("Object", "Properties…"), button("Save", dialog.last).click()), f"studio/objects/{records['uuid']}", "PUT", dict(version=99))
    late(f"{base}/{records['uuid']}", lambda: (gear("Object", "Duplicate…"), named(name + " copy", "Duplicate")), "studio/objects/*/duplicate", "POST", rule)
    late("/suite/admin/settings", lambda: (button("Change").click(), button("Save", dialog.last).click()), "admin/settings/*", "PUT", {})
    late("/suite/admin/calendar", lambda: (button("New calendar").click(), dialog.last.get_by_label("Calendar name").fill(name), button("Create", dialog.last).click()), "admin/calendar?*", "POST", {})
    # A record action, for someone at work in an app
    late("/suite/sites/equipment/page/requests", lambda: button("New request").click(), "screen", "POST")

    # Leaving with the security window open closes it. That must not open the new object or bring anyone back
    g.goto(f"{url}{base}/explore"); g.get_by_role("link", name="Build", exact=True).click(); button("New").click(); menu("Record Type")
    g.route(api + "studio/objects", lambda route: route.fulfill(json=records) if route.request.method == "POST" else route.fallback())
    named(name + " Type", "Create"); expect(g.get_by_role("dialog", name="Review Object Security")).to_be_visible()
    g.evaluate(jump, "/suite/"); expect(g.get_by_role("heading", name="Home", exact=True)).to_be_visible(); g.wait_for_timeout(700)
    assert g.url == url + "/suite/" and len(g.context.pages) == 1, (g.url, len(g.context.pages))
    g.unroute(api + "studio/objects")

    # A save that ends after the person has started on another object must leave the warning about that one's edits
    held = []
    def hold(route): held.append(route) if route.request.method == "PUT" else route.fallback()
    asked = []
    def answer(box): asked.append(box.message); box.accept() if len(asked) == 1 else box.dismiss()
    g.on("dialog", answer)
    g.goto(f"{url}/suite/design/object/{portal['uuid']}"); g.route(f"{api}studio/objects/{portal['uuid']}", hold)
    g.locator(".ed-body input[type=text]").first.press_sequentially("x"); g.keyboard.press("Tab"); button("Save").click()
    g.wait_for_timeout(300); assert held
    g.evaluate(jump, f"/suite/design/object/{rule['uuid']}"); expect(g.get_by_role("heading", name=rule["name"], exact=True)).to_be_visible()
    g.locator(".code-pane textarea, .stage.flat textarea").first.press_sequentially(" "); expect(g.locator(".dirty")).to_be_visible()
    held[0].fulfill(json=dict(version=99)); g.wait_for_timeout(700)
    g.locator(".dz-top a").first.click(); g.wait_for_timeout(300)
    assert len(asked) == 2 and g.url.endswith(rule["uuid"]), (asked, g.url)

    # Leaving a form asks once something was entered, and not after opening it only
    g.remove_listener("dialog", answer); asked.clear()
    keep = lambda box: (asked.append(box.message), box.dismiss())
    start = next(o for o in mine if o["kind"] == "processModel" and "new" in o["name"].lower())
    g.goto(f"{url}/suite/start/{start['uuid']}"); field = g.locator(".screen input[type=text]").first; expect(field).to_be_visible(); g.on("dialog", keep)
    g.evaluate(jump, "/suite/"); expect(g.get_by_role("heading", name="Home", exact=True)).to_be_visible(); assert not asked, asked
    g.goto(f"{url}/suite/start/{start['uuid']}"); field.fill("Half written")
    g.evaluate(jump, "/suite/"); assert len(asked) == 1 and "/suite/start/" in g.url, (asked, g.url)
    expect(field).to_have_value("Half written"); g.wait_for_load_state("networkidle")
    g.evaluate("history.back()"); g.wait_for_timeout(300); assert len(asked) == 2 and "/suite/start/" in g.url, (asked, g.url)
    g.remove_listener("dialog", keep); g.once("dialog", lambda box: box.accept())
    g.evaluate(jump, "/suite/"); expect(g.get_by_role("heading", name="Home", exact=True)).to_be_visible()
    return len(seen) + 3
