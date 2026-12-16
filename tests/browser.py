"""Drives the demo in a real browser, as four people. tests/all.sh runs this in a container.

Usage: browser.py [URL] [screenshot folder]
"""
import csv, re, sys, time
from playwright.sync_api import sync_playwright, expect
from studio import studio
import builders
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

    ana = person("ana")
    for choice in ("Cancel", "Sign out others"):
        ana.locator("details.menu summary").first.click()
        ana.get_by_role("button", name="Sign out of other devices").click()
        ana.get_by_role("dialog").get_by_role("button", name=choice).click()
        expect(ana.get_by_role("dialog")).to_have_count(0)
        assert idle.request.get(URL + "/suite/api/me").status == (200 if choice == "Cancel" else 401)
    idle.context.close()
    done("signing out other devices requires confirmation")
    ana.get_by_role("link", name="Equipment").click(); expect(ana.locator("table tbody tr").first).to_be_visible(); shot(ana, "dashboard")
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

    phone = person("ana", width=390, height=844); phone.get_by_role("link", name="Equipment").click(); expect(phone.locator("table")).to_be_visible()
    assert phone.evaluate("document.documentElement.scrollWidth <= innerWidth"), "the page is wider than a phone"; shot(phone, "phone"); done("it fits a phone")

    dee = person("dee", width=1500); dee.get_by_role("link", name="Designer").click(); expect(dee.get_by_role("link", name="Equipment Requests")).to_be_visible(); studio(dee, URL, TAG, shot, done); [problems.remove("dee: Failed to load resource: the server responded with a status of 400 (Bad Request)") for _ in range(2)]  # The two mistakes typed on purpose

    # Two people with one object open: each sees the other, and a newer version is announced before more work is lost
    adm2 = person("admin", width=1500)
    limit = dee.evaluate("fetch('/suite/api/studio/objects').then(r => r.json()).then(l => l.find(o => o.name === 'EQ_APPROVAL_LIMIT').uuid)")
    for g in (dee, adm2): g.goto(f"{URL}/suite/design/object/{limit}"); expect(g.get_by_label("Value")).to_be_visible()
    with dee.expect_response(lambda r: r.url.endswith("/presence") and r.request.post_data_json.get("editing") is True): dee.get_by_label("Value").fill("1234")
    adm2.evaluate("dispatchEvent(new Event('focus'))")
    expect(adm2.locator(".ed-people .chip.warn")).to_contain_text("(editing)"); shot(adm2, "designer-together")
    dee.keyboard.press("Control+s"); expect(dee.locator(".ed-head .saved")).to_be_visible(); adm2.evaluate("dispatchEvent(new Event('focus'))")
    expect(adm2.get_by_role("alert")).to_contain_text("saved version"); adm2.get_by_role("button", name="Reload").click(); expect(adm2.get_by_label("Value")).to_have_value("1234")
    adm2.context.close(); done("people editing one object see each other, and a newer version is announced at once")

    rita = person("rita"); rita.goto(f"{URL}/suite/sites/requests/page/new")
    rita.get_by_label("Kind of case").select_option(label="Buildings: Repair"); rita.get_by_label("Title").fill(f"Leak {TAG}")
    rita.get_by_label("Building").select_option(label="North Hall"); rita.get_by_label("Fault").fill("Drips from the ceiling")
    shot(rita, "case-new"); rita.get_by_role("button", name="Open case").click()
    rita.goto(f"{URL}/suite/sites/requests/page/mine"); expect(rita.get_by_role("link", name=re.compile(r"REP-\d+")).first).to_be_visible(); done("a requester opens a case and sees it in My Requests")
    nate = person("nate"); nate.goto(f"{URL}/suite/sites/cases/page/team-cases")
    row = nate.locator("tr", has_text=f"Leak {TAG}"); expect(row).to_contain_text("Unclaimed"); shot(nate, "case-team")
    row.get_by_role("link", name=re.compile(r"REP-\d+")).click()
    expect(nate.get_by_text("Check the details").first).to_be_visible(); expect(nate.get_by_text("Drips from the ceiling")).to_be_visible(); shot(nate, "case-view")
    done("a case worker opens the case from Team Cases")
    maria = person("maria"); maria.goto(f"{URL}/suite/sites/case-setup/page/types")
    expect(maria.get_by_text("CM Maintenance", exact=True).first).to_be_visible(); maria.get_by_role("link", name="Repair").click()
    expect(maria.get_by_text("Photo of the repair")).to_be_visible(); shot(maria, "case-type"); done("a case manager sees a type's workflow in the control panel")
    adm = person("admin")
    for page in "overview users groups signin keys plugins processes jobs deployments outbox mailboxes audit logs settings".split():
        adm.goto(f"{URL}/suite/admin/{page}"); expect(adm.locator(".side-nav")).to_be_visible(); expect(adm.locator("h1")).to_be_visible(); shot(adm, "admin-" + page)
    adm.goto(f"{URL}/suite/admin/mailboxes")
    adm.get_by_role("button", name="New mailbox").click()
    mail_form = adm.get_by_role("dialog", name="New mailbox")
    expect(mail_form.get_by_label("Port")).to_have_value("993")
    mail_form.get_by_label("IMAP server").fill("mail.example.org")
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
    adm.goto(f"{URL}/suite/admin/calendar")
    adm.get_by_label("Friday").uncheck()
    adm.get_by_label("Opening time").fill("08:30")
    adm.get_by_label("Holidays").fill("2026-12-25")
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
    builders.membership(adm, URL); done("group rules add and remove matches while keeping direct members")
    builders.charts(adm, URL); done("scatter, organisation and hierarchy browsers render and save")
    builders.visibility(adm, URL); done("page and group rules apply to links and open screens")
    builders.branding(adm, URL); done("site name, colours and account options persist")
    builders.environment(adm, URL); done("public sign-in and Home use the saved branding")
    builders.layout(adm, URL); done("responsive layout, card, stamp and image styling")
    builders.portal(adm, URL); done("a signed-out visitor follows a stamp link on a portal")
    b.close()
for x in problems: print("  FAIL ", x)
sys.exit(bool(problems))
