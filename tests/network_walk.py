"""Seeded network faults on real pages. Keep expected HTTP errors out of browser.py's console log."""
import random, re
from playwright.sync_api import expect
from builders import api, application
from browser_waits import hold_reply, release_reply, wait_for_reply


def fixtures(admin, designer):
    tag, create, _ = application(admin)
    def shared(kind, role, pages=None, **fields):
        uid = create(kind, **fields)
        change = dict(version=1, roles={role: dict(users=["ana"])})
        if pages: change["lists"] = dict(pages=pages)
        api(admin, "PUT", "studio/objects/" + uid, change)
        return uid

    face = shared("interface", "readers", expression='''a!localVariables(local!files,local!n:0,{
        a!fileUploadField(label:"Slip",value:local!files,saveInto:local!files),
        a!buttonWidget(label:"Count",saveInto:a!save(local!n,local!n+1)),
        a!richTextDisplayField(value:"Counted "&local!n)})''')
    site_id = shared("site", "site_viewer", url=tag.lower(), pages=[dict(name="Desk", url="desk", targetType="interface", target=face)])
    report = shared("report", "report_viewer", expression='a!richTextDisplayField(value:"Daily totals")')
    records = shared("recordType", "record_type_viewer", table=tag.lower(), fields=[
        dict(name="id", type="Integer", key=True), dict(name="title", type="Text")])

    # Give the worker a private task without depending on any earlier walk.
    name = tag + " Review"
    path = "studio/objects"
    mid = api(designer, "POST", path, dict(kind="processModel", name=name))["uuid"]
    path += "/" + mid
    model = api(designer, "GET", path)["model"]
    def step(i, kind, label, to, **extra):
        return dict(id=i, uuid="", kind=kind, name=label, x=100*i+60, y=100, params=[], outputs=[],
                    to=[dict(to=t, label="", chained=False) for t in to], rules=[], timers=[], conditions=[], exceptions=[], **extra)
    form = dict(expression='a!formLayout(buttons:a!buttonLayout(primaryButtons:a!buttonWidget(label:"Finish review",submit:true)))', inputs=[])
    model["nodes"] = [step(0, "core.0", "Start", [1]), step(1, "internal.17", name, [2],
                      assignees=[dict(kind="user", value="ana")], form=form), step(2, "core.1", "End", [])]
    api(designer, "PUT", path, dict(version=1, model=model))
    go(designer, "start/" + mid)
    designer.get_by_role("button", name="Start", exact=True).click()
    expect(designer.get_by_role("heading", name="Home", exact=True)).to_be_visible()
    return tag.lower(), report, records, mid, name, site_id


def go(g, path):
    g.evaluate("async path => { (await import('/suite/static/core.js')).go('/suite/' + path); }", path)


