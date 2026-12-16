"""Exercise the same evaluated screens, saves and renderer as Designer preview."""
from playwright.sync_api import expect


def preview(g, expression):
    g.evaluate("""async expression => {
        const {api} = await import('/suite/static/core.js');
        const {runScreen} = await import('/suite/static/render.js');
        const opened = await api('POST', 'screen', {kind:'preview', expression});
        window.preview?.stop();
        const el = document.createElement('div');
        el.className = 'builder-preview';
        document.querySelector('main').replaceChildren(el);
        window.preview = runScreen(el, opened, {design:true});
    }""", expression)
    return g.locator(".builder-preview")


def charts(g, url):
    g.goto(url + "/suite/admin/users")
    change = g.get_by_role("row").filter(has_text="ana").get_by_role("button", name="Change", exact=True)
    change.click()
    g.get_by_label("Supervisor").select_option("ben")
    with g.expect_response(lambda r: r.url.endswith("/users/ana")):
        g.get_by_role("button", name="Save", exact=True).click()
    g.goto(url + "/suite/")
    expect(g.get_by_role("heading", name="Home")).to_be_visible()
    ui = preview(g, """a!localVariables(local!path: {"Root"}, local!person: "ben", local!selected,
      {a!scatterChartField(data: {a!map(x:-1,y:4), a!map(x:3,y:0), a!map(x:null,y:9)}),
       a!orgChartField(value: local!person, saveInto: local!person),
       a!hierarchyBrowserFieldTree(pathValue: local!path, pathSaveInto: local!path,
        nodeConfigs: a!hierarchyBrowserFieldTreeNode(id: fv!nodeValue, label: fv!nodeValue),
        nextLevelValues: if(fv!nodeValue="Root", {"One","Two"}, {"Leaf"})),
       a!hierarchyBrowserFieldColumns(firstColumnValues: {"Root"}, pathValue: local!path,
        nodeConfigs: a!hierarchyBrowserFieldColumnsNode(id: fv!nodeValue, label: fv!nodeValue),
        nextColumnValues: if(fv!nodeValue="Root", {"One","Two"}, {}), selectionValue: local!selected, selectionSaveInto: local!selected),
       a!headingField(text: local!selected)})""")
    dots = ui.locator("svg.scatter circle")
    expect(dots).to_have_count(2)
    assert dots.first.get_attribute("cx") == "60" and dots.last.get_attribute("cy") == "200"
    org = ui.locator('[data-t=orgChartField]')
    org.locator(".branch").last.get_by_role("button").click()
    expect(org.locator('.branch-node[aria-current]')).to_have_count(2)
    tree = ui.locator('[data-t=hierarchyBrowserFieldTree]')
    tree.get_by_role("button", name="One").click()
    expect(tree.get_by_text("Leaf")).to_be_visible()
    ui.get_by_role("button", name="Select Two").click()
    expect(ui.get_by_role("heading", name="Two")).to_be_visible()
    tree.get_by_role("button", name="Root").click()
    expect(tree.get_by_text("Leaf")).to_have_count(0)
    chart = preview(g, """a!scatterChartField(data: 'recordType!EQ Request',
      primaryGrouping: a!grouping(field: 'recordType!EQ Request.fields.title'),
      xAxisMeasure: a!measure(function: "SUM", field: 'recordType!EQ Request.fields.quantity'),
      yAxisMeasure: a!measure(function: "SUM", field: 'recordType!EQ Request.fields.cost'))""")
    assert "Standing desks (6, 3900)" in chart.locator("svg.scatter").get_attribute("aria-label")
    g.goto(url + "/suite/admin/users")
    change.click()
    g.get_by_label("Supervisor").select_option("")
    with g.expect_response(lambda r: r.url.endswith("/users/ana")):
        g.get_by_role("button", name="Save", exact=True).click()


def api(g, method, path, data=None):
    return g.evaluate("""async args => (await import('/suite/static/core.js')).api(...args)""", [method, path, data])


def site(g, url):
    import time
    tag = "B" + str(time.time_ns())[-7:]
    app = api(g, "POST", "studio/apps", dict(name=tag, prefix=tag, generate=True))
    def create(kind, **fields):
        return api(g, "POST", "studio/objects", dict(app=app["uuid"], kind=kind, name=tag + "_" + kind, **fields))["uuid"]
    target = create("interface")
    site = create("site", url=tag)
    def page(name):
        return dict(url=name, name=name, targetType="interface", target=target)
    pages = [page("Start"), page("Secret"), dict(url="Group", name="Group", group=True, children=[page("Child")])]
    api(g, "PUT", "studio/objects/" + site, dict(version=1, lists=dict(pages=pages)))
    g.goto(url + "/suite/design/object/" + site)
    return tag, next(x["uuid"] for x in app["made"] if x["kind"] == "group" and x["name"] == "Users")


