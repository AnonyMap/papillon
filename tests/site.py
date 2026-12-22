"""Drives the sample that tools/build_site.sh makes, in a real browser. tests/all.sh site runs this in a container.

Usage: site.py URL [screenshot folder], for example site.py http://127.0.0.1:8090/papillon
"""
import re, sys, time, zipfile
from terms import defaults
from playwright.sync_api import sync_playwright, expect
from studio import studio
from showcases import tour, showcase
URL, OUT = (sys.argv + [None])[1:3]
TAG, problems = f"S{int(time.time()) % 100000}", []
QUICK = "quick" in sys.argv

with sync_playwright() as p:
    b = p.chromium.launch()
    def page(c, name="sample"):
        g = c.new_page(); g.set_default_timeout(15000)
        g.on("pageerror", lambda e: problems.append(f"{name}: {e}"))
        g.on("console", lambda m: problems.append(f"{name}: {m.text}") if m.type == "error" and not re.search("401|404", m.text) else None)
        return g
    def ready(g): expect(g.locator(".sample-bar")).to_be_visible(timeout=90000)
    def become(g, who): g.locator(".sample-bar summary").click(); g.locator(".sample-bar .who").get_by_text(who, exact=True).click(); expect(g.locator(".sample-bar summary")).to_contain_text("as " + who, timeout=30000)
    def shot(g, n):
        if OUT: g.screenshot(path=f"{OUT}/site-{n}.png")
    def done(t): print("  ok   ", t)

    staff = page(b.new_context(viewport={"width": 390, "height": 844}), "staff tour")
    tour(staff, URL, sample=True)
    for name, text in [("Ledger Lane", "File an invoice"), ("Dispatch", "Delivery register")]:
        staff.locator("#showcases a", has_text=name).click()
        ready(staff)
        expect(staff.get_by_text(text, exact=False).first).to_be_visible()
        staff.goto(URL + "/")
    for name, slug in [("Night Orchard", "orchard"), ("Tideworks", "tide")]:
        staff.locator("#showcases a", has_text=name).click()
        ready(staff)
        showcase(staff, slug)
        staff.goto(URL + "/")
    staff.context.close()
    done("the staff showcases open with the right sample accounts")

    c = b.new_context(viewport={"width": 1500, "height": 900}, accept_downloads=True); g = page(c); t = time.time()
    tour(g, URL, sample=True); shot(g, "landing"); g.locator("a[href*='as=ana']").first.click(); ready(g); done(f"the sample starts ({time.time() - t:.1f}s)")
    g.get_by_role("link", name="Equipment").click(); expect(g.locator(".table tbody tr").first).to_be_visible(); at = g.url; shot(g, "dashboard")
    g.get_by_role("link", name="New request").click(); title = f"Desks {TAG}"
    g.get_by_label("Title").fill(title); g.get_by_label("Category").select_option(index=1); g.get_by_label("Quantity").fill("4"); g.get_by_label("Estimated cost").fill("2400"); g.get_by_label("Reason").fill("New team"); g.get_by_label("Needed by").fill("2030-01-15")
    g.get_by_role("button", name="Send request").click(); g.get_by_role("link", name=title).click(); expect(g.get_by_role("heading", name=title)).to_be_visible(); expect(g.get_by_text("Submitted")).to_be_visible(); record = g.url; done("a request becomes a record")
    become(g, "Ben"); g.get_by_role("link", name="Approve request").last.click(); g.get_by_label("Note").fill("Good idea"); g.get_by_role("button", name="Approve").click(); expect(g.get_by_role("heading", name="Home")).to_be_visible()
    g.wait_for_timeout(1500); g.goto(record); ready(g); expect(g.get_by_text("Good idea")).to_be_visible(); done("another person approves it, and it is there after a reload")
    two = page(c); two.goto(at); ready(two); expect(two.get_by_text(title).first).to_be_visible(); two.close(); done("a second tab has the same data")

    other = page(b.new_context()); other.goto(URL + "/suite/design/objects?as=dee"); ready(other); expect(other.get_by_role("link", name="Equipment Requests").first).to_be_visible()
    other.locator(".sample-bar summary").click(); other.on("dialog", lambda d: d.accept()); other.get_by_role("button", name="Start again").click(); expect(other).to_have_url(URL + "/"); other.goto(URL + "/suite/?as=ana"); ready(other); other.close(); done("an address opened first works, and so does starting again")

    become(g, "Dee"); app = next(o for o in g.evaluate(f"async () => {{ const r = await (await fetch('{URL}/suite/api/studio/objects')).json(); return r.objects || r }}") if o["kind"] == "application")["uuid"]
    with g.expect_download() as d: g.evaluate(f"location.href = '{URL}/suite/api/studio/export?ids={app}'")
    assert zipfile.ZipFile(d.value.path()).namelist(), "the package is empty"; done(f"a package downloads ({d.value.suggested_filename})")
    g.goto(URL + "/suite/design/insights"); ready(g)
    expect(g.get_by_role("heading", name=defaults(g, URL)["processhq"], exact=True)).to_be_visible()
    expect(g.get_by_title("Completed · show processes", exact=True)).to_be_visible()
    expect(g.get_by_text("What’s slowing this down?", exact=True)).to_have_count(0)
    done("the report includes the approved process with AI off")
    if not QUICK: g.goto(URL + "/suite/design"); ready(g); studio(g, URL, TAG, shot, done, network=False)
    rail = page(c, "rail")
    rail.goto(URL + "/")
    rail.locator('#showcases a[href="suite/portal/rail"]').click()
    ready(rail)
    rail.get_by_role("button", name="Alerts only").click()
    # The rows have to settle first: a press on a row that is about to move is refused
    expect(rail.get_by_text("Airport Express")).to_have_count(0)
    rail.get_by_role("button", name="East Ridge").click()
    expect(rail.get_by_text("Track work until noon", exact=False)).to_be_visible()
    rail.close()
    done("Northline alerts open under the sample path")
    press = page(b.new_context(), "pressroom")
    press.goto(URL + "/")
    press.locator('#showcases a[href="suite/portal/press"]').click()
    ready(press)
    press.get_by_role("button", name="Finish 03").click()
    expect(press.get_by_text("3 of 6 ready for pickup")).to_be_visible()
    press.close()
    done("Pressroom moves a print job in the sample")
    fund = page(b.new_context(), "grants")
    fund.goto(URL + "/")
    fund.locator('#showcases a[href="suite/portal/fund"]').click()
    ready(fund)
    fund.get_by_role("link", name="Start a proposal").click()
    ready(fund)
    for label, value in [("Project name", "Library " + TAG), ("Organization", "Readers"),
                         ("Who benefits", "Public reading room"), ("Materials", "300"), ("Labor", "100")]:
        fund.get_by_label(label).fill(value)
    fund.keyboard.press("Tab")
    fund.get_by_role("button", name="Send proposal").click()
    expect(fund.get_by_text("Thank you. Your proposal is in review.")).to_be_visible()
    become(fund, "Jo")
    expect(fund.get_by_role("row").filter(has_text="Library " + TAG)).to_contain_text("Community impact")
    fund.get_by_role("row").filter(has_text="Library " + TAG).get_by_role("link", name="Community impact").click()
    fund.get_by_role("button", name="Draft summary and risks").click()
    expect(fund.get_by_text("AI is off. You can still write notes", exact=False)).to_be_visible()
    expect(fund.get_by_label("Reviewer notes")).to_have_value("")
    become(fund, "Val")
    expect(fund.locator(".kpi")).to_have_text(["9", "5", "56%"])
    fund.close()
    done("the public grant portal and trustee site work under the sample path")

    bc = page(b.new_context(viewport={"width": 1500, "height": 900}), "compliance"); bc.goto(URL + "/"); bc.locator("a[href*='as=carla']").click(); ready(bc)
    expect(bc.get_by_text("Open findings").first).to_be_visible(timeout=30000); shot(bc, "compliance"); done("Building Compliance opens from the first page")
    bc.get_by_role("link", name="Schedule").click(); bc.get_by_role("combobox", name="Building").select_option(label="St Agnes Clinic")
    expect(bc.get_by_label("Equipment").locator("option", has_text="Boiler")).to_have_count(1); bc.get_by_label("Equipment").select_option(label="Boiler (Plant room)")
    bc.get_by_label("Requirement").select_option(index=1); expect(bc.get_by_label("Requirement")).not_to_have_value("")
    for _ in range(3):  # a redraw from the last choice can clear what's being typed
        bc.get_by_placeholder("Type a name").fill("Ivan")
        try: bc.locator(".picker .pop li", has_text="Ivan").first.click(timeout=4000); break
        except Exception: pass
    expect(bc.locator(".picker .chip", has_text="Ivan")).to_be_visible(); bc.get_by_label("Date").fill(time.strftime("%Y-%m-%d", time.gmtime())); bc.get_by_label("Date").blur()
    bc.get_by_role("button", name="Schedule", exact=True).click()
    try: expect(bc.get_by_role("button", name="Schedule", exact=True)).to_have_count(0)
    except AssertionError: print(bc.locator("body").inner_text()[-1500:]); shot(bc, "schedule-stuck"); raise
    done("an inspection is scheduled, choosing equipment that depends on the building")
    become(bc, "Ivan"); bc.goto(URL + "/suite/sites/compliance/page/dashboard"); ready(bc); expect(bc.get_by_role("link", name="Carry out the inspection").first).to_be_visible(timeout=30000); done("the inspector gets it")
    become(bc, "Sam"); bc.goto(URL + "/suite/sites/compliance/page/buildings"); ready(bc); expect(bc.locator(".table tbody tr")).to_have_count(3); done("a site manager sees only their three buildings")
    bc.close()
    cm = page(b.new_context(viewport={"width": 1500, "height": 900}), "cases"); cm.goto(URL + "/"); cm.locator("a[href*='as=rita']").click(); ready(cm)
    cm.goto(URL + "/suite/sites/requests/page/new"); ready(cm)
    cm.get_by_label("Kind of case").select_option(label="Buildings: Repair"); cm.get_by_label("Title").fill(f"Leak {TAG}")
    cm.get_by_label("Building").select_option(label="North Hall"); cm.get_by_label("Fault").fill("Drips"); cm.get_by_role("button", name="Open case").click()
    expect(cm.get_by_role("button", name="Open case")).to_have_count(0); done("a requester opens a case in the sample")
    become(cm, "Nate"); cm.goto(URL + "/suite/sites/cases/page/team-cases"); ready(cm)
    expect(cm.locator("tr", has_text=f"Leak {TAG}")).to_contain_text("Unclaimed", timeout=30000); shot(cm, "cases"); done("it's routed to the North team's workspace")
    cm.locator("tr", has_text=f"Leak {TAG}").get_by_role("link", name=re.compile(r"REP-\d+")).click()
    cm.get_by_role("button", name="Summarize case").click()
    expect(cm.get_by_text("AI is off. You can still review Notes", exact=False)).to_be_visible()
    done("the case briefing works without a provider")
    cm.close()
    become(g, "Admin")
    for x in "overview users groups signin keys processes jobs deployments outbox audit logs settings".split(): g.goto(f"{URL}/suite/admin/{x}"); ready(g); expect(g.locator("h1")).to_be_visible()
    expect(g.get_by_role("link", name=defaults(g, URL)["designer"], exact=True)).to_be_visible()
    shot(g, "admin"); done("every admin page opens")
    phone = page(b.new_context(viewport={"width": 390, "height": 844}), "phone"); phone.goto(URL + "/"); assert phone.evaluate("document.documentElement.scrollWidth <= innerWidth"), "the first page is wider than a phone"; shot(phone, "phone-landing")
    phone.goto(URL + "/suite/?as=ana"); ready(phone); phone.get_by_role("link", name="Equipment").click(); expect(phone.locator("table.table").first).to_be_visible(); assert phone.evaluate("document.documentElement.scrollWidth <= innerWidth"); shot(phone, "phone"); done("it fits a phone")

    # Run the built worker on its own database. Step the work timer and WASI
    # clock here so a cleanup regression doesn't require a five-minute test.
    def cleanup_worker(route):
        worker = route.fetch()
        route.fulfill(response=worker, body=worker.text() + """
            let tick, elapsed = 0;
            const setInterval = f => { tick = f; };
            performance.now = () => elapsed;
            await open(() => {});
            const screens = async ms => {
                elapsed = ms;
                tick(); await line;
                return (await db.query("select id from pp_ui where id like 'tidy-%' order by id")).rows.map(r => r.id);
            };
            await db.exec("insert into pp_ui values ('tidy-old','admin','{}','{}',now()-interval '1 hour'), ('tidy-live','admin','{}','{}',now()+interval '1 hour')");
            const first = await screens(0);
            await db.exec("insert into pp_ui values ('tidy-new','admin','{}','{}',now()-interval '1 hour')");
            postMessage([first, await screens(3000), await screens(300000)]);
        """)
    probe = page(b.new_context(), "cleanup")
    probe.goto(URL + "/")
    probe.route("**/worker.js", cleanup_worker)
    rows = probe.evaluate("""() => new Promise((resolve, reject) => {
        const worker = new Worker('worker.js', {type: 'module'});
        worker.onmessage = e => resolve(e.data);
        worker.onerror = e => reject(Error(e.message));
        setTimeout(() => reject(Error('cleanup timed out')), 60000);
    })""")
    probe.context.close()
    assert rows == [["tidy-live"], ["tidy-live", "tidy-new"], ["tidy-live"]], rows
    done("worker cleanup removes expired screens on the first tick and every five minutes")
    b.close()
if problems: print("\n".join(problems)); sys.exit("The sample reported problems")
print("The sample works.")