def network_walk(browser, url, password):
    rng = random.Random(78124)
    errors, pages = [], []
    def login(name):
        g = browser.new_page()
        pages.append(g)
        g.on("pageerror", lambda error: errors.append((name, str(error))))
        g.goto(url + "/suite/")
        g.get_by_label("Username").fill(name)
        g.get_by_label("Password").fill(password)
        g.get_by_role("button", name="Sign in").click()
        expect(g.get_by_role("heading", name="Home", exact=True)).to_be_visible()
        return g

    admin, designer, worker = map(login, ("admin", "dee", "ana"))
    site, report, records, mid, name, _ = fixtures(admin, designer)
    task = next(t["id"] for t in api(worker, "GET", "tasks") if t["name"] == name)
    faults = [500, 503, 0] * 2 + [500, 503]
    rng.shuffle(faults)

    def check(g, path, endpoint, ready):
        pattern = "**/suite/api/" + endpoint
        status = faults.pop()
        def fail(route):
            if status: route.fulfill(status=status, body="upstream failure")
            else: route.abort("connectionreset")
        g.route(pattern, fail, times=1)
        go(g, path)
        retry = g.get_by_role("button", name="Try again", exact=True)
        expect(retry).to_be_visible()
        expect(g.get_by_role("alert").filter(has_text="Could not load")).to_be_visible()
        retry.click()
        expect(ready).to_be_visible()
        expect(retry).to_have_count(0)
        expect(g.get_by_text(re.compile(r"^Loading[.…]*$"))).to_have_count(0)
        assert not errors, errors

    check(worker, "records/" + records, "screen", worker.locator(".screen").get_by_text("Title", exact=False).first)
    check(worker, "reports/" + report, "screen", worker.get_by_text("Daily totals"))
    finish = worker.get_by_role("button", name="Finish review")
    check(worker, "tasks/" + str(task), "screen", finish)
    finish.click()
    expect(worker.get_by_role("heading", name="Home", exact=True)).to_be_visible()
    check(worker, "sites/" + site + "/page/desk", "site/" + site, worker.get_by_text("Counted 0"))
    # Let the server commit, then lose every answer through the automatic retries.
    keys = []
    def lose(route):
        keys.append(route.request.post_data_json["key"])
        assert route.fetch().ok
        route.abort()
    event = "**/suite/api/event"
    worker.route(event, lose)
    count = worker.get_by_role("button", name="Count", exact=True)
    count.click()
    expect(worker.locator(".toast.bad")).to_contain_text("Check your connection", timeout=12000)
    worker.unroute(event)
    with worker.expect_request(event) as press:
        count.click()
    expect(worker.get_by_text("Counted 1", exact=True)).to_be_visible()
    assert keys and set(keys) == {press.value.post_data_json["key"]}
    count.click()
    expect(worker.get_by_text("Counted 2", exact=True)).to_be_visible()

    upload = worker.locator('input[type=file]')
    slip = dict(name="slip.txt", mimeType="text/plain", buffer=b"four")
    worker.route("**/suite/api/documents*", lambda r: r.fulfill(status=503, body="offline"), times=1)
    upload.set_input_files(slip)
    expect(worker.locator(".toast.bad").last).to_contain_text("Choose the file again")
    worker.route("**/suite/api/documents*", lambda r: r.fulfill(status=507, json={"error":"The database is out of disk space."}), times=1)
    upload.set_input_files(slip)
    expect(worker.locator(".toast.bad").last).to_contain_text("out of disk space")
    expect(worker.get_by_text("slip.txt", exact=True)).to_have_count(0)
    expect(upload).to_be_enabled()
    upload.set_input_files(slip)
    expect(worker.get_by_text("slip.txt", exact=True)).to_be_visible()

    check(designer, "design", "studio/objects", designer.get_by_label("Find an application"))
    check(designer, "design/object/" + mid, "studio/objects/" + mid, designer.locator(".modeler"))
    check(designer, "design/monitor", "studio/monitor", designer.locator(".mon"))
    check(admin, "admin/settings", "admin/settings", admin.get_by_role("button", name="Change").first)

    # A database failure on Save must leave the draft editable without reporting a syntax error.
    draft = api(designer, "POST", "studio/objects", dict(kind="interface", name=site + "_Draft"))["uuid"]
    go(designer, "design/object/" + draft)
    designer.locator(".templates").get_by_role("button", name=re.compile("^Simple form")).click()
    save = designer.locator(".ed-head .btn.primary", has_text="Save")
    designer.route("**/suite/api/studio/objects/" + draft, lambda r: r.fulfill(status=503, json={"error":"No database connection is available. Try again."}), times=1)
    save.click()
    expect(designer.locator(".toast.bad").last).to_contain_text("No database connection")
    expect(designer.get_by_text(re.compile("The expression has a mistake"))).to_have_count(0)
    expect(designer.locator(".ed-head .dirty")).to_be_visible()
    save.click()
    expect(designer.locator(".ed-head .saved")).to_have_text("Version 2")

    # Release an older successful response only after the newer navigation has painted.
    for g, path, endpoint in [(worker, "reports/" + report, "screen"), (designer, "design", "studio/objects"),
                              (admin, "admin/settings", "admin/settings")]:
        hold_reply(g, endpoint)
        go(g, path)
        wait_for_reply(g, endpoint, timeout=2000)
        go(g, "")
        home = g.get_by_role("heading", name="Home", exact=True)
        expect(home).to_be_visible()
        release_reply(g)
        expect(home).to_be_visible()
        assert g.url == url + "/suite/"
    for g in pages: g.context.close()
    assert not errors, errors