def visibility(g, url):
    tag, group = site(g, url)
    dlg = g.locator("dialog[open]").last
    def edit(name, expr, action="OK"):
        g.locator(".card-row .grow").filter(has_text=name).first.click()
        dlg.get_by_label("Visibility", exact=True).fill(expr)
        dlg.get_by_role("button", name=action, exact=True).click()
    edit("Start", "false()", "Cancel")
    edit("Secret", "false()")
    edit("Group", f'a!isUserMemberOfGroup(loggedInUser(), "{group}")')
    g.keyboard.press("Control+s")
    expect(g.locator(".ed-head .saved")).to_have_text("Version 3")
    g.reload()
    g.locator(".card-row .grow").filter(has_text="Secret").click()
    expect(dlg.get_by_label("Visibility", exact=True)).to_have_value("false()")
    dlg.get_by_role("button", name="Cancel").click()
    base = url + "/suite/sites/" + tag
    g.goto(base)
    expect(g.locator(".site-bar nav")).to_have_text("Start")
    for page in ["Secret", "Child"]:
        res = g.request.post(url + "/suite/api/screen", data=dict(kind="page", site=tag, page=page),
                             headers={"x-csrf": api(g, "GET", "me")["csrf"]})
        assert res.status == 404, res.text()
    api(g, "POST", "admin/groups/" + group + "/members", dict(id="admin"))
    g.reload()
    expect(g.locator(".site-bar nav")).to_contain_text("Group")
    opened = api(g, "POST", "screen", dict(kind="page", site=tag, page="Child"))
    api(g, "POST", "admin/groups/" + group + "/members", dict(id="admin", remove=True))
    res = g.request.post(url + "/suite/api/event", data=dict(screen=opened["screen"], id="stale"),
                         headers={"x-csrf": api(g, "GET", "me")["csrf"]})
    assert res.status == 404, res.text()
    g.goto(base + "/page/Child/record/1/2")
    expect(g.get_by_text("This page isn’t available.")).to_be_visible()


def branding(g, url):
    tag, _ = site(g, url)
    editor = g.url
    dlg = g.locator("dialog[open]").last
    def expression(label, value):
        g.get_by_role("button", name=label, exact=True).click()
        dlg.locator("textarea").fill(value)
        dlg.get_by_role("button", name="Apply").click()
    expression("Display name expression", '"Hi " & loggedInUser()')
    expression("Accent Color expression", 'if(true(), "#174f80", "#000000")')
    g.get_by_role("group", name="Page titles").get_by_text("Uppercase").click()
    g.get_by_label("Show account settings").uncheck()
    g.get_by_label("Link to Home in account menu").check()
    g.get_by_label("Page Background Color", exact=True).fill("#e1eef3")
    g.keyboard.press("Tab")
    g.keyboard.press("Control+s")
    expect(g.locator(".ed-head .saved")).to_have_text("Version 3")
    g.goto(url + "/suite/")
    g.get_by_role("link", name="Hi admin", exact=True).first.click()
    expect(g.locator(".site-logo")).to_have_text("Hi admin")
    expect(g.locator(".site-bar nav")).to_contain_text("START")
    expect(g.locator(".site")).to_have_css("background-color", "rgb(225, 238, 243)")
    assert "#174f80" in g.locator(".site-root").get_attribute("style")
    g.locator(".site-end summary").click()
    expect(g.locator(".site-end").get_by_text("Language")).to_have_count(0)
    expect(g.locator(".site-end").get_by_text("Home")).to_be_visible()
    g.goto(editor)
    expression("Display name expression", 'null()')
    g.keyboard.press("Control+s")
    expect(g.locator(".ed-head .saved")).to_have_text("Version 4")
    expect_name = tag + "_site"
    assert api(g, "GET", "site/" + tag)["name"] == expect_name
    assert next(s["name"] for s in api(g, "GET", "home")["sites"] if s["url"] == tag) == expect_name


def environment(g, url):
    import base64
    old = api(g, "GET", "branding")
    g.goto(url + "/suite/admin/branding")
    logo = g.evaluate("document.createElement('canvas').toDataURL()")
    try:
        g.get_by_label("Environment name").fill("North office")
        g.get_by_label("Accent colour").fill("#123abc")
        g.get_by_label("Header colour").fill("#113355")
        g.get_by_label("Background colour").fill("#f1f1f1")
        g.get_by_label("Logo", exact=True).set_input_files(dict(name="test.png", mimeType="image/png",
            buffer=base64.b64decode(logo.split(",")[1])))
        expect(g.get_by_alt_text("Logo preview")).to_have_attribute("src", logo)
        g.get_by_role("button", name="Save branding").click()
        expect(g.get_by_text("Branding saved")).to_be_visible()
        g.get_by_role("link", name="Home", exact=True).click()
        expect(g.locator(".top .brand")).to_have_text("North office")
        expect(g.locator(".top")).to_have_css("background-color", "rgb(17, 51, 85)")
        expect(g.locator(".brand img")).to_have_attribute("src", logo)
        visitor = g.context.browser.new_page()
        visitor.goto(url + "/suite/")
        expect(visitor.locator(".signin h1")).to_have_text("North office")
        expect(visitor.locator(".signin img")).to_have_attribute("src", logo)
        expect(visitor.locator(".signin .primary")).to_have_css("background-color", "rgb(18, 58, 188)")
        assert visitor.request.put(url + "/suite/api/admin/branding", data={}).status == 401
        visitor.close()
        rejected = g.request.put(url + "/suite/api/admin/branding", data={"logo": "data:text/html;base64,AA=="},
                                 headers={"x-csrf": api(g, "GET", "me")["csrf"]})
        assert rejected.status == 400 and api(g, "GET", "branding")["name"] == "North office"
    finally:
        api(g, "PUT", "admin/branding", old)
