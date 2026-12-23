"""Drives the demo in a real browser, as applicants, reviewers, designers and administrators. tests/all.sh runs this in a container.

Usage: browser.py [URL] [screenshot folder]
"""
import csv, re, sys, time, zipfile
import xml.etree.ElementTree as ET
from playwright.sync_api import sync_playwright, expect
from studio import studio
from browser_waits import back, hold_reply, release_reply, wait_for_reply
from terms import product_names, check_terms
from showcases import dispatch, phones, tour, showcase
from accessibility import audit, unused_files, keyboard_pages
from tutorial import tutorial
from clumsy import clumsy
from workbench_walk import workbench_walk
from record_walk import record_walk
from slow_browser import slow_browser, slow_designer
from late_browser import late_browser
from network_walk import network_walk
from large_screens import large_screens
from editor_browser import designer_edits, expression_edits
from editor_roundtrip import roundtrips
from print_browser import print_pages
from viewer_browser import spreadsheet_viewer, word_viewer
from workbench import workbench
import builders
URL, OUT = (sys.argv + ["http://127.0.0.1:8080", "/tmp"])[1:3] if len(sys.argv) > 2 else ((sys.argv + ["http://127.0.0.1:8080"])[1], None)
PW, TAG, problems = "papillon-demo", f"T{int(time.time()) % 100000}", []


