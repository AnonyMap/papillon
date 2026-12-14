"""Drives the demo in a real browser, as four people. tests/all.sh runs this in a container.

Usage: browser.py [URL] [screenshot folder]
"""
import re, sys, time
from playwright.sync_api import sync_playwright, expect
URL, OUT = (sys.argv + ["http://127.0.0.1:8080", "/tmp"])[1:3] if len(sys.argv) > 2 else ((sys.argv + ["http://127.0.0.1:8080"])[1], None)
PW, TAG, problems = "papillon-demo", f"T{int(time.time()) % 100000}", []

with sync_playwright() as p:
    b = p.chromium.launch()
    def person(name, **size):
        g = b.new_context(viewport={"width": 1400, "height": 900, **size}).new_page(); g.set_default_timeout(10000)
        g.on("pageerror", lambda e: problems.append(f"{name}: {e}"))
        g.on("console", lambda m: problems.append(f"{name}: {m.text}") if m.type == "error" and "401" not in m.text else None)
        g.goto(URL + "/suite/"); g.get_by_label("Username").fill(name); g.get_by_label("Password").fill(PW); g.get_by_role("button", name="Sign in").click()
        expect(g.get_by_role("heading", name="Home")).to_be_visible(); return g
    def shot(g, n):
        if OUT: g.screenshot(path=f"{OUT}/{n}.png")
    def done(t): print("  ok   ", t)

    ana = person("ana")
    ana.get_by_role("link", name="Equipment").click(); expect(ana.locator("table tbody tr").first).to_be_visible(); shot(ana, "dashboard")
    ana.get_by_role("link", name="New request").click(); ana.get_by_role("button", name="Send request").click()
    expect(ana.get_by_text("Title is required")).to_be_visible(); expect(ana.get_by_label("Title")).to_be_focused(); done("an empty form shows what is missing")
    title = f"Desks {TAG} <i>"
    ana.get_by_label("Title").fill(title); ana.get_by_label("Category").select_option(index=1); ana.get_by_label("Quantity").fill("4"); ana.get_by_label("Estimated cost").fill("2400"); ana.get_by_label("Reason").fill("New room")
    expect(ana.get_by_text("This request will need approval")).to_be_visible(); done("the form reacts while being filled in")
    ana.get_by_role("button", name="Send request").click(); ana.get_by_role("link", name=title).click()
    expect(ana.get_by_role("heading", name=title)).to_be_visible(); expect(ana.get_by_text("Submitted")).to_be_visible(); shot(ana, "record"); done("the request becomes a record")

    ben = person("ben"); ben.get_by_role("link", name="Approve request").last.click(); ben.get_by_label("Note").fill("Good idea"); ben.get_by_role("button", name="Approve").click()
    expect(ben.get_by_role("heading", name="Home")).to_be_visible(); ana.reload(); expect(ana.get_by_text("Good idea")).to_be_visible(); done("the approver's decision reaches the requester")

    phone = person("ana", width=390, height=844); phone.get_by_role("link", name="Equipment").click(); expect(phone.locator("table")).to_be_visible()
    assert phone.evaluate("document.documentElement.scrollWidth <= innerWidth"), "the page is wider than a phone"; shot(phone, "phone"); done("it fits a phone")

    dee = person("dee"); dee.get_by_role("link", name="Studio").click(); expect(dee.get_by_role("link", name="Equipment Requests")).to_be_visible()
    def create(button, name):
        button.click(); d = dee.get_by_role("dialog"); d.get_by_label("Name", exact=True).fill(name); d.get_by_role("button", name="Create").click()
    create(dee.get_by_role("button", name="New application"), f"App {TAG}"); expect(dee.get_by_role("heading", name=f"App {TAG}")).to_be_visible(); app = dee.url
    def new(kind, name): dee.goto(app); dee.locator("summary", has_text="New").click(); create(dee.locator(".menu-list button", has_text=re.compile(f"^{kind}$")), name)
    new("Interface", TAG + "_Form"); pal = lambda n: dee.locator(".pal button", has_text=n).first
    expect(dee.locator(".canvas [data-cid]").first).to_be_visible()
    pal("Text").click(); dee.locator(".canvas input").first.click(); dee.get_by_label("Label", exact=True).fill('A "quoted" é'); dee.keyboard.press("Tab")
    expect(dee.locator(".canvas").get_by_text('A "quoted" é')).to_be_visible()
    pal("Paragraph").drag_to(dee.locator(".canvas input").first); expect(dee.locator(".canvas textarea")).to_be_visible(); shot(dee, "designer")
    dee.get_by_role("button", name="Save", exact=True).click(); expect(dee.get_by_text("Saved")).to_be_visible(); dee.reload(); expect(dee.locator(".canvas textarea")).to_be_visible(); done("an interface is built by dragging and saved")
    new("Process model", TAG + " Flow"); dee.locator(".node").first.click(); pal("Script task").click(); dee.get_by_label("Name", exact=True).fill("Do it"); dee.keyboard.press("Tab")
    dee.get_by_role("button", name="Save", exact=True).click(); expect(dee.get_by_text("Saved")).to_be_visible(); dee.reload(); expect(dee.locator(".node")).to_have_count(3); expect(dee.locator(".flow")).to_have_count(2); shot(dee, "modeler"); done("a process is drawn and saved")

    adm = person("admin")
    for page in "overview users groups keys processes jobs deployments outbox audit logs settings".split():
        adm.goto(f"{URL}/suite/admin/{page}"); expect(adm.locator(".side-nav")).to_be_visible(); expect(adm.locator("h1")).to_be_visible(); shot(adm, "admin-" + page)
    done("every admin page opens")
    b.close()
for x in problems: print("  FAIL ", x)
sys.exit(bool(problems))