with sync_playwright() as p:
    b = p.chromium.launch()
    def person(name, **size):
        g = b.new_context(viewport={"width": 1400, "height": 900, **size}).new_page(); g.set_default_timeout(10000)
        g.on("pageerror", lambda e: problems.append(f"{name}: {e}"))
        def noticed(m):
            if m.type != "error" or "401" in m.text: return
            problems.append(f"{name}: {m.text}")
            # Which request it was. Some of these are expected and taken out again below
            print(f"  note  {name}: {m.text} {(m.location or {}).get('url', '')}", flush=True)
        g.on("console", noticed)
        g.goto(URL + "/suite/"); g.get_by_label("Username").fill(name); g.get_by_label("Password").fill(PW); g.get_by_role("button", name="Sign in").click()
        expect(g.get_by_role("heading", name="Home")).to_be_visible(); return g
    def shot(g, n):
        if OUT: g.screenshot(path=f"{OUT}/{n}.png")
    def done(t): print("  ok   ", t)

    landing = b.new_page(viewport={"width": 390, "height": 844})
    tour(landing, URL)
    names = product_names(landing, URL)
    default = {key: pair["papillon"] for key, pair in names.items()}
    shot(landing, "tour")
    landing.close()
    phones(b, person, URL, OUT)
    done("all demo sites and portals at 390 pixels")
    dispatch(person, URL, shot)
    done("three Dispatch themes select and reset the same delivery")
    for width in (1280, 390):
        for slug in ("orchard", "tide"):
            g = person("ira", width=width, height=844) if slug == "tide" else b.new_page(viewport=dict(width=width, height=844))
            g.goto(URL + ("/suite/sites/tide" if slug == "tide" else "/suite/portal/orchard"))
            showcase(g, slug, OUT)
            g.close()
    done("Night Orchard signup and Tideworks drill-down on desktop and phone")

    press = b.new_page(viewport={"width": 1380, "height": 820})
    press.goto(URL + "/suite/portal/press")
    expect(press.get_by_text("2 of 6 ready for pickup")).to_be_visible()
    expect(press.get_by_text("PRESSROOM / STUDIO 04", exact=True)).to_have_css("letter-spacing", re.compile(r"^[1-9]"))
    audit(press, "Pressroom")
    shot(press, "pressroom")
    job = lambda name: press.get_by_role("button", name=name, exact=True)
    job("Print 01").press("Enter")
    expect(press.get_by_text("Printing / 3")).to_be_visible()
    job("Finish 01").press("Space")
    expect(press.get_by_text("3 of 6 ready for pickup")).to_be_visible()
    expect(press.get_by_text("Night market")).to_have_count(1)
    press.set_viewport_size({"width": 390, "height": 844})
    assert press.evaluate("document.documentElement.scrollWidth <= innerWidth")
    job("Back 01").click()
    expect(job("Finish 01")).to_be_visible()
    job("Back 01").click()
    expect(job("Print 01")).to_be_visible()
    job("Print 02").click()
    # A press on rows that are still moving is refused
    expect(job("Print 02")).to_have_count(0)
    job("Print 01").click()
    expect(press.get_by_text("No jobs here")).to_be_visible()
    press.reload()
    expect(job("Print 01")).to_be_visible()
    press.evaluate("window.scrollTo(0,0)")
    shot(press, "pressroom-phone")
    press.close()
    done("Pressroom moves jobs both ways, empties a lane and resets on reload")

    rail = b.new_page(viewport={"width": 390, "height": 844})
    rail.goto(URL + "/suite/portal/rail")
    expect(rail.get_by_text("2 of 6 lines affected", exact=False)).to_be_visible()
    rail.get_by_role("button", name="Alerts only").click()
    expect(rail.get_by_text("Airport Express")).to_have_count(0)
    rail.get_by_role("button", name="Bay Loop").click()
    expect(rail.get_by_text("Allow 15 extra minutes", exact=False)).to_be_visible()
    assert rail.evaluate("document.documentElement.scrollWidth <= innerWidth")
    audit(rail, "Northline")
    shot(rail, "rail-phone")
    rail.get_by_role("button", name="East Ridge").click()
    expect(rail.get_by_text("Allow 15 extra minutes", exact=False)).to_have_count(0)
    expect(rail.get_by_text("Track work until noon", exact=False)).to_be_visible()
    rail.get_by_role("button", name="All lines").click()
    expect(rail.get_by_role("button", name="Airport Express")).to_be_visible()
    rail.set_viewport_size({"width": 1360, "height": 960})
    audit(rail, "Northline desktop")
    shot(rail, "rail")
    rail.close()
    done("Northline filters and switches travel advice on a phone")

    # Common Ground. Historical projects total $42,000, of which 60% is materials.
    visitor = b.new_page(viewport={"width": 390, "height": 844})
    visitor.goto(URL + "/suite/portal/fund")
    expect(visitor.get_by_role("heading", name="Make room for each other.")).to_be_visible()
    assert visitor.evaluate("document.documentElement.scrollWidth <= innerWidth")
    expect(visitor.locator(".portal-root")).to_have_css("font-family", re.compile("^Georgia"))
    audit(visitor, "Fund")
    shot(visitor, "grant-phone")
    visitor.set_viewport_size({"width": 1380, "height": 920})
    audit(visitor, "Fund desktop")
    visitor.set_viewport_size({"width": 390, "height": 844})
    visitor.get_by_role("link", name="Start a proposal").click()
    expect(visitor.get_by_label("Project name")).to_be_visible()
    audit(visitor, "Proposal")
    val = person("val")
    desk = URL + "/suite/sites/grants/page/"
    val.goto(desk + "overview")
    expect(val.locator(".kpi")).to_have_text(["8", "5", "63%"])
    expect(val.locator(".kpi svg")).to_have_count(3)
    expect(val.locator('svg rect[fill="#24735E"]').first).to_be_visible()
    expect(val.get_by_text("Materials: 25,200")).to_be_visible()
    trend = val.locator("svg.area")
    assert re.findall(r" (\d+)", trend.get_attribute("aria-label")) == ["1","2","1","3","1","0"]
    expect(val.locator("svg.bar")).to_have_attribute("aria-label", re.compile("Eastbank 9,600"))
    expect(val.locator(".table tbody tr").first).to_contain_text("Dancing on clay")
    expect(val.locator(".table tbody tr").first.locator(".tag")).to_have_text("Declined")
    audit(val, "Dashboard")
    if OUT: val.screenshot(path=f"{OUT}/grants.png", full_page=True)
    jo, lou = person("jo"), person("lou")

    def propose(title):
        visitor.goto(URL + "/suite/portal/fund/apply")
        for field, value in [("Project name", title), ("Organization", "Garden club"), ("Who benefits", "Open to all"),
                             ("Materials", "600"), ("Labor", "9401")]:
            visitor.get_by_label(field).fill(value)
        visitor.get_by_label("Neighborhood").select_option(label="Canal")
        visitor.keyboard.press("Tab")
        send = visitor.get_by_role("button", name="Send proposal")
        expect(send).to_be_disabled()
        expect(visitor.get_by_text("Keep the total", exact=False)).to_be_visible()
        visitor.get_by_label("Labor").fill("200")
        visitor.keyboard.press("Tab")
        expect(visitor.get_by_text("Total requested: $800", exact=True)).to_be_visible()
        send.click()
        expect(visitor.get_by_text("Thank you. Your proposal is in review.")).to_be_visible()

    def score(g, task, title, rating):
        g.goto(URL + "/suite/")
        g.locator(".table tr").filter(has_text=title).get_by_role("link", name=task).click()
        expect(g.locator(".table tr").filter(has_text="Materials")).to_contain_text("600")
        expect(g.locator(".table tr").filter(has_text="Labor")).to_contain_text("200")
        audit(g, "Review task")
        g.get_by_role("button", name="Draft summary and risks").click()
        expect(g.get_by_text("AI is off.", exact=False)).to_be_visible()
        expect(g.get_by_label("Reviewer notes")).to_have_value("")
        g.get_by_text(rating).click()
        g.get_by_role("button", name="Send score").click()
        expect(g.get_by_role("heading", name="Home")).to_be_visible()

    title = "Garden " + TAG
    propose(title)
    score(jo, "Community impact", title, "Strong")
    val.goto(URL + "/suite/")
    expect(val.get_by_text("Nothing is waiting for you.")).to_be_visible()
    score(lou, "Value for money", title, "Sound")
    val.reload()
    val.get_by_role("link", name="Trustee decision").click()
    expect(val.get_by_text("Impact 4/5 • Value 3/5")).to_be_visible()
    val.get_by_role("button", name="Award grant").click()
    expect(val.get_by_role("heading", name="Home")).to_be_visible()
    val.goto(desk + "portfolio")
    val.get_by_role("link", name=title).click()
    val.get_by_text("Issue award letter").click()
    val.get_by_role("button", name="Start", exact=True).click()
    expect(val.get_by_role("dialog")).to_have_count(0)
    val.reload()
    letter = val.get_by_role("link", name="Award letter")
    pdf = val.request.get(letter.evaluate("e => e.href"))
    assert pdf.ok and pdf.body().startswith(b"%PDF") and ("$800 for " + title).encode().hex().upper().encode() in pdf.body()
    expect(val.get_by_text("Issue award letter")).to_have_count(0)
    declined = "Pier " + TAG
    propose(declined)
    score(lou, "Value for money", declined, "Weak")
    score(jo, "Community impact", declined, "Strong")
    val.goto(desk + "proposals")
    expect(val.locator(".table tr").filter(has_text=declined)).to_contain_text("Declined")
    val.goto(desk + "overview")
    expect(val.locator(".kpi")).to_have_text(["10", "6", "60%"])
    expect(val.locator(".table tbody tr").first).to_contain_text(declined)
    expect(val.locator("svg.bar")).to_have_attribute("aria-label", re.compile("Canal 8,800"))
    expect(trend).to_have_attribute("aria-label", re.compile(" 2$"))
    expect(val.get_by_text("All caught up.", exact=False)).to_be_visible()
    # A paper application at the ceiling can reach the board and still be declined.
    paper = "Market " + TAG
    val.goto(desk + "proposals")
    val.get_by_text("New proposal", exact=True).click()
    for field, value in [("Project name", paper), ("Organization", "Co-op"), ("Who benefits", "Open stalls"),
                         ("Materials", "600"), ("Labor", "9400")]:
        val.get_by_label(field).fill(value)
    val.keyboard.press("Tab")
    val.get_by_role("button", name="Enter proposal").click()
    expect(val.get_by_role("dialog")).to_have_count(0)
    for reviewer, task in [(jo, "Community impact"), (lou, "Value for money")]:
        reviewer.goto(desk + "overview")
        reviewer.get_by_role("link", name=task).click()
        expect(reviewer.locator(".table tr").filter(has_text="Labor")).to_contain_text("9400")
        reviewer.get_by_text("Exceptional").click()
        reviewer.get_by_role("button", name="Send score").click()
        expect(reviewer.get_by_role("button", name="Send score")).to_have_count(0)
    val.goto(URL + "/suite/")
    val.get_by_role("link", name="Trustee decision").click()
    val.get_by_role("button", name="Decline", exact=True).click()
    expect(val.get_by_role("heading", name="Home")).to_be_visible()
    val.goto(desk + "proposals")
    val.get_by_placeholder("Search", exact=False).first.fill(paper)
    val.keyboard.press("Enter")
    val.get_by_role("link", name=paper).click()
    expect(val.get_by_text("Co-op / $10000", exact=True)).to_be_visible()
    expect(val.get_by_text("Declined", exact=True)).to_be_visible()
    expect(val.get_by_text("Issue award letter")).to_have_count(0)
    done("public grants, parallel scoring, trustee award PDF, low score and portfolio totals")
    for g in (visitor, val, jo, lou): g.context.close()

    setup = person("ana")
    for value, button in [("Europe/Paris", "Cancel"), ("Asia/Tokyo", "Save"), ("", "Save")]:
        setup.locator("details.menu summary").first.click()
        setup.get_by_role("button", name="Time zone", exact=True).click()
        box = setup.get_by_role("dialog")
        expect(box.locator("select")).to_have_value("Asia/Tokyo" if not value else "")
        box.locator("select").select_option(value)
        if button == "Save":
            with setup.expect_navigation():
                box.get_by_role("button", name=button).click()
            expect(setup.get_by_role("heading", name="Home")).to_be_visible()
        else:
            box.get_by_role("button", name=button).click()
        zone = setup.request.get(URL+"/suite/api/me").json()["user"]["zone"]
        assert zone == ("Asia/Tokyo" if value=="Asia/Tokyo" else "GMT")
    done("cancel, save and reset an account time zone")
    setup.locator("details.menu summary").first.click()
    setup.get_by_role("button", name="Two-step sign-in").click()
    setup.get_by_label("Current password").fill(PW)
    setup.get_by_role("button", name="Set up").click()
    expect(setup.get_by_alt_text("Authenticator QR code")).to_be_visible()
    setup.keyboard.press("Escape")
    setup.context.close()
    done("cancel authenticator enrollment without changing sign-in")
    import base64, hmac
    setup = person("ana")
    setup.locator("details.menu summary").first.click()
    setup.get_by_role("button", name="Two-step sign-in").click()
    setup.get_by_label("Current password").fill(PW)
    setup.get_by_role("button", name="Set up").click()
    secret = base64.b32decode(setup.locator("dialog code").inner_text())
    mac = hmac.digest(secret, (int(time.time()) // 30).to_bytes(8, "big"), "sha1")
    i = mac[-1] & 15
    setup.get_by_label("Authenticator code").fill("%06d" % ((int.from_bytes(mac[i:i+4], "big") & 0x7fffffff) % 1000000))
    setup.get_by_role("button", name="Verify").click()
    codes = setup.locator("dialog pre").inner_text().splitlines()
    assert len(set(codes)) == 8
    setup.get_by_role("button", name="Done", exact=True).click()
    setup.context.close()
    reset = person("admin")
    reset.goto(URL + "/suite/admin/users")
    reset.locator("tr").filter(has=reset.get_by_text("ana", exact=True)).get_by_role("button", name="Reset two-step").click()
    reset.get_by_role("dialog").get_by_role("button", name="Reset", exact=True).click()
    expect(reset.locator(".toast").last).to_contain_text("Two-step sign-in reset")
    reset.context.close()
    done("confirm an authenticator, save recovery codes and reset from Users")
    idle = person("ana")
    idle.clock.install()
    idle.reload()
    expect(idle.get_by_role("heading", name="Home")).to_be_visible()
    minutes = idle.request.get(URL + "/suite/api/me").json()["idleMinutes"]
    delay = (minutes - 5 if minutes > 5 else minutes / 2) * 60000
    stay = idle.get_by_role("button", name="Stay signed in")
    idle.clock.fast_forward(int(delay) - 5000)
    expect(stay).to_have_count(0)
    idle.clock.fast_forward(6000)
    with idle.expect_response("**/suite/api/me") as refresh:
        stay.click()
    assert refresh.value.ok
    expect(stay).to_have_count(0)
    idle.clock.fast_forward(int(delay) + 1000)
    expect(stay).to_be_visible()
    done("idle warning renews the session and warns again")
    # Someone who types without sending anything is at work
    with idle.expect_response("**/suite/api/me"): stay.click()
    expect(stay).to_have_count(0)
    idle.evaluate("document.body.append(document.createElement('textarea'))"); idle.clock.fast_forward(int(delay / 2))
    with idle.expect_response("**/suite/api/me") as renewed: idle.locator("body > textarea").press_sequentially("a long letter")
    assert renewed.value.ok and "x-idle" not in renewed.value.request.headers
    idle.clock.fast_forward(int(delay / 2) + 1000); expect(stay).to_have_count(0)
    idle.clock.fast_forward(int(delay / 2)); expect(stay).to_be_visible()
    done("typing keeps the session, and an untouched page warns again")
    # Another tab may have kept the session alive. The page asks, without extending it
    lead = minutes * 60000 - delay
    with idle.expect_response("**/suite/api/me") as asked: idle.clock.fast_forward(int(lead) + 2000)
    assert asked.value.ok and asked.value.request.headers.get("x-idle") == "1"
    expect(stay).to_have_count(0); expect(idle.get_by_role("heading", name="Home")).to_be_visible()
    # Nobody presses anything: the page clears itself, with its dialogs
    idle.evaluate("async () => (await import('/suite/static/core.js')).dialog('Half done', document.createElement('textarea'))")
    idle.context.clear_cookies(); idle.clock.fast_forward(minutes * 60000 + 2000)
    expect(idle.get_by_label("Username")).to_be_visible(); expect(idle.get_by_text("Your session ended, so the page was cleared")).to_be_visible()
    expect(idle.locator("dialog[open]")).to_have_count(0); expect(idle.get_by_role("heading", name="Home")).to_have_count(0)
    done("an unattended page clears itself when its session ends")
    # Signing out clears every tab at once, with what they kept, and the tabs they opened
    idle.context.close(); idle = person("ana"); other = idle.context.new_page(); other.set_default_timeout(10000)
    other.goto(URL + "/suite/"); expect(other.get_by_role("heading", name="Home")).to_be_visible()
    other.evaluate("sessionStorage.setItem('draft', 'secret plan')"); idle.evaluate("sessionStorage.setItem('draft', 'secret plan')")
    other.evaluate("""async () => { const {runScreen} = await import('/suite/static/render.js'); const el = document.createElement('div'); document.body.append(el);
      runScreen(el, { ui: { '#t': 'recordActionField', '#id': 'r', actions: [{ '#id': 'a', label: 'Look', action: { label: 'Look' } }], openActionsIn: 'NEW_TAB' } }, { event: async () => ({ start: { title: 'Secret case', ui: { '#t': 'textField', '#id': 't', label: 'Notes', value: 'private' } } }) }); }""")
    with other.expect_popup() as opened: other.get_by_role("button", name="Look").click()
    expect(opened.value.get_by_role("heading", name="Secret case")).to_be_visible()
    with opened.value.expect_event("close"):
        idle.locator("details.menu summary").first.click(); idle.get_by_role("button", name="Sign out", exact=True).click()
    expect(idle.get_by_role("heading", name="Signed out")).to_be_visible()
    expect(other.get_by_label("Username")).to_be_visible(); expect(other.get_by_role("heading", name="Home")).to_have_count(0)
    assert [g.evaluate("sessionStorage.getItem('draft')") for g in (idle, other)] == [None, None]
    done("signing out clears the other tabs, their drafts and the tabs they opened")
    idle.context.close(); idle = person("ana")
    # The limit in hours can't be extended, so it is announced
    late = person("ana"); late.clock.install()
    def soon(route):
        r = route.fetch(); j = r.json(); j["endsSeconds"] = 600; route.fulfill(response=r, json=j)
    late.route("**/suite/api/me", soon); late.reload(); expect(late.get_by_role("heading", name="Home")).to_be_visible()
    late.clock.fast_forward(4 * 60000); expect(late.get_by_role("dialog", name="Your session ends soon")).to_have_count(0)
    late.clock.fast_forward(2 * 60000); expect(late.get_by_role("dialog", name="Your session ends soon")).to_be_visible()
    late.context.close()
    done("the end of the session's hours is announced")

    ana = person("ana")
    for choice in ("Cancel", "Sign out others"):
        ana.locator("details.menu summary").first.click()
        ana.get_by_role("button", name="Sign out of other devices").click()
        ana.get_by_role("dialog").get_by_role("button", name=choice).click()
        expect(ana.get_by_role("dialog")).to_have_count(0)
        if choice != "Cancel": expect(ana.locator(".toast").last).to_contain_text("Signed out of other devices")
        assert idle.request.get(URL + "/suite/api/me").status == (200 if choice == "Cancel" else 401)
    idle.context.close()
    done("signing out other devices requires confirmation")
    ana.get_by_role("link", name="Equipment").click(); expect(ana.locator(".table tbody tr").first).to_be_visible(); shot(ana, "dashboard")
    ana.get_by_role("link", name="New request").click(); ana.get_by_role("button", name="Send request").click()
    expect(ana.get_by_text("Title is required")).to_be_visible(); expect(ana.get_by_label("Title")).to_be_focused(); done("an empty form shows what is missing")
    title = f"Desks {TAG} <i>"
    ana.get_by_label("Title").fill(title); ana.get_by_label("Category").select_option(index=1); ana.get_by_label("Quantity").fill("4"); ana.get_by_label("Estimated cost").fill("2400"); ana.get_by_label("Reason").fill("New room")
    expect(ana.get_by_text("This request will need approval")).to_be_visible(); done("the form reacts while being filled in")
    submits = []
    ana.on("request", lambda r: submits.append(r) if r.url.endswith("/suite/api/event") and r.post_data_json.get("submit") else None)
    ana.get_by_role("button", name="Send request").evaluate("b => { b.click(); b.click(); }")
    ana.get_by_role("link", name=title).click()
    assert len(submits) == 1, f"double click sent {len(submits)} submissions"; done("double click submits once")
    expect(ana.get_by_role("heading", name=title)).to_be_visible(); expect(ana.get_by_text("Submitted")).to_be_visible(); shot(ana, "record"); done("the request becomes a record")

    ben = person("ben"); ben.get_by_role("link", name="Approve request").last.click()
    ben.get_by_role("button", name="Accept task").click()
    ben.get_by_role("button", name="Reassign").click()
    ben.get_by_role("dialog").get_by_role("button", name="Cancel").click()
    ben.get_by_role("button", name="Return to group").click()
    ben.get_by_role("link", name="Approve request").last.click()
    ben.get_by_label("Note").fill("Good idea"); ben.get_by_role("button", name="Approve").click()
    expect(ben.get_by_role("heading", name="Home")).to_be_visible(); ana.reload(); expect(ana.get_by_text("Good idea")).to_be_visible(); done("the approver's decision reaches the requester")

    ana.get_by_role("link", name="Requests", exact=True).click()
    status = ana.get_by_role("combobox", name="Status")
    rejected = ana.locator(".table tr").filter(has_text="Standing desks")
    approved = ana.locator(".table tr").filter(has_text=title)
    expect(rejected).to_be_visible()
    expect(approved).to_be_visible()
    status.select_option(label="Rejected")
    expect(approved).to_have_count(0)
    expect(rejected).to_be_visible()
    with ana.expect_download() as filtered:
        ana.get_by_role("link", name="Export CSV").click()
    with filtered.value.path().open(encoding="utf-8-sig", newline="") as f:
        rows = list(csv.DictReader(f))
    assert rows and all(r["Status"] == "Rejected" for r in rows), rows
    with ana.expect_download() as excel:
        ana.get_by_role("link", name="Export Excel").click()
    with zipfile.ZipFile(excel.value.path()) as book:
        sheet = ET.fromstring(book.read("xl/worksheets/sheet1.xml"))
        cells = [[cell.findtext(".//{*}t") or "" for cell in row] for row in sheet.findall(".//{*}row")]
        assert [dict(zip(cells[0], row)) for row in cells[1:]] == rows
    ana.get_by_role("button", name="Clear filters").click()
    expect(approved).to_be_visible()
    expect(rejected).to_be_visible()
    done("Status narrows Requests and both downloads, clearing it restores the list")
    with ana.expect_download() as download:
        ana.get_by_role("link", name="Export CSV").click()
    with download.value.path().open(encoding="utf-8-sig", newline="") as f:
        data = list(csv.DictReader(f))
    assert any(row["Title"] == title and row["Status"] == "Approved" for row in data), data
    done("the Requests list downloads as CSV")

    for enabled in (True, False):
        ben.locator("details.menu summary").first.click()
        ben.get_by_role("button", name="Task emails").click()
        preference = ben.get_by_label("Email me when I get a task")
        expect(preference).to_be_checked(checked=enabled)
        preference.click()
        ben.get_by_role("dialog").get_by_role("button", name="Save").click()
        expect(ben.get_by_role("dialog")).to_have_count(0)
        ben.reload()
    done("the task email preference survives a reload")

    phone = person("ana", width=390, height=844); phone.get_by_role("link", name="Equipment").click(); expect(phone.locator("table.table").first).to_be_visible()
    assert phone.evaluate("document.documentElement.scrollWidth <= innerWidth"), "the page is wider than a phone"; shot(phone, "phone")
    expect(phone.locator(".chart svg text").first).to_be_visible()
    assert phone.evaluate("""() => {
        const chart = document.querySelector('.chart svg'), left = chart.getBoundingClientRect().left;
        const me = document.querySelector('.site-end').getBoundingClientRect(), bar = document.querySelector('.site-bar').getBoundingClientRect();
        const broken = [...document.querySelectorAll('.table td')].filter(cell => {
            const words = document.createTreeWalker(cell, NodeFilter.SHOW_TEXT), range = document.createRange();
            for (let t; t = words.nextNode();) { range.selectNodeContents(t); if (t.data.length < 20 && !/[\\s-]/.test(t.data) && range.getClientRects().length > 1) return true; }
        });
        return !broken.length && bar.right - me.right < 24 && [...chart.querySelectorAll('text')].every(t => t.getBoundingClientRect().left >= left - 1);
    }"""), "words, axis labels or the menu are cut on a phone"
    done("it fits a phone")

    from star_plugin import stars
    installer = person("admin")
    assert installer.evaluate("""async () => {
        const {render} = await import('/suite/static/render.js');
        return [false, true].map(readOnly => {
            const field = render({'#t':'encryptedTextField', '#id':'pin', readOnly}, {}).querySelector('input');
            return [field.type, field.readOnly, field.autocomplete];
        });
    }""") == [["password", False, "new-password"], ["password", True, "off"]]
    done("password autocomplete hints for editable and read-only Encrypted Text")
    installer.goto(URL + "/suite/admin/plugins")
    installer.get_by_role("button", name="Upload component").click()
    installer.get_by_label("Component ZIP").set_input_files({"name":"stars.zip", "mimeType":"application/zip", "buffer":stars()})
    installer.get_by_role("button", name="Upload", exact=True).click()
    expect(installer.get_by_role("cell", name="starrating")).to_be_visible()
    installer.close()
    done("administrator uploads a component")
    workbench(person("dee", width=1440, height=960), URL, "R" + TAG, shot)
    done("build, bind, preview and reopen an equipment review without editing source")
    tutorial(person("dee"), URL, shot, "F" + TAG)
    problems.remove("dee: Failed to load resource: the server responded with a status of 400 (Bad Request)")  # Rejected object prefix
    done("Field Desk tutorial saves a note through a task and reads it on a site")
    dee = person("dee", width=1500); dee.get_by_role("link", name=default["designer"], exact=True).click(); expect(dee.get_by_role("link", name="Equipment Requests")).to_be_visible(); studio(dee, URL, TAG, shot, done); [problems.remove("dee: Failed to load resource: the server responded with a status of 400 (Bad Request)") for _ in range(2)]  # The two mistakes typed on purpose

    # Two people with one object open: each sees the other, and a newer version is announced before more work is lost
    adm2 = person("admin", width=1500)
    limit = dee.evaluate("fetch('/suite/api/studio/objects').then(r => r.json()).then(l => l.find(o => o.name === 'EQ_APPROVAL_LIMIT').uuid)")
    for g in (dee, adm2): g.goto(f"{URL}/suite/design/object/{limit}"); expect(g.get_by_label("Value")).to_be_visible()
    with dee.expect_response(lambda r: r.url.endswith("/presence") and r.request.post_data_json.get("editing") is True): dee.get_by_label("Value").fill("1234")
    adm2.evaluate("dispatchEvent(new Event('focus'))")
    expect(adm2.locator(".ed-people .chip.warn")).to_contain_text("(editing)"); shot(adm2, "designer-together")
    dee.keyboard.press("Control+s"); expect(dee.locator(".ed-head .saved")).to_be_visible(); adm2.evaluate("dispatchEvent(new Event('focus'))")
    expect(adm2.get_by_role("alert")).to_contain_text("saved version"); adm2.get_by_role("button", name="Reload").click(); expect(adm2.get_by_label("Value")).to_have_value("1234")
    adm2.get_by_role("button", name="Object settings").click()
    adm2.get_by_role("menuitem", name=re.compile("^Properties")).click()
    props = adm2.get_by_role("dialog")
    props.get_by_label("Description").fill("Updated while Dee edits the value")
    props.get_by_role("button", name="Save", exact=True).click()
    expect(props).not_to_be_visible()
    dee.get_by_label("Value").fill("1235")
    with dee.expect_response(lambda r: r.request.method=="PUT" and r.url.endswith(limit)) as saved:
        dee.keyboard.press("Control+s")
    assert saved.value.json()["merged"]
    expect(dee.locator(".ed-head .saved")).to_be_visible()
    dee.reload()
    expect(dee.get_by_label("Value")).to_have_value("1235")
    assert dee.request.get(URL+"/suite/api/studio/objects/"+limit).json()["description"] == "Updated while Dee edits the value"
    done("two editors save separate properties and see the merged version after reload")
    adm2.context.close(); done("people editing one object see each other, and a newer version is announced at once")

    rita = person("rita"); rita.goto(f"{URL}/suite/sites/requests/page/new")
    rita.get_by_label("Kind of case").select_option(label="Buildings: Repair"); rita.get_by_label("Title").fill(f"Leak {TAG}")
    rita.get_by_label("Building").select_option(label="North Hall"); rita.get_by_label("Fault").fill("Drips from the ceiling")
    shot(rita, "case-new")
    rita.get_by_role("button", name="Open case").click()
    # Submission opens My Requests. A second navigation can interrupt that request.
    expect(rita).to_have_url(f"{URL}/suite/sites/requests/page/mine")
    expect(rita.get_by_role("link", name=re.compile(r"REP-\d+")).first).to_be_visible(); done("a requester opens a case and sees it in My Requests")
    nate = person("nate"); nate.goto(f"{URL}/suite/sites/cases/page/team-cases")
    row = nate.locator("tr", has_text=f"Leak {TAG}"); expect(row).to_contain_text("Unclaimed"); shot(nate, "case-team")
    row.get_by_role("link", name=re.compile(r"REP-\d+")).click()
    expect(nate.get_by_text("Check the details").first).to_be_visible(); expect(nate.get_by_text("Drips from the ceiling")).to_be_visible(); shot(nate, "case-view")
    nate.get_by_role("button", name="Summarize case").click()
    expect(nate.get_by_text("AI is off.", exact=False)).to_be_visible()
    rita.get_by_role("link", name=re.compile(r"REP-\d+")).first.click()
    expect(rita.get_by_text("Drips from the ceiling")).to_be_visible()
    expect(rita.get_by_role("button", name="Summarize case")).to_have_count(0)
    done("case worker briefing handles AI off and stays hidden from the requester")
    maria = person("maria")
    case_setup = maria.locator('a[href="/suite/sites/case-setup"]')
    expect(case_setup).to_contain_text(default["casesetup"])
    maria.goto(f"{URL}/suite/sites/case-setup/page/types")
    expect(maria.get_by_text("CM Maintenance", exact=True).first).to_be_visible(); maria.get_by_role("link", name="Repair").click()
    expect(maria.get_by_text("Photo of the repair")).to_be_visible(); shot(maria, "case-type"); done("a case manager sees a type's workflow in the control panel")
    adm = person("admin")
    clumsy(b, URL)
    done("seeded walk through Night Orchard and Pressroom")
    slow = adm.context.new_page()
    slow.on("pageerror", lambda e: problems.append(f"slow browser: {e}"))
    slow.goto(URL + "/suite/")
    expect(slow.get_by_role("heading", name="Home")).to_be_visible()
    designer_edits(adm, URL, TAG)
    roundtrips(adm, URL, TAG)
    workbench_walk(adm, URL, TAG)
    record_walk(adm, URL, TAG)
    done("seeded Workbench and record walks")
    expression_edits(slow)
    paper = adm.context.new_page()
    print_pages(paper, URL)
    spreadsheet_viewer(paper, URL)
    word_viewer(paper, URL)
    paper.close()
    large_screens(slow)
    slow_browser(slow, URL)
    slow_designer(adm, URL, TAG)
    slow.close()
    done("lost replies, duplicate paging, pending uploads and model drafts")
    readers = [person(user) for user in ("admin", "dee", "ana")]
    keyboard_pages(*readers, URL)
    for page in readers: page.context.close()
    done("axe and keyboard on admin, editor, planner and worker pages")
    network_walk(b, URL, PW)
    done("network failures, late pages and a lost save")
    late = person("admin"); late_browser(late, URL); late.context.close()
    done("answers that arrive after leaving open nothing, move no one and keep the warning about unsaved work")
    choices = adm.evaluate("""async () => {
      const {render} = await import('/suite/static/render.js');
      const saves = [];
      const field = (type, n, searchDisplay) => render({
        '#t':type, '#id':'zones', label:'Zones', choiceValue:{}, searchDisplay,
        choiceLabels:Array.from({length:n}, (_,i) => 'Zone ' + (i+1)),
        choiceValues:Array.from({length:n}, (_,i) => i+101), value:101
      }, {send:(_, event) => saves.push(event.value)});
      const search = el => el.querySelector('input[type=search]');
      const modes = [[11], [12], [11,'ON'], [12,'OFF']].map(args => !!search(field('dropdownField', ...args)));
      const visible = [];
      const none = ['radioButtonField','checkboxField'].map(type => !!search(field(type, 12, 'ON')));
      for (const type of ['dropdownField','multipleDropdownField']) {
        const el = field(type, 12, 'AUTO'), input = search(el);
        document.body.append(el);
        input.value = 'ZONE 12';
        input.dispatchEvent(new Event('input'));
        const select = el.querySelector('select');
        const items = [...el.querySelectorAll('option:not([value=""]), .opts label')];
        visible.push(items.filter(x => !x.hidden).map(x => x.textContent));
        if (select) { select.value = '12'; select.dispatchEvent(new Event('change')); }
        else items[11].querySelector('input').click();
        input.value = '';
        input.dispatchEvent(new Event('input'));
        if (items.some(x => x.hidden)) throw Error('Clearing search left hidden choices');
        el.remove();
      }
      return {modes, none, visible, saves};
    }""")
    first, last = {"recordChoice":101}, {"recordChoice":112}
    assert choices == dict(modes=[False,True,True,False],none=[False,False],visible=[["Zone 12"]]*2,saves=[last,[first,last]]), choices
    done("dropdown search filters loaded labels locally and preserves hidden selections; radio and checkbox lists have none")
    def preview_grid(data):
        adm.evaluate("""async data => {
          const {runScreen} = await import('/suite/static/render.js');
          const {api} = await import('/suite/static/core.js');
          const el = document.createElement('div');
          el.id = 'grid-test';
          document.body.append(el);
          const expression = `a!gridField(showExportButton:true(),pageSize:1,data:${data},columns:a!gridColumn(label:"Number",value:fv!row))`;
          runScreen(el, await api('POST','screen',{kind:'preview',expression}), {});
        }""",data)
    preview_grid("{1,2}")
    with adm.expect_download() as grid_file:
        adm.get_by_role("link",name="Export CSV").click()
    with grid_file.value.path().open(encoding="utf-8-sig",newline="") as f:
        assert list(csv.reader(f)) == [["Number"],["1"],["2"]]
    adm.locator("#grid-test").evaluate("el => el.remove()")
    done("custom grid downloads both pages")
    preview_grid("todatasubset({1,2},a!pagingInfo(1,1))")
    adm.get_by_role("link",name="Export Excel").click()
    expect(adm.locator(".toast.bad").filter(has_text="pagingSaveInto")).to_be_visible()
    problems.remove("admin: Failed to load resource: the server responded with a status of 400 (Bad Request)")
    adm.locator("#grid-test").evaluate("el => el.remove()")
    done("custom grid explains why the next page is unavailable")
    adm.evaluate("""async () => {
      const {runScreen} = await import('/suite/static/render.js');
      const el = document.createElement('div');
      el.id = 'history-test';
      document.body.append(el);
      const entry = day => ({at:'2026-02-0'+day+' 10:00:00', label:'Visit '+day, actor:'Lee'});
      const ui = {'#t':'eventHistoryListField','#id':'visits',events:[entry(3), entry(1)],
        more:true, showSearchBox:true, showReverseSortButton:true};
      runScreen(el, {screen:'sample',ui}, {event: async e => {
        if (e.historyPage !== 1 || e.id !== 'visits') throw Error('Wrong history request');
        return {events:[entry(2)],more:false};
      }});
    }""")
    history = adm.locator("#history-test")
    history.get_by_role("button",name="Show oldest first").click()
    history.get_by_label("Search events").fill("Visit 2")
    history.get_by_role("button",name="Load more events").click()
    expect(history.locator("strong")).to_have_text("Visit 2")
    expect(history.get_by_role("button",name="Load more events")).to_be_hidden()
    history.get_by_label("Search events").clear()
    expect(history.locator("strong")).to_have_text(["Visit 1","Visit 2","Visit 3"])
    history.evaluate("el => el.remove()")
    done("event pages merge by time and preserve search and order")
    adm.evaluate("""async () => {
      const {runScreen} = await import('/suite/static/render.js');
      const {api} = await import('/suite/static/core.js');
      const el = document.createElement('div');
      el.id = 'settings-test';
      document.body.append(el);
      const expression = `a!localVariables(local!n: 0, local!code: "x", a!formLayout(
        titleBar: "Order", isTitleBarFixed: true, isButtonFooterFixed: true,
        contents: {
          a!textField(label: "Code", helpTooltip: "Printed on the box", value: local!code, saveInto: local!code),
          a!textField(label: "Saved", readOnly: true, value: "Times " & local!n),
          a!sectionLayout(label: "Parts", labelSize: "SMALL", labelHeadingTag: "H4", divider: "ABOVE", isCollapsible: true, isInitiallyCollapsed: true,
            contents: a!textField(label: "Part", readOnly: true, value: "Lid"),
            validations: a!validationMessage(message: "Add a part first", validateAfter: "SUBMIT"))
        },
        buttons: a!buttonLayout(primaryButtons: {
          a!buttonWidget(label: "Count", confirmMessage: "Count it?", confirmButtonLabel: "Do it", cancelButtonLabel: "Leave it", value: local!n + 1, saveInto: local!n),
          a!buttonWidget(label: "Check", validate: true, saveInto: a!save(local!n, 9))
        })))`;
      runScreen(el, await api('POST', 'screen', {kind: 'preview', expression}), {});
    }""")
    form = adm.locator("#settings-test")
    help_icon = form.get_by_role("button", name="Help", exact=True)
    expect(form.get_by_role("tooltip")).to_be_hidden()
    help_icon.focus(); expect(form.get_by_role("tooltip")).to_have_text("Printed on the box")
    adm.keyboard.press("Escape"); expect(form.get_by_role("tooltip")).to_be_hidden()
    ask = adm.get_by_role("dialog", name="Confirm")
    form.get_by_role("button", name="Count").click(); ask.get_by_role("button", name="Leave it").click(); expect(ask).to_have_count(0)
    expect(form.get_by_text("Times 0")).to_be_visible()
    form.get_by_role("button", name="Count").click(); ask.get_by_role("button", name="Do it").click()
    expect(form.get_by_text("Times 1")).to_be_visible()
    done("a button asks with its own words, and a help icon explains a field")
    expect(form.get_by_text("Add a part first")).to_have_count(0)
    form.get_by_role("button", name="Check").click()
    expect(form.get_by_text("Add a part first")).to_be_visible()
    expect(form.get_by_text("Times 1")).to_be_visible()
    done("a folded section opens to show why the form can't go on")
    form.evaluate("el => el.remove()")
    adm.evaluate("""async () => {
      const {runScreen} = await import('/suite/static/render.js');
      const {api} = await import('/suite/static/core.js');
      const el = document.createElement('div');
      el.id = 'styled-test';
      document.body.append(el);
      window.hacked = 0;
      const bad = `<p>Old <b>text</b></p><img src=x onerror="window.hacked=1"><a href="javascript:window.hacked=2">link</a><p style="text-align: center">middle</p>`.replaceAll('"', '""');
      const expression = `a!localVariables(local!t: "${bad}", {
        a!styledTextEditorField(label: "Body", value: local!t, saveInto: local!t, placeholder: "Write here"),
        a!styledTextEditorField(label: "Shown", readOnly: true, value: local!t),
        a!textField(label: "Raw", readOnly: true, value: local!t)})`;
      runScreen(el, await api('POST', 'screen', {kind: 'preview', expression}), {});
    }""")
    styled = adm.locator("#styled-test"); box = styled.get_by_role("textbox", name="Body")
    expect(box.locator("b")).to_have_text("text"); expect(styled.locator("img")).to_have_count(0); expect(box.locator("a")).not_to_have_attribute("href", re.compile("."))
    eq = lambda a, b: (_ for _ in ()).throw(AssertionError((a, b))) if a != b else None
    eq(box.locator("p").nth(1).evaluate("e => e.style.textAlign"), "center")
    box.click(); adm.keyboard.press("Control+A"); adm.keyboard.type("New words ")
    styled.get_by_role("button", name="Bold", exact=True).click(); adm.keyboard.type("bold")
    expect(styled.get_by_role("button", name="Bold", exact=True)).to_have_attribute("aria-pressed", "true")
    box.evaluate("e => e.blur()")
    shown = styled.locator(".styled:not(.styled-box)")
    expect(shown).to_have_text("New words bold"); expect(shown.locator("b, strong")).to_have_text("bold")
    expect(styled.get_by_text(re.compile("New words.*<b>bold</b>"))).to_be_visible()
    box = styled.get_by_role("textbox", name="Body"); box.click(); adm.keyboard.press("Control+A"); adm.keyboard.press("Delete"); box.evaluate("e => e.blur()")
    expect(shown).to_have_text("–")
    eq(adm.evaluate("window.hacked"), 0)
    styled.evaluate("el => el.remove()")
    done("styled text is edited with formatting and shown safely")
    # Use the real event queue with a held response, including a repeatable submit.
    adm.evaluate("""async () => {
      const {runScreen} = await import('/suite/static/render.js');
      const el = document.createElement('div');
      document.body.append(el);
      window.clicks = []; el.id = 'batch';
      const links = Array.from({length: 250}, (_, i) => ({'#t':'dynamicLink','#id':'l'+i,label:'Item '+i}));
      const ui = [{'#t':'linkField',links},{'#t':'buttonWidget','#id':'go',label:'Send batch',submit:true}];
      runScreen(el, {screen:'sample',ui}, {event: async e => {
        window.clicks.push(e.id);
        if (e.submit) await new Promise(resolve => {window.releaseSubmit = resolve; el.dataset.submitting = "yes"});
        return {revision:e.revision+1};
      }});
    }""")
    adm.get_by_role("button",name="Next links").click()
    expect(adm.get_by_role("button",name="Item 100",exact=True)).to_be_visible()
    adm.get_by_placeholder("Find a link").fill("Item 245")
    adm.get_by_role("button",name="Item 245",exact=True).click()
    adm.get_by_role("button",name="Send batch").evaluate("b => { b.click(); b.click(); }")
    expect(adm.locator("#batch")).to_have_attribute("data-submitting", "yes")
    adm.evaluate("window.releaseSubmit()")
    expect(adm.locator("#batch.busy")).to_have_count(0)
    assert adm.evaluate("window.clicks") == ["l245","go"]
    done("paging and filtering keep original link IDs and a double submit runs once")
    # Lost answers, an ended session and Back, on pages with work that isn't saved
    kept = person("admin"); before = len(problems)
    kept.evaluate("""async () => {
      const {runScreen} = await import('/suite/static/render.js');
      const {api} = await import('/suite/static/core.js');
      const el = document.createElement('div');
      document.querySelector('main').append(el);
      const expression = `a!localVariables(local!t: "", local!n: 0, {
        a!textField(label: "Words", value: local!t, saveInto: local!t),
        a!textField(label: "Heard", readOnly: true, value: local!t),
        a!textField(label: "Count", readOnly: true, value: local!n),
        a!buttonWidget(label: "Add one", saveInto: a!save(local!n, local!n + 1))})`;
      runScreen(el, await api('POST', 'screen', {kind: 'preview', expression}), {});
    }""")
    lost = []
    def lose(route):
        # The server does the work, but the answer never arrives
        if len(lost) < 2: lost.append(route.request.post_data_json["key"]); route.fetch(); route.abort()
        else: route.continue_()
    kept.route("**/suite/api/event", lose)
    kept.get_by_label("Words").fill("still here"); kept.get_by_role("button", name="Add one").click()
    expect(kept.locator(".screen").get_by_text("still here", exact=True)).to_be_visible()
    kept.get_by_role("button", name="Add one").click()
    expect(kept.locator(".screen").get_by_text("2", exact=True)).to_be_visible()
    kept.unroute("**/suite/api/event"); assert len(lost) == 2, lost
    done("typing and presses whose answers are lost arrive once")
    # Fully offline for a while: a press, then typing. Back online the next press sends the typing first and counts once
    kept.route("**/suite/api/event", lambda route: route.abort())
    screen = kept.locator(".screen").filter(has=kept.get_by_label("Words"))
    kept.get_by_role("button", name="Add one").click()
    expect(screen).to_have_class(re.compile(r"\bbusy\b"))
    expect(screen).not_to_have_class(re.compile(r"\bbusy\b"), timeout=8500)
    kept.get_by_label("Words").fill("typed offline"); kept.get_by_label("Words").blur()
    expect(screen).to_have_class(re.compile(r"\bbusy\b"))
    expect(screen).not_to_have_class(re.compile(r"\bbusy\b"), timeout=8500)
    kept.unroute("**/suite/api/event"); kept.get_by_role("button", name="Add one").click()
    expect(kept.locator(".screen").get_by_text("typed offline", exact=True)).to_be_visible(); expect(kept.locator(".screen").get_by_text("3", exact=True)).to_be_visible()
    done("a press after a time without connection isn't lost")
    kept.context.clear_cookies(); kept.get_by_label("Words").fill("after lunch"); kept.get_by_role("button", name="Add one").click()
    expect(kept.get_by_label("Username")).to_be_visible(); expect(kept.get_by_role("status").get_by_text("Your session ended, so the page was cleared")).to_be_visible()
    expect(kept.locator(".screen")).to_have_count(0); assert "after lunch" not in kept.content() and "typed offline" not in kept.content()
    shot(kept, "session-ended")
    kept.get_by_label("Username").fill("admin"); kept.get_by_label("Password").fill(PW); kept.get_by_role("button", name="Sign in", exact=True).click()
    expect(kept.get_by_role("heading", name="Home")).to_be_visible(); expect(kept.get_by_text("Your session ended, so the page was cleared")).to_have_count(0)
    done("when a session ends, the form and what was typed are cleared")
    kept.goto(f"{URL}/suite/design/objects"); kept.wait_for_load_state("networkidle")
    limit = next(o["uuid"] for o in kept.evaluate("fetch('/suite/api/studio/objects').then(r => r.json())") if o["name"] == "EQ_APPROVAL_LIMIT")
    kept.evaluate("async p => (await import('/suite/static/core.js')).go(p)", f"/suite/design/object/{limit}")
    kept.get_by_label("Value").fill("4321"); kept.once("dialog", lambda d: d.dismiss()); back(kept)
    expect(kept.get_by_label("Value")).to_have_value("4321"); assert kept.url.endswith(limit), kept.url
    kept.once("dialog", lambda d: d.accept()); kept.evaluate("history.back()"); kept.wait_for_url("**/design/objects"); expect(kept.get_by_role("heading", name="EQ_APPROVAL_LIMIT")).to_have_count(0); expect(kept.locator(".objects tbody tr").first).to_be_visible()
    done("Back asks before leaving unsaved design work")
    # A slow page must not replace the one opened after it
    hold_reply(kept, "home")
    kept.evaluate("async () => { const c = await import('/suite/static/core.js'); c.go('/suite/'); }")
    wait_for_reply(kept, "home")
    kept.evaluate("async () => { const c = await import('/suite/static/core.js'); c.go('/suite/admin/users'); }"); expect(kept.get_by_role("heading", name="Users", exact=True)).to_be_visible()
    release_reply(kept); expect(kept.get_by_role("heading", name="Users", exact=True)).to_be_visible()
    done("a page that loads late doesn't replace the one opened after it")
    # The same in Workbench, where opening an application also settles its address
    some_app = next(o["uuid"] for o in kept.evaluate("fetch('/suite/api/studio/objects').then(r => r.json())") if o["kind"] == "application")
    kept.goto(f"{URL}/suite/design"); expect(kept.get_by_role("button", name="New Application")).to_be_visible()
    kept.evaluate("id => localStorage.removeItem('pp-app-' + id)", some_app)
    hold_reply(kept, "studio/objects/" + some_app)
    jump = "async p => { (await import('/suite/static/core.js')).go(p); }"
    kept.evaluate(jump, f"/suite/design/app/{some_app}")
    wait_for_reply(kept, "studio/objects/" + some_app)
    assert kept.evaluate("window.replyCount") == 1
    kept.evaluate(jump, f"/suite/design/app/{some_app}/build"); expect(kept.locator(".objects-box")).to_be_visible()
    release_reply(kept)
    expect(kept.locator(".objects-box")).to_be_visible(); assert kept.url.endswith("/build"), kept.url
    done("an application that opens late doesn't leave Build")
    problems[before:] = [x for x in problems[before:] if "Failed to load resource" not in x]
    kept.context.close()
    expired = person("admin")
    expired.evaluate("""async () => {
      const {dialog} = await import('/suite/static/core.js');
      dialog('Editing a form',document.createElement('textarea'));
    }""")
    expired.context.clear_cookies()
    expired.evaluate("async () => { const {api} = await import('/suite/static/core.js'); await api('GET','me').catch(()=>{}); }")
    expect(expired.get_by_label("Username")).to_be_visible()
    expect(expired.locator("dialog[open]")).to_have_count(0)
    expired.context.close()
    done("session expiry closes the old form and leaves sign-in accessible")
    adm.goto(f"{URL}/suite/admin/health")
    expect(adm.get_by_role("heading",name=default["healthcheck"])).to_be_visible()
    expect(adm.get_by_text("Process cleanup disabled",exact=True)).to_be_visible()
    with adm.expect_download() as report:
        adm.get_by_role("button",name="Download JSON").click()
    assert b'Process cleanup disabled' in report.value.path().read_bytes()
    done("the risk report displays and downloads risks")
    for page in "overview users groups signin keys plugins processes jobs deployments outbox mailboxes files audit logs settings".split():
        adm.goto(f"{URL}/suite/admin/{page}"); expect(adm.locator(".side-nav")).to_be_visible(); expect(adm.locator("h1")).to_be_visible(); shot(adm, "admin-" + page)
    unused_files(adm, URL)
    adm.goto(f"{URL}/suite/admin/files"); adm.get_by_role("button",name="Look for unused files").click(); expect(adm.get_by_text("No unused files.")).to_be_visible()
    adm.goto(f"{URL}/suite/admin/settings")
    setting = adm.get_by_role("row").filter(has_text="export.max-rows")
    change = setting.get_by_role("button", name="Change")
    change.click()
    value = adm.get_by_label("Database value")
    value.fill("27")
    adm.get_by_role("button", name="Cancel").click()
    expect(setting).to_contain_text("100000")
    change.click()
    value.fill("27")
    adm.get_by_role("button", name="Save", exact=True).click()
    expect(setting).to_contain_text("Database")
    adm.reload()
    expect(setting).to_contain_text("27")
    change.click()
    adm.get_by_role("button", name="Restore default").click()
    expect(setting).to_contain_text("100000")
    expect(adm.get_by_role("row").filter(has_text="secret.key").get_by_role("button")).to_have_count(0)
    done("cancel, change and restore an admin setting")
    terminology = adm.get_by_role("row").filter(has_text="ui.terminology")
    edit_names = terminology.get_by_role("button", name="Change")
    tab = adm.locator('nav[aria-label="Main"] a[href="/suite/design"]')
    expect(tab).to_have_accessible_name(default["designer"])
    edit_names.click()
    adm.get_by_label("Database value").select_option("industry")
    adm.get_by_role("button", name="Cancel").click()
    expect(tab).to_have_accessible_name(default["designer"])
    edit_names.click()
    expect(adm.get_by_label("Database value")).to_have_value("papillon")
    adm.get_by_label("Database value").select_option("industry")
    adm.get_by_role("button", name="Save", exact=True).click()
    expect(tab).to_have_accessible_name(names["designer"]["industry"])
    adm.reload()
    expect(tab).to_have_accessible_name(names["designer"]["industry"])
    check_terms(adm, maria, URL, names, "industry")
    edit_names.click()
    adm.get_by_role("button", name="Restore default").click()
    expect(tab).to_have_accessible_name(default["designer"])
    check_terms(adm, maria, URL, names, "papillon")
    done(f"all {len(names)} product labels follow the saved terminology and restored default")
    adm.get_by_role("row").filter(has=adm.locator("code", has_text=re.compile(r"^login\.notice$"))).get_by_role("button", name="Change").click()
    adm.get_by_label("Database value").fill("Authorized use only.\n\nUse means consent to monitoring.")
    adm.get_by_role("button", name="Save", exact=True).click()
    expect(adm.get_by_role("row").filter(has=adm.locator("code", has_text=re.compile(r"^login\.notice$")))).to_contain_text("Database")
    visitor = b.new_context().new_page(); visitor.set_default_timeout(10000); visitor.goto(URL + "/suite/")
    expect(visitor.get_by_role("heading", name="Notice")).to_be_visible(); expect(visitor.get_by_text("Use means consent to monitoring.")).to_be_visible()
    expect(visitor.get_by_label("Password")).to_have_count(0)
    visitor.get_by_role("button", name="I agree").click()
    visitor.get_by_label("Username").fill("ben"); visitor.get_by_label("Password").fill(PW); visitor.get_by_role("button", name="Sign in").click()
    expect(visitor.get_by_role("heading", name="Home")).to_be_visible(); visitor.context.close()
    adm.get_by_role("row").filter(has=adm.locator("code", has_text=re.compile(r"^login\.notice$"))).get_by_role("button", name="Change").click()
    adm.get_by_role("button", name="Restore default").click()
    expect(adm.get_by_role("row").filter(has=adm.locator("code", has_text=re.compile(r"^login\.notice$")))).to_contain_text("Default")
    done("a sign-in notice must be accepted before the sign-in form")
    marking_row = lambda: adm.get_by_role("row").filter(has=adm.locator("code", has_text=re.compile(r"^marking\.text$")))
    marking_row().get_by_role("button", name="Change").click()
    adm.get_by_label("Database value").fill("CUI")
    adm.get_by_role("button", name="Save", exact=True).click()
    expect(marking_row()).to_contain_text("Database")
    visitor = b.new_context(viewport={"width": 390, "height": 844}).new_page(); visitor.set_default_timeout(10000); visitor.goto(URL + "/suite/")
    expect(visitor.locator(".marking.top")).to_have_text("CUI"); expect(visitor.locator(".marking.bottom")).to_have_text("CUI")
    top = visitor.locator(".marking.top").bounding_box(); assert top["y"] == 0 and top["height"] > 10, top
    assert visitor.evaluate("document.documentElement.scrollWidth <= innerWidth"), "the marking makes the phone page scroll sideways"
    visitor.context.close()
    adm.goto(f"{URL}/suite/design"); expect(adm.locator(".marking.top")).to_be_visible()
    adm.goto(f"{URL}/suite/admin/settings")
    marking_row().get_by_role("button", name="Change").click()
    adm.get_by_role("button", name="Restore default").click()
    expect(marking_row()).to_contain_text("Default")
    adm.reload(); expect(adm.locator(".marking")).to_have_count(0)
    done("a system marking shows at the top and bottom of every page, signed in or not")
    adm.goto(f"{URL}/suite/admin/branding")
    environment = adm.get_by_label("Environment name")
    saved = environment.input_value()
    environment.fill(TAG)
    adm.once("dialog", lambda d: d.dismiss())
    adm.get_by_role("link", name="Incoming mail").click()
    expect(environment).to_have_value(TAG)
    environment.fill(saved)
    adm.get_by_role("link", name="Incoming mail").click()
    adm.get_by_role("button", name="New mailbox").click()
    adm.keyboard.press("Escape")
    expect(adm.locator("dialog[open]")).to_have_count(0)
    adm.get_by_role("button", name="New mailbox").click()
    mail_form = adm.get_by_role("dialog", name="New mailbox")
    expect(mail_form.get_by_label("Port")).to_have_value("993")
    mail_form.get_by_label("IMAP server").fill("mail.example.org")
    adm.once("dialog", lambda d: d.dismiss())
    adm.keyboard.press("Escape")
    expect(mail_form.get_by_label("IMAP server")).to_have_value("mail.example.org")
    adm.once("dialog", lambda d: d.dismiss())
    back(adm)
    expect(mail_form.get_by_label("IMAP server")).to_have_value("mail.example.org")
    mail_form.get_by_role("button", name="Cancel").click()
    expect(adm.get_by_text("No mailboxes.")).to_be_visible()
    done("cancel a new IMAP mailbox without saving it")
    adm.goto(f"{URL}/suite/admin/keys")
    adm.get_by_role("button", name="New key").click()
    key_form = adm.get_by_role("dialog", name="New API key")
    key_form.get_by_label("Name", exact=True).fill(TAG)
    key_form.get_by_label("Acts as user").fill("ben")
    days = key_form.get_by_label("Expires after (days)")
    days.fill("0")
    key_form.get_by_role("button", name="Create").click()
    expect(key_form).to_be_visible()
    days.fill("7")
    key_form.get_by_role("button", name="Create").click()
    adm.get_by_role("dialog").get_by_role("button", name="Done").click()
    key_row = adm.get_by_role("row").filter(has_text=TAG)
    expect(key_row.get_by_role("cell").nth(4)).not_to_have_text("Never")
    key_row.get_by_role("button", name="Revoke").click()
    adm.get_by_role("dialog").get_by_role("button", name="Revoke").click()
    expect(key_row).to_have_count(0)
    done("a dated API key can be created and revoked")
    login = URL + "/suite/api/login"
    for _ in range(5):
        assert adm.request.post(login, data={"username": "ben", "password": "wrong"}).status == 401
    adm.goto(f"{URL}/suite/admin/signin")
    failures = adm.get_by_role("row").filter(has_text="ben").filter(has_text="Failed")
    expect(failures).to_have_count(5)
    adm.goto(f"{URL}/suite/admin/users")
    unlock = adm.get_by_role("row").filter(has_text="ben").get_by_role("button", name="Unlock")
    unlock.click()
    adm.get_by_role("button", name="Cancel").click()
    unlock.click()
    adm.get_by_role("dialog").get_by_role("button", name="Unlock").click()
    expect(unlock).to_have_count(0)
    adm.goto(f"{URL}/suite/admin/signin")
    expect(adm.get_by_role("row").filter(has_text="ben").filter(has_text="Success").first).to_be_visible()
    expect(failures).to_have_count(0)
    done("recent sign-ins retain successes when an administrator clears failures")
    size = adm.viewport_size
    adm.set_viewport_size({"width": 390, "height": 844})
    for page in ("users", "processes"):
        adm.goto(f"{URL}/suite/admin/{page}")
        expect(adm.locator(".list-table tbody tr").first).to_be_visible()
        assert adm.locator(".list-table .scroll").first.evaluate("e => e.scrollWidth <= e.clientWidth")
        assert adm.locator(".list-table tbody td").first.evaluate("e => getComputedStyle(e, '::before').content.includes(e.dataset.heading)")
    adm.set_viewport_size(size)
    adm.goto(f"{URL}/suite/admin/processes/999999999999")
    expect(adm.get_by_role("heading", name="Process not found")).to_be_visible()
    problems.remove("admin: Failed to load resource: the server responded with a status of 404 (Not Found)")  # The process that isn't there
    adm.goto(f"{URL}/suite/admin/calendar")
    adm.get_by_label("Friday").uncheck()
    adm.get_by_label("Opening time").fill("")
    adm.get_by_role("button", name="Save calendar").click()
    expect(adm.get_by_label("Opening time")).to_be_focused()
    adm.get_by_label("Opening time").fill("08:30")
    adm.get_by_label("Holidays").fill("2026-12-25\n\n2026-02-29")
    adm.get_by_role("button", name="Save calendar").click()
    expect(adm.get_by_text(re.compile("Holidays, line 3"))).to_be_visible()
    expect(adm.get_by_label("Holidays")).to_be_focused()
    adm.get_by_label("Holidays").fill("2026-12-25")
    adm.once("dialog", lambda d: d.dismiss())
    adm.get_by_role("link", name="Branding", exact=True).click()
    expect(adm.get_by_label("Holidays")).to_have_value("2026-12-25")
    adm.get_by_role("button", name="Save calendar").click()
    expect(adm.get_by_text("Business calendar saved")).to_be_visible()
    adm.reload()
    expect(adm.get_by_label("Friday")).not_to_be_checked()
    expect(adm.get_by_label("Opening time")).to_have_value("08:30")
    expect(adm.get_by_label("Holidays")).to_have_value("2026-12-25")
    adm.get_by_label("Friday").check()
    adm.get_by_role("button", name="Cancel").click()
    expect(adm.get_by_label("Friday")).not_to_be_checked()
    done("the business calendar survives reload and cancels unsaved edits")
    adm.goto(f"{URL}/suite/admin/plugins"); adm.get_by_role("button", name="Add stand-in").first.click()
    expect(adm.get_by_role("dialog")).to_contain_text("Function name or step type"); adm.keyboard.press("Escape")
    done("the plug-ins page offers stand-ins")
    done("every admin page opens")
    builders.upgrade(adm, URL); done("cancel an upgrade in Admin and confirm it in Monitor")
    builders.daily_pages(adm, URL); done("phone layouts, task search, feed drafts and keyboard record views")
    builders.concurrent_editors(adm, URL); done("process priority, two editors and two task submissions")
    builders.mail_inputs(adm, URL); done("edit, cancel, undo and publish new inputs on an existing mail step")
    builders.gateway_chain(adm, URL); done("open the selected XOR task on submission")
    builders.stuck_join(adm, URL); done("Monitor names a stuck join and its missing input")
    builders.scheduled_repair(adm, URL); done("publish and reopen a timer start, cancel a repair and resume from Monitor")
    builders.insights(adm, URL, person("dee"))
    problems.remove("admin: Failed to load resource: the server responded with a status of 400 (Bad Request)")  # Deliberately rejected second page
    done("combine process insights, cancel and retry, restrict gateway details and download CSV")
    builders.timing_history(adm, URL); done("warn on timing rollover and preserve visit totals in CSV")
    builders.membership(adm, URL); done("group rules add and remove matches while keeping direct members")
    builders.packaged_membership(adm, URL); done("package a subgroup, cancel removal, then remove and reopen")
    builders.paged_download(adm, URL); done("download a manual grid without changing page and search the archive")
    builders.event_history(adm, URL); done("an interface and record page show the same changed values")
    builders.entity_query(adm, URL); done("an entity query previews totals, reopens, cancels and undoes")
    builders.import_table(adm, URL); done("review, cancel and import an existing table")
    builders.news(adm, URL); done("a post on a record appears in News")
    builders.charts(adm, URL); done("scatter, organisation and hierarchy browsers render and save")
    builders.nested_navigation(adm, URL); done("nested menus and direct links work with both navigation layouts")
    builders.visibility(adm, URL); done("page and group rules apply to links and open screens")
    builders.profiles(adm, URL); done("CSS profiles preview, undo, save, update and delete")
    builders.branding(adm, URL); done("site name, colours and account options persist")
    builders.environment(adm, URL); done("public sign-in and Home use the saved branding")
    builders.layout(adm, URL); done("responsive layout, card, stamp and image styling")
    builders.typing(adm, URL); done("typing is saved as it goes and a picker offers what its rule suggests")
    builders.portal(adm, URL); done("portal settings, navigation and typed URL inputs work for a signed-out visitor")
    b.close()
for x in problems: print("  FAIL ", x)
sys.exit(bool(problems))
