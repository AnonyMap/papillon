"""Exercise the same evaluated screens, saves and renderer as Designer preview."""
import re, time
from urllib.parse import parse_qs, urlsplit
from terms import defaults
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


def membership(g, url):
    g.goto(url + "/suite/admin/groups")
    group = g.get_by_role("row").filter(has=g.get_by_text("EQ Approvers", exact=True))
    group.get_by_role("button", name="Rules (0)").click()
    g.get_by_role("button", name="Add rule").click()
    g.get_by_label("Profile field").select_option("username")
    g.get_by_label("Equals").fill("ana")
    g.get_by_role("dialog").get_by_role("button", name="Save").click()
    expect(group).to_contain_text("ana (rule)")
    group.get_by_role("button", name="Rules (1)").click()
    g.get_by_role("dialog").get_by_role("button", name="Remove").click()
    g.get_by_role("dialog").get_by_role("button", name="Save").click()
    expect(group).not_to_contain_text("ana (rule)")
    expect(group).to_contain_text("ben")


def packaged_membership(g, url):
    tag = "Parcel " + str(time.time_ns())[-7:]
    parent, child = [api(g, "POST", "studio/objects", dict(kind="group", name=tag + n))["uuid"]
                     for n in (" Desk", " Sort")]
    g.goto(url + "/suite/design/object/" + parent)
    add = g.get_by_label("Add subgroup to package")
    remove = g.get_by_label("Remove subgroup from package")
    save = g.get_by_role("button", name="Save", exact=True)
    add.select_option(child)
    save.click()
    expect(remove.locator("option").last).to_have_text(tag + " Sort")
    remove.select_option(child)
    remove.select_option("")
    save.click()
    expect(g.locator(".saved")).to_have_text("Version 3")
    expect(remove.locator("option").last).to_have_attribute("value", child)
    remove.select_option(child)
    save.click()
    expect(remove).to_have_count(0)
    g.reload()
    expect(add.locator("option[value='" + child + "']")).to_have_text(tag + " Sort")
    expect(remove).to_have_count(0)
    assert api(g, "GET", "studio/objects/" + parent)["data"]["groups"] == []


def paged_download(g, url):
    g.goto(url + "/suite/")
    expect(g.get_by_role("heading", name="Home")).to_be_visible()
    ui = preview(g, """a!localVariables(local!page:a!pagingInfo(1,1),
        a!gridField(data:todatasubset({a!map(part:"Axle"),a!map(part:"Hub")},local!page),
          pageSize:1,pagingSaveInto:local!page,showExportButton:true(),
          columns:a!gridColumn(label:"Part",value:fv!row.part)))""")
    ui.get_by_role("button", name="Next page").click()
    expect(ui.get_by_role("cell", name="Hub")).to_be_visible()
    with g.expect_download() as result:
        ui.get_by_role("link", name="Export CSV").click()
    assert result.value.path().read_text(encoding="utf-8-sig").splitlines() == ['"Part"', '"Axle"', '"Hub"']
    expect(ui.get_by_role("cell", name="Hub")).to_be_visible()
    ui.get_by_role("button", name="Previous page").click()
    expect(ui.get_by_role("cell", name="Axle")).to_be_visible()

    g.goto(url + "/suite/design/monitor")
    g.get_by_text("Archived Processes", exact=True).click()
    search = g.get_by_label("Search archived processes")
    search.fill("No such archived sample 14538")
    with g.expect_response(lambda r: "archiveSearch=" in r.url) as result:
        search.press("Enter")
    assert result.value.ok
    expect(g.get_by_text("No archived processes to show.")).to_be_visible()
    for name in ("Previous", "Next"):
        expect(g.get_by_role("button", name=name, exact=True)).to_be_disabled()


def event_history(g, url):
    g.goto(url + "/suite/")
    expect(g.get_by_role("heading", name="Home")).to_be_visible()
    ui = preview(g, """{a!eventHistoryList(label: "Request activity", recordType: 'recordType!EQ Request', identifier: 1),
       a!buttonWidget(label: "Reopen", saveInto: a!writeRecords(records: 'recordType!EQ Request'(id: 1, status: "Reopened")))}""")
    expect(ui.get_by_text("No events yet.")).to_be_visible()
    ui.get_by_role("button", name="Reopen").click()
    events = ui.locator(".event-history")
    expect(events).to_contain_text("Request changed by admin")
    expect(events).to_contain_text("Approved → Reopened")
    rt = g.evaluate("fetch('/suite/api/studio/objects').then(r => r.json()).then(l => l.find(o => o.name === 'EQ Request').uuid)")
    records = api(g, "POST", "studio/test", dict(expression="""a!urlForRecord('recordType!EQ Request', "TEMPO")"""))["value"]
    assert records == ["/suite/records/" + rt]
    g.goto(url + records[0])
    expect(g.locator("table.table tbody tr").first).to_be_visible()
    g.goto(f"{url}/suite/records/{rt}/1")
    expect(g.locator(".event-history")).to_contain_text("Approved → Reopened")


def parameter_preview(g):
    ui = preview(g, """a!localVariables(local!tab:"b",local!rows:{},local!picked:{},local!radio,local!on:false, {
      a!gridField(data:{1,2},rowHeader:1,shadeAlternateRows:true,
        columns:a!gridColumn(label:"Code",value:fv!row,helpTooltip:"Row code")),
      a!gridLayout(selectable:true,selectionValue:local!rows,selectionSaveInto:local!rows,
        rowHeader:1,rows:{a!gridRowLayout(id:7,contents:{"Red"},selectionDisabled:true),
          a!gridRowLayout(id:9,contents:{"Blue"})}),
      a!tabLayout(selectedTab:local!tab,selectedTabSaveInto:local!tab,tabs:{
        a!tabItem(label:"A",id:"a",contents:{"Alpha"}),a!tabItem(label:"B",id:"b",contents:{"Beta"})}),
      a!checkboxField(choiceStyle:"CARDS",choiceLabels:{"Pick"},choiceValues:{1},value:local!picked,saveInto:local!picked),
      a!radioButtonField(choiceStyle:"CARDS",choicePosition:"START",choiceLabels:{"West"},choiceValues:{1},value:local!radio,saveInto:local!radio),
      a!toggleField(choicePosition:"END",choiceLabel:"Toggle",value:local!on,saveInto:local!on)
    })""")
    expect(ui.get_by_role("rowheader")).to_have_count(4)
    expect(ui.locator(".shaded:not(.edit) tbody tr")).to_have_count(2)
    expect(ui.locator(".edit.shaded")).to_have_count(1)
    ui.get_by_role("button", name="Help").focus()
    expect(ui.get_by_role("tooltip")).to_have_text("Row code")
    expect(ui.locator(".edit input").first).to_be_disabled()
    ui.locator(".edit input").last.check()
    expect(ui.get_by_role("tabpanel")).to_have_text("Beta")
    ui.get_by_role("tab", name="B").press("ArrowLeft")
    expect(ui.get_by_role("tabpanel")).to_have_text("Alpha")
    expect(ui.locator(".edit input").last).to_be_checked()
    expect(ui.get_by_role("tab", name="A")).to_be_focused()
    expect(ui.locator(".choice-cards label").first).to_have_css("flex-direction", "row-reverse")
    expect(ui.locator(".choice-cards label").last).to_have_css("flex-direction", "row")
    expect(ui.locator("label.one.choice-end")).to_have_css("flex-direction", "row-reverse")
    for label in ("Pick", "West", "Toggle"):
        ui.get_by_label(label, exact=True).check()
    ui.get_by_role("tab", name="B").click()
    expect(ui.get_by_role("tabpanel")).to_have_text("Beta")
    for label in ("Pick", "West", "Toggle"):
        expect(ui.get_by_label(label, exact=True)).to_be_checked()
    ui = preview(g, """{
      a!columnChartField(categories:{"A"},stacking:"PERCENT_TO_TOTAL",series:{
        a!chartSeries(label:"Low",data:{1}),a!chartSeries(label:"High",data:{3})}),
      a!barChartField(stacking:"NORMAL",series:{a!chartSeries(data:{2}),a!chartSeries(data:{3})}),
      a!lineChartField(series:a!chartSeries(data:{1,null,3}),connectNulls:false),
      a!areaChartField(series:a!chartSeries(data:{1,null,3}),connectNulls:true,yAxisStyle:"NONE"),
      a!pieChartField(series:a!chartSeries(label:"Slice",data:2),seriesLabelStyle:"LEGEND"),
      a!kpiField(primaryMeasure:15,secondaryMeasure:12,trend:"PERCENTAGE",trendColor:"REVERSE",icon:"star",iconStyle:"STAMP")
    }""")
    a, b = ui.locator("svg.column rect").evaluate_all("rs => rs.map(r => r.getBBox()).map(b => [b.x,b.y,b.height])")
    assert a[0] == b[0] and abs(b[2] - 3*a[2]) < .01 and abs(b[1]+b[2]-a[1]) < .01
    a, b = ui.locator("svg.bar rect").evaluate_all("rs => rs.map(r => [r.getBBox().x,r.getBBox().width])")
    assert abs(a[0]+a[1]-b[0]) < .01
    expect(ui.locator("svg.line polyline")).to_have_count(0)
    expect(ui.locator("svg.area polyline")).to_have_count(1)
    expect(ui.locator("svg.area circle")).to_have_count(2)
    expect(ui.locator("svg.area .axis")).to_have_count(0)
    expect(ui.locator("svg.pie + figcaption")).to_contain_text("Slice")
    expect(ui.locator(".kpi-change")).to_have_text("25%")
    expect(ui.locator(".kpi-stamp")).to_have_count(1)
    ui = preview(g, """{
      a!areaChartField(categories:{"X","Y"},xAxisStyle:"NONE",allowDecimalAxisLabels:true,yAxisStyle:"MINIMAL",
        series:{a!chartSeries(data:{0.1,0.2}),a!chartSeries(data:{0.2,0.1})}),
      a!pieChartField(series:a!chartSeries(label:"Only",data:4),seriesLabelStyle:"ON_CHART"),
      a!pieChartField(series:a!chartSeries(label:"Hidden",data:4),seriesLabelStyle:"NONE"),
      a!kpiField(primaryMeasure:2,secondaryMeasure:5,trend:"DIFFERENCE",trendIcon:"NONE",trendFormat:"DECIMAL",
        template:"STACKED",primaryText:"Items",primaryTextStyle:"STRONG",primaryTextColor:"#112233")
    }""")
    expect(ui.locator("svg.area .axis")).to_have_count(1)
    expect(ui.locator("svg.area text")).to_have_text(["0", "0.1", "0.2", "0.3"])
    points = ui.locator("svg.area polyline").last.evaluate("p => [...p.points].map(q => q.y)")
    assert abs(points[0] - points[1]) < .01
    expect(ui.locator("svg.pie text")).to_have_text("Only")
    expect(ui.locator("svg.pie + figcaption")).to_have_count(0)
    expect(ui.locator(".kpi-change")).to_have_text("-3.00")
    expect(ui.locator(".kpi-change svg")).to_have_count(0)
    expect(ui.get_by_text("Items", exact=True)).to_have_css("font-weight", "700")
    expect(ui.get_by_text("Items", exact=True)).to_have_css("color", "rgb(17, 34, 51)")


def charts(g, url):
    g.goto(url + "/suite/admin/users")
    change = g.get_by_role("row").filter(has_text="ana").get_by_role("button", name="Change", exact=True)
    change.click()
    g.get_by_label("Supervisor").select_option("ben")
    with g.expect_response(lambda r: r.url.endswith("/users/ana")):
        g.get_by_role("button", name="Save", exact=True).click()
    g.goto(url + "/suite/")
    expect(g.get_by_role("heading", name="Home")).to_be_visible()
    g.goto(url + "/suite/admin/users")
    g.get_by_role("row").filter(has_text="ben").get_by_role("button", name="Change", exact=True).click()
    g.get_by_label("Supervisor").select_option("dee")
    with g.expect_response(lambda r: r.url.endswith("/users/ben")):
        g.get_by_role("button", name="Save", exact=True).click()
    g.goto(url + "/suite/")
    expect(g.get_by_role("heading", name="Home")).to_be_visible()
    parameter_preview(g)
    form_controls(g)
    typed_entries(g)
    quick_presses(g)
    direct = preview(g, 'a!orgChartField(value: "dee")')
    expect(direct.locator(".branch-node[aria-current]")).to_contain_text("1 direct report")
    threshold = preview(g, """a!scatterChartField(data:{a!map(x:-3,y:-4),a!map(x:1,y:4)},
      yAxisMin:-4, yAxisMax:4, referenceLines:{a!chartReferenceLine("Limit", -2, true, "#123456", "DOT"),
        a!chartReferenceLine(value:0), a!chartReferenceLine(value:6), a!chartReferenceLine(showWhen:false, value:1/0)})""")
    lines = threshold.locator("line.reference")
    expect(lines).to_have_count(2)
    assert lines.first.get_attribute("stroke") == "#123456" and lines.first.get_attribute("stroke-dasharray") == "2 3"
    assert float(lines.first.get_attribute("y1")) == 153.75 and float(lines.last.get_attribute("y1")) == 107.5
    expect(threshold.get_by_text("Limit")).to_be_visible()
    ui = preview(g, """a!localVariables(local!path: {"Root"}, local!person: "ben", local!selected,
      {a!scatterChartField(data: {a!map(x:-1,y:4), a!map(x:3,y:0), a!map(x:null,y:9)}),
       a!orgChartField(value: local!person, saveInto: local!person, showTotalCounts: true),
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
    expect(org.locator(".branch").first).to_contain_text("2 total reports")
    expect(org.locator(".branch-node[aria-current]")).to_contain_text("1 total report")
    org.locator(".branch").last.get_by_role("button").click()
    expect(org.locator('.branch-node[aria-current]')).to_have_count(1)
    expect(org.locator(".branch-node[aria-current]")).to_contain_text("0 total reports")
    tree = ui.locator('[data-t=hierarchyBrowserFieldTree]')
    tree.get_by_role("button", name="One").click()
    expect(tree.get_by_text("Leaf")).to_be_visible()
    ui.get_by_role("button", name="Select Two").click()
    expect(ui.get_by_role("heading", name="Two")).to_be_visible()
    tree.get_by_role("button", name="Root").click()
    expect(tree.get_by_text("Leaf")).to_have_count(0)
    people = preview(g, """a!localVariables(local!path, local!who, {
       a!userBrowserFieldColumns(label: "People", rootGroup: a!groupsByName("EQ Users")[1], pathValue: local!path, pathSaveInto: local!path,
         selectionValue: local!who, selectionSaveInto: local!who, height: "SHORT"),
       a!headingField(text: if(isnull(local!who), "Nobody", "Chosen: " & local!who))})""")
    someone = people.locator(".browse button").first
    expect(someone).to_have_attribute("aria-pressed", "false")
    someone.click()
    expect(people.get_by_role("heading", name="Chosen: ")).to_be_visible()
    expect(people.locator(".browse button.on")).to_have_count(1)
    people.locator(".browse button.on").click()
    expect(people.get_by_role("heading", name="Nobody")).to_be_visible()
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


def application(g):
    tag = "B" + str(time.time_ns())[-7:]
    app = api(g, "POST", "studio/apps", dict(name=tag, prefix=tag, generate=True))

    def create(kind, name=None, **fields):
        return api(g, "POST", "studio/objects", dict(app=app["uuid"], kind=kind, name=name or tag + "_" + kind, **fields))["uuid"]

    return tag, create, next(x["uuid"] for x in app["made"] if x["kind"] == "group" and x["name"] == "Users")


def entity_query(g, url):
    tag, create, _ = application(g)
    dt = create("datatype", fields=[dict(name="id", type="Integer", key=True), dict(name="code", type="Text")])
    store = create("dataStore")
    path = "studio/objects/" + store
    api(g, "PUT", path, dict(version=1, lists=dict(entities=[dict(name="items", type=dt)])))
    entity = api(g, "GET", path)["data"]["entities"][0]["uuid"]
    create("constant", type="DataStoreEntity", value=[entity + "@" + store])
    rule = create("rule", expression="1")
    g.goto(url + "/suite/design/object/" + rule)
    area = g.locator(".stage textarea")
    area.fill("")
    query = g.get_by_role("button", name="Query", exact=True)
    dialog = g.locator("dialog[open]").last
    query.click()
    dialog.get_by_label("Query source").select_option("entity")
    dialog.get_by_label("Entity constant").select_option(tag + "_constant")
    dialog.get_by_role("button", name="Add measure").click()
    dialog.get_by_role("button", name="Preview").click()
    expect(dialog.locator(".qb-out")).to_contain_text("count1")
    expect(dialog.locator(".qb-out td")).to_have_text("0")
    dialog.get_by_role("button", name="Insert").click()
    original = area.input_value()
    assert original.startswith("a!queryEntity(")
    query.click()
    expect(dialog.get_by_label("Function of measure 1")).to_have_value("COUNT")
    dialog.get_by_label("Rows to return").fill("3")
    dialog.get_by_role("button", name="Cancel").click()
    expect(area).to_have_value(original)
    query.click()
    dialog.get_by_label("Rows to return").fill("4")
    dialog.get_by_role("button", name="Update").click()
    assert "batchSize: 4" in area.input_value()
    area.press("Control+z")
    expect(area).to_have_value(original)


def import_table(g, url):
    tag, create, _ = application(g)
    table = tag.lower() + "_stock"
    create("recordType", table=table, fields=[dict(name="sku", type="Text", key=True),dict(name="ready", type="Boolean")])
    def choose():
        g.evaluate("""async () => { await (await import('/suite/static/studio.js')).createBox('recordType','') }""")
        d = g.locator("dialog[open]").last
        d.get_by_label("Name", exact=True).fill(tag + " Inventory")
        d.get_by_label("Use an existing table").select_option(table)
        expect(d.get_by_role("row").filter(has_text="sku")).to_contain_text("Primary")
        expect(d.get_by_role("row").filter(has_text="ready")).to_contain_text("Boolean")
        return d
    choose().get_by_role("button", name="Cancel").click()
    with g.expect_response(lambda r: r.url.endswith("/studio/objects") and r.request.method == "POST") as reply:
        choose().get_by_role("button", name="Create", exact=True).click()
    imported = api(g, "GET", "studio/objects/" + reply.value.json()["uuid"])
    assert [x["column"] for x in imported["data"]["fields"]] == ["sku","ready"]
    g.goto(url + "/suite/")
    expect(g.get_by_role("heading", name="Home")).to_be_visible()


def news(g, url):
    tag, create, _ = application(g)
    feed = create("tempoFeed")
    rt = next(x["uuid"] for x in api(g, "GET", "studio/objects") if x["name"] == "EQ Request")
    key = api(g, "POST", "studio/test", dict(expression="a!queryRecordType(recordType:'recordType!EQ Request',pagingInfo:a!pagingInfo(1,1)).identifiers[1]"))["value"]
    g.goto(f"{url}/suite/records/{rt}/{key}")
    g.locator("summary").filter(has_text="News").click()
    g.get_by_label("Feed", exact=True).select_option(feed)
    g.get_by_label("New post").fill(tag + " @ana")
    g.get_by_role("button", name="Post", exact=True).click()
    expect(g.locator(".msg")).to_have_text(tag + " @ana")
    g.goto(url + "/suite/news")
    expect(g.get_by_text(tag + " @ana")).to_be_visible()


def upgrade(g, url):
    tag, create, _ = application(g)
    path = "studio/objects/" + create("processModel")
    o = api(g, "GET", path)
    m = o["model"]
    m["nodes"][0]["to"][0]["to"] = 2
    m["nodes"].append(dict(id=2, kind="internal.17", name="Review", x=300, y=200,
                           assignees=[dict(kind="user", value="admin")], to=[dict(to=1)]))
    api(g, "PUT", path, dict(version=o["version"], model=m))
    pid = api(g, "POST", path + "/start", dict(inputs={}))["id"]
    o = api(g, "GET", path)
    o["model"]["nodes"][1]["name"] = "Revised ending"
    api(g, "PUT", path, dict(version=o["version"], model=o["model"]))
    g.goto(url + "/suite/admin/processes")
    button = g.get_by_role("row").filter(has_text=tag).get_by_role("button", name="Upgrade")
    button.click()
    g.keyboard.press("Escape")
    expect(button).to_be_visible()
    g.goto(url + "/suite/design/monitor")
    g.get_by_role("button", name="Process Activity", exact=True).last.click()
    button.click()
    with g.expect_response(lambda r: f"/processes/{pid}/upgrade" in r.url) as res:
        g.get_by_role("button", name="Upgrade process", exact=True).click()
    assert res.value.ok, res.value.text()
    expect(button).to_have_count(0)
    run = next(p for p in api(g, "GET", "admin/processes") if p["id"] == pid)
    assert run["version"] == run["latest"] and run["status"] == "active"
    api(g, "POST", f"admin/processes/{pid}/cancel", {})


def site(g, url):
    tag, create, group = application(g)
    target = create("interface")
    site = create("site", url=tag)
    def page(name):
        return dict(url=name, name=name, targetType="interface", target=target)
    api(g, "PUT", "studio/objects/" + target, dict(version=1, change=dict(params=[dict(name="topic", type="Text")],
        expression='a!headingField(text: "Topic " & ri!topic)')))
    pages = [page("Start"), page("Secret"), dict(url="Group", name="Group", group=True, children=[page("Child")])]
    api(g, "PUT", "studio/objects/" + site, dict(version=1, lists=dict(pages=pages)))
    address = api(g, "POST", "studio/test", dict(expression=f'a!urlForSite(site!{tag}_site.pages.Child, a!map(topic: "Café & Tea"))'))["value"]
    g.goto(url + address)
    expect(g.get_by_text("Topic Café & Tea", exact=True)).to_be_visible()
    g.goto(url + "/suite/design/object/" + site)
    return tag, group


def nested_navigation(g, url):
    tag, _ = site(g, url)
    editor = g.url
    dlg = g.locator("dialog[open]").last
    def hide(action):
        g.locator(".card-row .grow").filter(has_text="Secret").click()
        dlg.get_by_label("Hide from navigation").check()
        dlg.get_by_role("button", name=action, exact=True).click()
    hide("Cancel")
    hide("OK")
    expect(g.locator(".brand-box nav")).not_to_contain_text("Secret")
    g.keyboard.press("Control+z")
    expect(g.locator(".brand-box nav")).to_contain_text("Secret")
    hide("OK")
    g.get_by_role("button", name="Add group to Group").click()
    dlg.get_by_label("Title").fill("Inside")
    dlg.get_by_role("button", name="Add", exact=True).click()
    g.get_by_role("button", name="Actions for Child").click()
    g.get_by_role("menuitem", name="Move into Inside").click()
    g.get_by_label("Display Name", exact=True).fill("Field guide")
    g.keyboard.press("Tab")
    g.keyboard.press("Control+s")
    expect(g.locator(".ed-head .saved")).to_have_text("Version 3")
    base = url + "/suite/sites/" + tag
    g.goto(base)
    expect(g.locator(".site-logo")).to_have_text("Field guide")
    g.locator(".site-bar nav").get_by_role("button", name="Group").click()
    g.get_by_role("menuitem", name="Inside").click()
    g.get_by_role("menuitem", name="Child").click()
    expect(g).to_have_url(base + "/page/Child")
    expect(g.get_by_text("Topic", exact=True)).to_be_visible()
    g.goto(base + "/page/Secret?topic=Direct")
    expect(g.get_by_text("Topic Direct")).to_be_visible()
    expect(g.locator(".site-bar nav")).not_to_contain_text("Secret")
    g.goto(editor)
    g.get_by_role("button", name="Sidebar", exact=True).click()
    g.keyboard.press("Control+s")
    expect(g.locator(".ed-head .saved")).to_have_text("Version 4")
    address = api(g, "POST", "studio/test", dict(expression=f'a!urlForSite(site!{tag}_site.pages.Child)'))["value"]
    g.goto(url + address)
    expect(g.locator(".s-side nav a[aria-current]")).to_have_text("Child")
    expect(g.locator(".s-side nav")).not_to_contain_text("Secret")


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


def profiles(g, url):
    admin = url + "/suite/admin/profiles"
    g.goto(admin)
    dlg = g.locator("dialog[open]").last
    new = g.get_by_role("button", name="New CSS profile")
    new.click()
    dlg.get_by_label("Profile name").fill("Discard")
    dlg.get_by_role("button", name="Cancel").click()
    expect(g.get_by_text("Discard")).to_have_count(0)
    new.click()
    dlg.get_by_label("Profile name").fill("Readers")
    dlg.get_by_label("Typeface").select_option("serif")
    dlg.get_by_label("Heading colour").fill("#135724")
    dlg.get_by_label("Heading weight").select_option("800")
    dlg.get_by_role("button", name="Save profile").click()
    row = g.get_by_role("row").filter(has_text="Readers")
    expect(row).to_contain_text("serif")
    tag, _ = site(g, url)
    editor = g.url
    picker = g.get_by_label("CSS profile", exact=True)
    picker.select_option("Readers")
    sample = g.locator(".brand-box .sample h2")
    expect(sample).to_have_css("color", "rgb(19, 87, 36)")
    g.keyboard.press("Control+z")
    expect(picker).to_have_value("")
    expect(sample).not_to_have_css("color", "rgb(19, 87, 36)")
    picker.select_option("Readers")
    g.keyboard.press("Control+s")
    expect(g.locator(".ed-head .saved")).to_have_text("Version 3")
    g.reload()
    expect(picker).to_have_value("Readers")
    g.goto(url + "/suite/sites/" + tag)
    heading = g.get_by_role("heading", name="Topic")
    expect(heading).to_have_css("font-weight", "800")
    expect(heading).to_have_css("color", "rgb(19, 87, 36)")
    g.goto(admin)
    row.get_by_role("button", name="Edit").click()
    dlg.get_by_label("Heading colour").fill("#124578")
    dlg.get_by_role("button", name="Save profile").click()
    expect(g.get_by_text("CSS profiles saved")).to_be_visible()
    g.goto(url + "/suite/sites/" + tag)
    expect(heading).to_have_css("color", "rgb(18, 69, 120)")
    g.goto(admin)
    row.get_by_role("button", name="Delete").click()
    dlg.get_by_role("button", name="Delete profile").click()
    expect(row).to_have_count(0)
    g.goto(editor)
    expect(picker).to_have_value("Readers")
    expect(picker).to_contain_text("missing here")


def branding(g, url):
    tag, _ = site(g, url)
    editor = g.url
    dlg = g.locator("dialog[open]").last
    def expression(label, value):
        g.get_by_role("button", name=label, exact=True).click()
        dlg.locator("textarea").fill(value)
        dlg.get_by_role("button", name="Apply").click()
    expression("Display name expression", '"Hi " & loggedInUser()')
    expression("fx Accent Color expression", 'if(true(), "#174f80", "#000000")')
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
    expect(g.locator(".branding-errors")).to_contain_text("blank name")
    expect_name = tag + "_site"
    assert api(g, "GET", "site/" + tag)["name"] == expect_name
    assert next(s["name"] for s in api(g, "GET", "home")["sites"] if s["url"] == tag) == expect_name

    expression("fx Accent Color expression", '"oops"')
    expression("Display name expression", 'loggedInUser() & rand()')
    g.keyboard.press("Control+s")
    expect(g.locator(".branding-errors")).to_contain_text("Accent Color")
    expect(g.locator(".branding-errors")).not_to_contain_text("blank name")
    first = api(g, "GET", "site/" + tag)
    assert first["name"].startswith("admin") and first["style"]["accentColor"] is None
    assert "brandingErrors" not in first
    # Each node caches for itself, so another node may have drawn its own random number
    assert next(s["name"] for s in api(g, "GET", "home")["sites"] if s["url"] == tag).startswith("admin")
    g.reload()
    expect(g.locator(".branding-errors")).to_contain_text("six-digit colour")
    grove = g.get_by_role("button", name="Grove", exact=True)
    grove.click()
    expect(g.locator(".brand-box .site")).to_have_css("background-color", "rgb(240, 247, 242)")
    expect(g.locator(".brand-box .site-bar")).to_have_css("background-color", "rgb(24, 59, 50)")
    expect(g.get_by_label("Accent Color", exact=True)).to_have_value("#14664D")
    g.get_by_role("button", name="Undo", exact=True).click()
    expect(g.get_by_label("Accent Color", exact=True)).to_have_value("oops")
    expect(g.get_by_label("Page Background Color", exact=True)).to_have_value("#e1eef3")
    grove.click()
    g.keyboard.press("Control+s")
    expect(g.locator(".ed-head .saved")).to_have_text("Version 6")
    g.reload()
    expect(grove).to_have_attribute("aria-pressed", "true")
    style = api(g, "GET", "site/" + tag)["style"]
    assert [style[k] for k in ["headerBackgroundColor","accentColor","pageBackground"]] == ["#183B32","#14664D","#F0F7F2"]
    assert style["pageCase"] == "UPPERCASE"


def environment(g, url):
    import base64, hashlib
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
        image = base64.b64decode(logo.split(",")[1])
        digest = hashlib.sha256(image).hexdigest()
        path = "/suite/api/branding/logo/" + digest
        b = api(g, "GET", "branding")
        assert b["logoHash"] == digest and "logo" not in b and api(g, "GET", "home")["branding"] == b
        expect(g.locator(".brand img")).to_have_attribute("src", path)
        api(g, "PUT", "admin/branding", b)
        visitor = g.context.browser.new_page()
        visitor.goto(url + "/suite/")
        expect(visitor.locator(".signin h1")).to_have_text("North office")
        expect(visitor.locator(".signin img")).to_have_attribute("src", path)
        res = visitor.request.get(url + path)
        assert res.body() == image and res.headers["content-type"] == "image/png"
        assert res.headers["x-content-type-options"] == "nosniff" and "immutable" in res.headers["cache-control"]
        expect(visitor.locator(".signin .primary")).to_have_css("background-color", "rgb(18, 58, 188)")
        assert visitor.request.put(url + "/suite/api/admin/branding", data={}).status == 401
        visitor.close()
        rejected = g.request.put(url + "/suite/api/admin/branding", data={"logo": "data:text/html;base64,AA=="},
                                 headers={"x-csrf": api(g, "GET", "me")["csrf"]})
        assert rejected.status == 400 and api(g, "GET", "branding")["name"] == "North office"
        jpeg = g.evaluate("document.createElement('canvas').toDataURL('image/jpeg')")
        api(g, "PUT", "admin/branding", {"logo": jpeg})
        assert g.request.get(url + path).status == 404
        new_path = "/suite/api/branding/logo/" + api(g, "GET", "branding")["logoHash"]
        assert g.request.get(url + new_path).headers["content-type"] == "image/jpeg"
        api(g, "PUT", "admin/branding", {})
        assert g.request.get(url + new_path).status == 404
    finally:
        api(g, "PUT", "admin/branding", old)


def layout(g, url):
    g.goto(url + "/suite/")
    expect(g.get_by_role("heading", name="Home")).to_be_visible()
    ui = preview(g, """a!headerContentLayout(backgroundColor: "#eef1ff", contentsPadding: "NONE", contents: {
      a!columnsLayout(spacing: "NONE", columns: {
        a!columnLayout(width: "1X", contents: a!stampField(text: "A", size: "TINY", contentColor: "#123456")),
        a!columnLayout(showWhen: false(), contents: 1/0),
        a!columnLayout(width: "3X", contents: a!cardLayout(style: "STANDARD", showBorder: false(),
          decorativeBarPosition: "END", shape: "ROUNDED", padding: "MORE", marginBelow: "NONE",
          contents: a!richTextDisplayField(value: {
            a!richTextItem(text: "Combined", style: {"UNDERLINE", "STRIKETHROUGH", "EMPHASIS"}),
            a!richTextImage(image: a!webImage(source: "/suite/static/logo.svg", altText: "Inline"), size: "MEDIUM")
          })))
      }),
      a!cardLayout(style: "#123456", marginBelow: "NONE", contents: a!headingField(text: "Dark")),
      a!imageField(size: "ICON_PLUS", align: "END", images: {
        a!webImage(showWhen: false(), source: "not-here"),
        a!webImage(source: "/suite/static/logo.svg", altText: "Badge")
      }),
      a!billboardLayout(backgroundMedia: a!webImage(source: "/suite/static/logo.svg"),
        overlay: a!fullOverlay(contents: a!headingField(text: "Welcome")))
    })""")
    columns = ui.locator(".col")
    expect(columns).to_have_count(2)
    w = lambda el: el.bounding_box()["width"]
    assert abs(w(columns.last) - 3 * w(columns.first)) < 2
    expect(ui.locator(".stamp")).to_have_css("color", "rgb(18, 52, 86)")
    assert w(ui.locator(".stamp")) < 40
    card = ui.locator(".card-l").first
    expect(card).to_have_css("padding", "24px")
    expect(card).to_have_css("border-left-width", "0px")
    expect(card).to_have_css("border-right-width", "5px")
    expect(ui.get_by_text("Combined")).to_have_css("text-decoration-line", "underline line-through")
    expect(ui.get_by_alt_text("Inline")).to_be_visible()
    expect(ui.get_by_text("Dark")).to_have_css("color", "rgb(255, 255, 255)")
    expect(ui.locator(".imgs img")).to_have_count(1)
    badge = ui.get_by_alt_text("Badge")
    expect(badge).to_have_css("height", "32px")
    assert badge.evaluate("e => Math.abs(e.getBoundingClientRect().right - e.parentElement.getBoundingClientRect().right) < 1")
    expect(ui.locator(".imgs").locator("..").locator("..")).to_have_css("margin-top", "0px")
    assert "logo.svg" in ui.locator(".hero").evaluate("e => getComputedStyle(e).backgroundImage")
    ui.evaluate("e => e.style.width = '350px'")
    assert abs(w(columns.first) - w(columns.last)) < 2
    assert ui.evaluate("e => e.scrollWidth <= e.clientWidth")
    ui = preview(g, """a!headerContentLayout(isHeaderFixed: true, contentsPadding: "NONE",
      header: a!billboardLayout(overlay: a!columnOverlay(position:"END", alignVertical:"BOTTOM",
        style:"LIGHT", contents:a!headingField(text:"Hello"))),
      contents: {a!columnsLayout(stackWhen: {"TABLET_PORTRAIT"}, columns:{a!columnLayout(),a!columnLayout()}),
        a!columnsLayout(stackWhen:"NEVER",columns:{a!columnLayout(),a!columnLayout()})})""")
    expect(ui.locator(".fixed-header")).to_have_css("position", "sticky")
    expect(ui.locator(".billboard-overlay")).to_have_css("justify-content", "end")
    assert ui.locator(".billboard-overlay").bounding_box()["x"] > ui.bounding_box()["x"] + w(ui)/2
    for width, stacked in [(481, True), (480, False), (769, False)]:
        ui.evaluate("(e,w) => e.style.width = w+'px'", width)
        assert (w(columns.first) == width) == stacked
        assert w(columns.last) < width
    ui = preview(g, 'a!formLayout(titleBar:a!headerTemplateFull(title:"New", secondaryText:"Details", stampIcon:"home"))')
    expect(ui.locator(".full-header")).to_contain_text("Details")
    assert w(ui.locator(".full-header")) == w(ui)
    ui = preview(g, """a!wizardLayout(style: "DOT_VERTICAL", titleBar: a!sidebarTemplate(
      "Register", "Two steps", backgroundColor: "#123456", width: "MEDIUM_PLUS",
      image: a!webImage(source: "/suite/static/logo.svg", altText: "Badge"),
      additionalContents: a!richTextNumberedList({a!richTextListItem("Read the terms")})),
      steps: {a!wizardStep(label: "One", contents: a!headingField(text: "Begin")),
              a!wizardStep(label: "Two", contents: a!headingField(text: "Finish"))})""")
    bar = ui.locator(".sidebar-header")
    body = ui.locator(".form")
    ui.evaluate("e => e.style.width = '960px'")
    assert w(bar) == 300 and body.bounding_box()["x"] > bar.bounding_box()["x"]
    expect(bar.get_by_alt_text("Badge")).to_be_visible()
    expect(bar.locator("[aria-current]")).to_have_text("One")
    expect(bar.locator(".steps + .sidebar-extra")).to_contain_text("Read the terms")
    ui.evaluate("e => e.style.width = '350px'")
    expect(bar.get_by_alt_text("Badge")).to_be_hidden()
    expect(bar.get_by_text("Read the terms")).to_be_visible()
    assert body.bounding_box()["y"] > bar.bounding_box()["y"] and w(bar) == w(ui)
    ui.get_by_role("button", name="Next").click()
    expect(bar.locator("[aria-current]")).to_have_text("Two")
    expect(body).to_contain_text("Finish")
    ui.get_by_role("button", name="Back").click()
    expect(body).to_contain_text("Begin")
    # Use a real uploaded document as well as a URL.
    doc = g.evaluate("""async () => {
        const {api} = await import('/suite/static/core.js');
        const f = new FormData(), canvas = document.createElement('canvas');
        f.append('file', await new Promise(resolve => canvas.toBlob(resolve)), 'test.png');
        return (await api('POST', 'documents', f))[0].id;
    }""")
    ui = preview(g, f'''a!imageField(images: a!documentImage(document: "{doc}", altText: "Uploaded",
       link: a!safeLink(uri: "https://example.org/")), size: "SMALL", style: "AVATAR")''')
    img = ui.get_by_alt_text("Uploaded")
    expect(img).to_have_css("width", "100px")
    expect(img).to_have_css("border-radius", "50%")
    expect(ui.get_by_role("link")).to_have_attribute("href", "https://example.org/")
    img.evaluate("e => e.decode()")
    ui = preview(g, f"""{{a!imageField(isGallery: true, images: {{
      a!documentImage(document: "{doc}", caption: "Front"), a!documentImage(document: "{doc}", caption: "Back")}}),
      a!documentViewerField(document: "{doc}", label: "Preview"),
      a!videoField(videos: a!webVideo(source: "https://example.org/clip.mp4", caption: "Tour")),
      a!videoField(videos: a!webVideo(source: "javascript:bad")),
      a!richTextDisplayField(value: a!richTextIcon(icon: "check-circle", altText: "Approved", link: a!safeLink(uri: "https://example.org/")))}}""")
    expect(ui.locator("video")).to_have_count(1)
    expect(ui.locator("video")).to_have_attribute("src", "https://example.org/clip.mp4")
    expect(ui.get_by_role("link", name="Approved")).to_be_visible()
    ui.evaluate("e => e.style.width = '350px'")
    assert ui.evaluate("e => e.scrollWidth <= e.clientWidth")
    expect(ui.frame_locator("iframe").locator("img")).to_be_visible()
    ui.get_by_role("button", name="Front").click()
    g.keyboard.press("ArrowRight"); expect(g.get_by_role("dialog")).to_contain_text("2 / 2 Back")
    g.keyboard.press("Escape")
    import io, zipfile
    data = io.BytesIO()
    with zipfile.ZipFile(data, "w", zipfile.ZIP_DEFLATED) as z:
        z.writestr("word/document.xml", "<document><body><p><r><t>Review &amp; sign</t></r></p></body></document>")
    ids = g.evaluate("""async bytes => {
        const {api} = await import('/suite/static/core.js');
        const files = new FormData();
        files.append('file', new Blob([new Uint8Array(bytes)]), 'Draft.docx');
        files.append('file', new Blob(['legacy']), 'Accounts.xls');
        return (await api('POST', 'documents', files)).map(f => f.id);
    }""", list(data.getvalue()))
    ui = preview(g, f"""{{a!documentViewerField(document: "{ids[0]}"),
      a!documentViewerField(document: "{ids[1]}"),
      a!richTextDisplayField(value: {{a!richTextIcon("file-word-o", "Word"),
        a!richTextIcon("calendar-check", "Booked"), a!richTextIcon("paper-plane", "Sent")}})}}""")
    expect(ui.locator(".word-preview")).to_contain_text("Review & sign")
    expect(ui.locator(".document-card").last).to_contain_text("Accounts.xls")
    expect(ui.locator("iframe")).to_have_count(0)
    with g.expect_download() as download:
        ui.get_by_role("link", name="Download document").first.click()
    assert download.value.suggested_filename == "Draft.docx"
    assert download.value.path().read_bytes() == data.getvalue()
    paths = [ui.get_by_role("img", name=name).locator("path").get_attribute("d") for name in ("Word", "Booked", "Sent")]
    assert len(set(paths)) == 3 and all(not path.startswith("M12 10a2") for path in paths)
    ui = preview(g, """a!formLayout(titleBar: a!headerTemplateImage(title: "Apply", image: a!webImage(source: "/suite/static/logo.svg", altText: "Logo")),
      contents: {a!newsEntryLink("Announcement", 42), a!newsEntryLink("Missing", null),
        a!webContentField(source: "javascript:bad"), a!webContentField(source: "/suite/tasks")})""")
    expect(ui.get_by_alt_text("Logo")).to_be_visible()
    expect(ui.get_by_role("link")).to_have_attribute("href", "/suite/news?entry=42")
    expect(ui.locator("iframe")).to_have_count(0)
    ui = preview(g, """a!localVariables(local!x, {
      a!textField(label: "Unrelated", required: true, value: local!x, saveInto: local!x),
      a!linkField(links: a!submitLink(label: "Use default", validationGroup: "other", value: "Done", saveInto: local!x))})""")
    ui.get_by_role("button", name="Use default").click()
    expect(ui.get_by_label("Unrelated")).to_have_value("Done")
    ui = preview(g, """a!gridField(data: 'recordType!EQ Request', columns: a!gridColumn(label: "Test", value: fv!row['recordType!EQ Request.fields.title']),
      recordActions: {a!recordActionItem(action: 'recordType!EQ Request.actions.newRequest')})""")
    ui.get_by_role("button", name="New request").click()
    expect(g.get_by_role("dialog").get_by_label("Title")).to_be_visible()
    g.keyboard.press("Escape")


def typing(g, url):
    """Typing that saves as it goes and a picker that asks a rule."""
    tag, create, _ = application(g)
    rule = create("rule", name=tag + "_Suggest")
    api(g, "PUT", "studio/objects/" + rule, dict(version=1, change=dict(params=[dict(name="text", type="Text")],
        expression='''a!dataSubset(data: {ri!text & " One", ri!text & " Two"}, identifiers: {71, 72})''')))
    ui = preview(g, f"""a!localVariables(local!name, local!pick, {{
      a!textField(label: "Name", value: local!name, saveInto: local!name, refreshAfter: "KEYPRESS"),
      a!richTextDisplayField(value: "Hello " & local!name & "."),
      a!pickerFieldCustom(label: "Depot", value: local!pick, saveInto: local!pick, maxSelections: 1,
        selectedLabels: if(isnull(local!pick), {{}}, "Depot " & local!pick), suggestFunction: rule!{tag}_Suggest(text: _)),
      a!textField(label: "Depot key", readOnly: true, value: local!pick)}})""")
    # A slow reply, so typing carries on while the first part is being saved
    g.evaluate("""() => { const real = window.realFetch = window.fetch;
        window.fetch = async (...a) => { const r = await real(...a); await new Promise(f => setTimeout(f, 900)); return r; }; }""")
    name = ui.get_by_label("Name", exact=True)
    name.press_sequentially("Smi", delay=20)
    g.wait_for_timeout(550)
    name.press_sequentially("th", delay=20)
    expect(ui.get_by_text("Hello Smith.")).to_be_visible(timeout=8000)
    expect(name).to_have_value("Smith")
    expect(name).to_be_focused()
    g.evaluate("() => { window.fetch = window.realFetch; }")
    ui.get_by_label("Depot", exact=True).press_sequentially("North", delay=20)
    ui.get_by_role("button", name="North Two").click()
    expect(ui.get_by_text("Depot 72")).to_be_visible()
    ui.get_by_role("button", name="Remove Depot 72").click()
    expect(ui.get_by_text("Depot 72")).to_have_count(0)


def portal(g, url):
    styles = api(g, "GET", "admin/css-profiles")
    api(g, "PUT", "admin/css-profiles", {**styles, "profiles": styles["profiles"] + [dict(name="Visitor", labelColor="#476abc")]})
    tag, create, _ = application(g)
    tag = tag.lower()
    face = create("interface")
    expr = '''a!localVariables(local!seen: false(), a!headerContentLayout(
        header: a!billboardLayout(overlay:a!barOverlay(position:"TOP",style:"SEMI_DARK",contents:a!headingField(text:"Jobs"))),
        contents: a!cardLayout(style: "NAVY_SCHEME", padding: "LESS",
        contents: {a!stampField(text: "Go", link: a!dynamicLink(saveInto: a!save(local!seen, true()))),
        a!headingField(text: "Opened", showWhen: local!seen),
        a!headingField(text: if(a!isPageWidth("PHONE"), "Compact view", "Full view")),
        a!imageField(size:"ICON", images:{
          a!documentImage(document:a!iconIndicator("STATUS_OK"), altText:"Running"),
          a!documentImage(document:a!iconNewsEvent("FILE_DOCX","PURPLE"), altText:"Instructions")}),
        a!newsEntryLink(label: "Internal", entry: 42),
        a!webContentField(source: "https://example.org/map", altText: "Office map", height: "SHORT"),
        a!portalPageLink(label: "Find jobs", page: "results", parameters: a!map(q: "R&D + café", count: 41))})))'''
    api(g, "PUT", "studio/objects/" + face, dict(version=1, change=dict(expression=expr)))
    path = "studio/objects/" + create("portal", url=tag)
    page = dict(name="Start", url="start", target=face)
    api(g, "PUT", path, dict(version=1, portal=dict(pages=[page], serviceAccount="ana", published=True)))
    # The settings dialog opts individual inputs in. The other input stays private.
    detail = create("interface", name=tag + "_Detail")
    params = [dict(name="q", type="Text"), dict(name="privateField", type="Text"), dict(name="count", type="Integer")]
    expr = '''a!formLayout(titleBar: a!headerTemplateSidebar(title: "Search jobs"),
      contents: {a!textField(label: "Search", value: ri!q, saveInto: ri!q),
      a!headingField(text: "Results for " & ri!q & ri!privateField),
      a!headingField(text: "Next " & (ri!count + 1))})'''
    api(g, "PUT", "studio/objects/" + detail, dict(version=1, change=dict(expression=expr, params=params)))
    g.goto(url + "/suite/design/object/" + path.split("/")[-1])
    g.get_by_role("button", name="Add page").click()
    g.get_by_label("Name of page 2").fill("Results")
    g.get_by_label("Interface of page 2").select_option(detail)
    g.get_by_role("button", name="Move page 2 up").click()
    expect(g.get_by_label("Name of page 1")).to_have_value("Results")
    g.keyboard.press("Control+z")
    expect(g.get_by_label("Name of page 1")).to_have_value("Start")
    settings = g.get_by_role("button", name="Settings for page 2")
    dlg = g.locator("dialog[open]").last
    settings.click()
    dlg.get_by_label("privateField (Text)").check()
    dlg.get_by_role("button", name="Cancel").click()
    settings.click()
    expect(dlg.get_by_label("privateField (Text)")).not_to_be_checked()
    dlg.get_by_label("q (Text)").check()
    dlg.get_by_label("count (Integer)").check()
    dlg.get_by_label("Use full page width").check()
    dlg.get_by_role("button", name="Apply").click()
    g.get_by_label("Header colour").fill("#123456")
    g.get_by_label("CSS profile").select_option("Visitor")
    g.keyboard.press("Control+s")
    expect(g.locator(".ed-head .saved")).to_have_text("Version 3")
    settings.click()
    expect(dlg.get_by_label("q (Text)")).to_be_checked()
    dlg.get_by_role("button", name="Cancel").click()
    visitor = g.context.browser.new_page()
    try:
        link = api(g, "POST", "studio/test", dict(expression=f'a!urlForPortal(portal!{tag}_portal.pages.results, a!map(q: "C++", count: 8))'))["value"]
        visitor.goto(url + link)
        expect(visitor.locator(".sidebar-header")).to_have_text("Search jobs")
        expect(visitor.get_by_label("Search")).to_have_value("C++")
        expect(visitor.locator(".sidebar-form .lbl")).to_have_css("color", "rgb(71, 106, 188)")
        expect(visitor.get_by_text("Next 9")).to_be_visible()
        visitor.goto(url + "/suite/portal/" + tag + "/start")
        expect(visitor.get_by_text("Internal", exact=True)).to_be_visible()
        expect(visitor.get_by_role("img", name="Running")).to_have_css("width", "24px")
        expect(visitor.get_by_role("img", name="Instructions")).to_have_css("color", "rgb(118, 68, 138)")
        expect(visitor.locator(".imgs img")).to_have_count(0)
        expect(visitor.locator('a[href*="news"]')).to_have_count(0)
        frame = visitor.locator('iframe[title="Office map"]')
        expect(frame).to_have_attribute("sandbox", "allow-scripts")
        expect(frame).to_have_attribute("src", "https://example.org/map")
        expect(frame).to_have_css("height", "200px")
        expect(visitor.locator(".portal .card-l")).to_have_css("padding", "8px")
        for viewport in [390, 1200]:
            visitor.set_viewport_size({"width": viewport, "height": 820})
            expect(visitor.get_by_text("Compact view" if viewport == 390 else "Full view", exact=True)).to_be_visible()
            hero = visitor.locator(".billboard").bounding_box()
            assert hero["width"] == visitor.locator(".portal").bounding_box()["width"]
            assert visitor.locator(".billboard-overlay").bounding_box()["y"] == hero["y"]
        expect(visitor.get_by_text("Opened")).to_have_count(0)
        visitor.get_by_text("Go", exact=True).click()
        expect(visitor.get_by_text("Opened")).to_be_visible()
        base = url + "/suite/portal/" + tag
        visitor.get_by_role("link", name="Find jobs").click()
        expect(visitor.get_by_label("Search")).to_have_value("R&D + café")
        expect(visitor.get_by_text("Next 42")).to_be_visible()
        expect(visitor.locator(".portal.full")).to_be_visible()
        expect(visitor.locator(".portal-top")).to_have_css("background-color", "rgb(18, 52, 86)")
        expect(visitor.locator("nav [aria-current]")).to_have_text("Results")
        visitor.reload()
        expect(visitor.get_by_label("Search")).to_have_value("R&D + café")
        visitor.get_by_label("Search").fill("Books")
        visitor.keyboard.press("Tab")
        expect(visitor.get_by_text("Results for Books", exact=True)).to_be_visible()
        visitor.set_viewport_size(dict(width=360, height=720))
        visitor.get_by_role("link", name="Start", exact=True).click()
        expect(visitor.get_by_text("Go", exact=True)).to_be_visible()
        assert visitor.evaluate("document.documentElement.scrollWidth <= innerWidth")
        visitor.goto(base + "/results?q=%22%26rand%28%29&privateField=ignore")
        expect(visitor.get_by_text('Results for "&rand()', exact=True)).to_be_visible()
        visitor.goto(base + "/results?count=bad")
        expect(visitor.locator(".oops")).to_contain_text("URL parameter count")
        visitor.goto(base + "/missing")
        expect(visitor.locator(".oops")).to_contain_text("no page")
        visitor.goto(base)
        expect(visitor.get_by_text("Go", exact=True)).to_be_visible()
    finally:
        visitor.close()
        api(g, "PUT", path, dict(version=3, portal=dict(published=False)))
        api(g, "PUT", "admin/css-profiles", {**styles, "revision": styles["revision"] + 1})
    api(g, "PUT", "studio/objects/" + detail, dict(version=2, change=dict(params=params[:-1])))
    g.reload()
    g.locator(".guide.warn").click()
    expect(dlg).to_contain_text("URL parameter count has no matching interface input")
    g.keyboard.press("Escape")
    api(g, "PUT", "studio/objects/" + detail, dict(version=3, change=dict(params=params)))


def mail_inputs(g, url):
    tag, create, _ = application(g)
    model = create("processModel")
    path = "studio/objects/" + model
    obj = api(g, "GET", path)
    graph = obj["model"]
    graph["nodes"][0].update(to=[dict(to=2)])
    graph["nodes"].append(dict(id=2, kind="internal3.sendemail3", name="Notice", x=300, y=200,
        params=[dict(name="To", type="Any Type", expr='"team@example.org"')], to=[dict(to=1)]))
    api(g, "PUT", path, dict(version=obj["version"], model=graph))
    g.goto(url + "/suite/design/object/" + model)
    def edit():
        g.locator('.modeler .node[data-id="2"]').press("Enter")
    dialog = g.get_by_role("dialog")
    reply = dialog.get_by_label("ReplyTo", exact=True)
    files = dialog.get_by_label("Attachments", exact=True)
    edit()
    reply.fill('"dropped@example.org"')
    dialog.get_by_role("button", name="Cancel").click()
    edit()
    expect(reply).to_have_value("")
    reply.fill('"support@example.org"')
    files.fill("null")
    dialog.get_by_role("button", name="Done").click()
    g.locator(".modeler").focus()
    g.keyboard.press("Control+z")
    edit()
    expect(reply).to_have_value("")
    dialog.get_by_role("button", name="Cancel").click()
    g.locator(".modeler").focus()
    g.keyboard.press("Control+Shift+z")
    with g.expect_response(lambda r: path in r.url and r.request.method == "PUT") as saved:
        g.locator(".toolbar").get_by_role("button", name="Save & Publish").click()
    assert saved.value.ok, saved.value.text()
    g.reload()
    edit()
    expect(reply).to_have_value('"support@example.org"')
    expect(files).to_have_value("null")
    expect(dialog.get_by_label("To", exact=True)).to_have_value('"team@example.org"')
    dialog.get_by_role("button", name="Cancel").click()


def gateway_chain(g, url):
    tag, create, _ = application(g)
    path = "studio/objects/" + create("processModel")
    obj = api(g, "GET", path)
    graph = obj["model"]
    graph["nodes"][0].update(to=[dict(to=2)])
    def review(i, name, to):
        return dict(id=i, kind="internal.17", name=name, x=120*i, y=150,
                    assignees=[dict(kind="expression", value="pp!initiator")], to=[dict(to=to, chained=True)])
    graph["nodes"].extend([review(2, tag+" first", 3),
        dict(id=3, kind="core.4", name="Route", x=360, y=150, rules=[dict(expr="true", to=4)],
             defaultTo=1, to=[dict(to=4, chained=True),dict(to=1)]), review(4, tag+" next", 1)])
    api(g, "PUT", path, dict(version=obj["version"], model=graph))
    pid = api(g, "POST", path + "/start", dict(inputs={}))["id"]
    def task(name):
        return next(t["id"] for t in api(g, "GET", "tasks") if t["name"] == tag+" "+name)
    g.goto(url + "/suite/tasks/" + str(task("first")))
    done = g.get_by_role("button", name="Done", exact=True)
    done.click()
    expect(g.get_by_text(tag+" next", exact=True).first).to_be_visible()
    expect(g).to_have_url(url + "/suite/tasks/" + str(task("next")))
    done.click()
    expect(g).to_have_url(url + "/suite/")
    assert api(g, "GET", f"studio/process/{pid}")["status"] == "completed"


def stuck_join(g, url):
    tag, create, _ = application(g)
    path = "studio/objects/" + create("processModel")
    obj = api(g, "GET", path)
    graph = obj["model"]
    graph["nodes"][0].update(to=[dict(to=2)])
    graph["nodes"].extend([
        dict(id=2, kind="core.2", name="Collect notes", x=300, y=200, to=[dict(to=1)]),
        dict(id=3, kind="internal.16", name="Review notes", x=300, y=350, to=[dict(to=2)])])
    api(g, "PUT", path, dict(version=obj["version"], model=graph))
    pid = api(g, "POST", path + "/start", dict(inputs={}))["id"]
    g.goto(url + "/suite/design/monitor")
    g.get_by_role("button", name="Process Activity", exact=True).last.click()
    row = g.get_by_role("row").filter(has_text=tag)
    expect(row.get_by_text("Stuck", exact=True)).to_be_visible()
    expect(row).to_contain_text("Collect notes is waiting for Review notes")
    expect(row.get_by_role("button", name="Repair")).to_be_visible()
    api(g, "POST", f"admin/processes/{pid}/cancel", {})


def scheduled_repair(g, url):
    import json
    tag, create, group = application(g)
    model = create("processModel")
    path = "studio/objects/" + model
    g.goto(url + "/suite/design/object/" + model)
    def press(name):
        g.get_by_role("button", name=name, exact=True).last.click()
    def timer():
        g.locator('.modeler .node[data-id="0"]').press("Enter")
        g.get_by_role("dialog").get_by_role("button", name="Timer", exact=True).click()
    timer()
    g.get_by_label("Start on a schedule").check()
    press("Cancel")
    timer()
    expect(g.get_by_label("Start on a schedule")).not_to_be_checked()
    g.get_by_label("Start on a schedule").check()
    g.get_by_label("First start").fill("2090-01-02T08:15")
    g.get_by_label("Time zone", exact=True).select_option("Europe/Paris")
    g.get_by_label("Repeat", exact=True).select_option("weekly")
    g.get_by_label("Wed", exact=True).check()
    g.get_by_label("Business calendar").fill("Default")
    press("Done")
    g.locator(".modeler").focus()
    g.keyboard.press("Control+z")
    timer()
    expect(g.get_by_label("Start on a schedule")).not_to_be_checked()
    press("Cancel")
    g.locator(".modeler").focus()
    g.keyboard.press("Control+y")
    press("Process Properties")
    press("Alerts")
    press("Add expression")
    press("Done")
    with g.expect_response(lambda r: path in r.url and r.request.method=="PUT") as saved:
        g.locator(".toolbar").get_by_role("button", name="Save & Publish").click()
    assert saved.value.ok, saved.value.text()
    g.reload()
    timer()
    expect(g.get_by_label("Wed", exact=True)).to_be_checked()
    expect(g.get_by_label("Time zone", exact=True)).to_have_value("Europe/Paris")
    expect(g.get_by_label("Business calendar")).to_have_value("Default")
    press("Cancel")
    obj = api(g, "GET", path)
    m = obj["model"]
    assert m["alerts"][0]["kind"] == "expression"
    m["nodes"][0].update(schedule=None, to=[dict(to=2)])
    m["nodes"].append(dict(id=2, kind="core.4", name="Check", x=300, y=200,
                           rules=[dict(expr="pv!amount > 0", to=1)], to=[dict(to=1)]))
    m["pvs"] = [dict(name="amount", type="Integer", value=0), dict(name="reviewers", type="Group")]
    api(g, "PUT", path, dict(version=obj["version"], model=m))
    pid = api(g, "POST", path + "/start", dict(inputs={}))["id"]
    button = g.get_by_role("row").filter(has_text=tag).get_by_role("button", name="Repair")
    g.goto(url + "/suite/admin/processes")
    button.click()
    g.get_by_label("reviewers (Group)").fill(json.dumps(group))
    g.get_by_label("amount (Integer)").fill("22")
    g.get_by_role("dialog").get_by_role("button", name="Cancel").click()
    g.goto(url + "/suite/design/monitor")
    press("Process Activity")
    button.click()
    expect(g.get_by_label("amount (Integer)")).to_have_value("0")
    expect(g.get_by_label("reviewers (Group)")).to_have_value("null")
    g.get_by_label("reviewers (Group)").fill(json.dumps(group))
    g.get_by_label("amount (Integer)").fill("7")
    g.get_by_label("Action", exact=True).select_option("resume")
    with g.expect_response(lambda r: f"/processes/{pid}/repair" in r.url and r.request.method=="POST") as result:
        press("Apply")
    assert result.value.ok, result.value.text()
    expect(button).to_have_count(0)
    run = api(g, "GET", f"studio/process/{pid}")
    assert run["status"] == "completed" and run["variables"]["amount"] == 7, run
    assert run["variables"]["reviewers"] == {"$obj":"group","id":group}, run


def insights(g, url, viewer):
    import csv
    tag, create, _ = application(g)
    model = create("processModel")
    path = "studio/objects/" + model
    obj = api(g, "GET", path)
    graph = obj["model"]
    graph["nodes"][0].update(to=[dict(to=2)])
    graph["nodes"].append(dict(id=2, kind="core.4", name="Check route", x=300, y=200,
                               rules=[dict(expr="true()", to=1)], to=[dict(to=1)]))
    api(g, "PUT", path, dict(version=obj["version"], model=graph))
    pid = api(g, "POST", path + "/start", dict(inputs={}))["id"]
    version = api(g, "GET", path)["version"]
    graph["nodes"][-1]["name"] = "Later route"
    api(g, "PUT", path, dict(version=version, model=graph))
    g.goto(url + "/suite/design/monitor")
    def press(name):
        g.get_by_role("button", name=name, exact=True).click()
    press(defaults(g, url)["processhq"])
    g.get_by_label("Application", exact=True).select_option(label=tag)
    choices = g.get_by_label("Process models", exact=True)
    expect(choices.locator("option")).to_have_count(1)
    choices.select_option(value=model)
    press("Analyze")
    expect(g.get_by_title("Started · show processes", exact=True)).to_have_text("1")
    expect(g.get_by_text("What’s slowing this down?")).to_have_count(0)
    g.locator(".volume-chart button.started").click()
    expect(g.get_by_role("dialog")).to_contain_text("#" + str(pid))
    press("Close")
    route = g.get_by_role("row").filter(has_text="Check route →")
    expect(route).to_contain_text(f"v{version}")
    expect(g.get_by_text("Later route", exact=False)).to_have_count(0)
    route.get_by_role("button").click()
    expect(g.get_by_role("dialog")).to_contain_text("#" + str(pid))
    press("Close")
    with g.expect_download() as download:
        press("Download CSV")
    with download.value.path().open(newline="") as f:
        rows = list(csv.DictReader(f))
    assert any(r["Section"]=="Gateway paths" and r["Value"]=="1" and tag in r["Model"]
               and r["Model"].endswith(f" v{version}") and "Check route →" in r["Item"] for r in rows)
    g.get_by_label("From (UTC)").fill("2001-01-01")
    expect(g.get_by_text("Download CSV")).to_have_count(0)
    g.get_by_label("Through (UTC)").fill("2001-01-01")
    press("Analyze")
    expect(g.get_by_text("Download CSV")).to_be_visible()
    expect(g.get_by_text("Check route", exact=False)).to_have_count(0)

    # A leap year with a one-day second page. No prefetch and no combined CSV.
    requests = []
    def record(request):
        if request.url.endswith("/studio/insights"):
            data = request.post_data_json
            requests.append((data["from"],data["to"],data["models"]))
    g.on("request",record)
    g.get_by_label("From (UTC)").fill("2000-01-01")
    g.get_by_label("Through (UTC)").fill("2000-04-02")
    press("Analyze")
    nav = g.get_by_role("navigation",name="Report dates")
    expect(nav).to_contain_text("Page 1 of 2 · 2000-01-01 through 2000-04-01 UTC")
    expect(nav.get_by_text("Previous dates")).to_be_disabled()
    press("Next dates")
    expect(nav).to_contain_text("Page 2 of 2 · 2000-04-02 through 2000-04-02 UTC")
    expect(nav.get_by_text("Next dates")).to_be_disabled()
    with g.expect_download() as download:
        press("Download CSV")
    with download.value.path().open(newline="") as f:
        assert {(r["From UTC"],r["Through UTC"]) for r in csv.DictReader(f)} == {("2000-04-02","2000-04-02")}
    press("Previous dates")
    expect(nav).to_contain_text("Page 1 of 2")
    g.remove_listener("request",record)
    first = ("2000-01-01","2000-04-01",[model])
    assert requests == [first,("2000-04-02","2000-04-02",[model]),first]
    g.get_by_label("Through (UTC)").fill("2000-01-01")
    expect(nav).to_have_count(0)

    # Hold page two of a leap year. Cancel must not publish page one or fetch page three.
    pending = []
    def hold(route):
        pending.append(route)
        if len(pending) == 1:
            route.continue_()
    endpoint = "**/suite/api/studio/insights"
    g.route(endpoint, hold)
    year = g.get_by_label("Calendar year (UTC)")
    year.fill("2000")
    press("Analyze year")
    expect(g.get_by_text("Reading page 2 of 4", exact=False)).to_be_visible()
    press("Cancel")
    expect(g.get_by_text("Analysis canceled.")).to_be_visible()
    expect(g.get_by_text("Download CSV")).to_have_count(0)
    pending[1].abort()
    g.unroute(endpoint, hold)
    assert len(pending) == 2
    expect(g.get_by_role("button", name="Analyze year", exact=True)).to_be_focused()
    def reject(route):
        if route.request.post_data_json["from"] == "2000-04-02":
            route.fulfill(status=400, json={"error":"Choose a narrower range"})
        else:
            route.continue_()
    g.route(endpoint, reject)
    press("Analyze year")
    expect(g.get_by_role("alert")).to_contain_text("Choose a narrower range")
    expect(g.get_by_role("alert")).to_contain_text("2000-04-02")
    expect(g.get_by_text("Download CSV")).to_have_count(0)
    g.unroute(endpoint, reject)

    # Include this real process, and the January following its start year.
    current = g.evaluate("new Date().getUTCFullYear()")
    year.fill(str(current))
    press("Analyze year")
    expect(g.get_by_text("Monthly counts")).to_be_visible()
    expect(g.locator(".volume-chart > div")).to_have_count(12)
    expect(route.get_by_role("cell").last).to_have_text("1")
    press("View by page")
    expect(nav).to_contain_text("Page 1 of 4")
    g.get_by_label("From (UTC)").fill(f"{current-1}-12-01")
    g.get_by_label("Through (UTC)").fill(f"{current+1}-01-31")
    press("Analyze")
    press("Combine dates")
    expect(g.locator(".volume-chart > div")).to_have_count(14)
    expect(g.locator(".insights button.linkish")).to_have_count(0)
    with g.expect_download() as download:
        press("Download CSV")
    with download.value.path().open(newline="") as f:
        combined = list(csv.DictReader(f))
    assert {(r["From UTC"],r["Through UTC"]) for r in combined} == {(f"{current-1}-12-01",f"{current+1}-01-31")}
    assert [r["Value"] for r in combined if r["Section"] == "Total"] == ["1", "1"]
    assert sum(int(r["Value"]) for r in combined if r["Section"] == "Volume" and r["Measure"] == "started") == 1
    assert any(r["Section"] == "Gateway paths" and r["Value"] == "1" and "Check route →" in r["Item"] for r in combined)

    # A model Viewer can analyze the same traversal but cannot open the admin's run.
    api(g, "PUT", path, dict(version=api(g, "GET", path)["version"], roles={"VIEWER":{"users":["dee"]}}))
    viewer.goto(url + "/suite/design/insights")
    expect(viewer.get_by_text("Download CSV", exact=True)).to_be_visible()
    viewer.get_by_label("Process models", exact=True).select_option(value=model)
    viewer.get_by_role("button", name="Analyze", exact=True).click()
    row = viewer.get_by_role("row").filter(has_text="Check route →")
    expect(row.get_by_role("cell").last).to_have_text("1")
    expect(row.get_by_role("button")).to_have_count(0)
    expect(viewer.locator(".insights button.linkish, .volume-chart button")).to_have_count(0)
    expect(viewer.locator(".volume-chart span.started[title$='1 started']")).to_have_count(1)
    with viewer.expect_download() as download:
        viewer.get_by_role("button", name="Download CSV").click()
    with download.value.path().open(newline="") as f:
        rows = list(csv.DictReader(f))
    assert any(r["Section"]=="Total" and r["Measure"]=="started" and r["Value"]=="1" for r in rows)
    assert any(r["Section"]=="Gateway paths" and r["Value"]=="1" for r in rows)
    viewer.close()


def timing_history(g, url):
    import csv
    tag, create, _ = application(g)
    model = create("processModel")
    path = "studio/objects/" + model
    obj = api(g, "GET", path)
    graph = obj["model"]
    # Start + 249 pairs + End fills the history. One more script forces rollover.
    graph["pvs"] = [dict(name="counter", type="Integer", value=0)]
    graph["nodes"][0].update(to=[dict(to=2)])
    graph["nodes"].extend([
        dict(id=2, kind="internal.16", name="Count", x=200, y=200,
             outputs=[dict(target="counter", expr="pv!counter+1")], to=[dict(to=3)]),
        dict(id=3, kind="core.4", name="Loop", x=400, y=200, rules=[dict(expr="pv!counter<249", to=2)],
             defaultTo=1, to=[dict(to=2), dict(to=1)])])
    def run():
        api(g, "PUT", path, dict(version=api(g, "GET", path)["version"], model=graph))
        api(g, "POST", path + "/start", dict(inputs={}))
        g.goto(url + "/suite/design/insights")
        g.get_by_label("Process models", exact=True).select_option(value=model)
        g.get_by_role("button", name="Analyze", exact=True).click()
        expect(g.get_by_text("Download CSV", exact=True)).to_be_visible()
    run()
    warning = g.get_by_text("Timing history rolled over", exact=False)
    expect(warning).to_have_count(0)
    graph["nodes"][0].update(to=[dict(to=4)])
    graph["nodes"].append(dict(id=4, kind="internal.16", name="Extra", x=100, y=200, to=[dict(to=2)]))
    run()
    expect(warning).to_contain_text("1 process. Only the latest 500")
    with g.expect_download() as download:
        g.get_by_role("button", name="Download CSV").click()
    with download.value.path().open(newline="") as f:
        rows = list(csv.DictReader(f))
    assert any(r["Measure"]=="Processes with older timings discarded" and r["Value"]=="1" for r in rows)
    for measure, count in [("Visits",1001), ("Timed",1000)]:
        assert sum(int(r["Value"]) for r in rows if r["Measure"]==measure) == count


def form_controls(g):
    size = g.viewport_size
    g.set_viewport_size({"width": 360, "height": 680})
    try:
        ui = preview(g, """a!localVariables(local!rows:{a!map(n:1,t:"Ash"),a!map(n:2,t:"Elm")},
          local!email,local!phone,local!date,{
          a!textField(label:"Email address",value:local!email,saveInto:local!email),
          a!textField(label:"Contact",inputPurpose:"PHONE_NUMBER",value:local!phone,saveInto:local!phone),
          a!dateField(label:"Due",value:local!date,saveInto:local!date,required:true),
          a!gridLayout(headerCells:a!gridLayoutHeaderCell(label:"Tree"),allowRowReordering:true,
            rowOrderData:local!rows,rowOrderField:"n",rows:a!forEach(local!rows,
              a!gridRowLayout(id:fv!item.n,contents:a!textField(value:fv!item.t,saveInto:fv!item.t)))),
          a!columnChartField(label:"Area",allowImageDownload:true,stacking:"PERCENT_TO_TOTAL",
            series:{a!chartSeries(label:"East",data:{1}),a!chartSeries(label:"West",data:{3})}),
          a!buttonWidget(label:"Review",validate:true)})""")
        expect(ui.get_by_label("Email address")).to_have_attribute("inputmode", "email")
        expect(ui.get_by_label("Contact")).to_have_attribute("inputmode", "tel")
        ui.get_by_role("button", name="Review").press("Enter")
        expect(ui.get_by_role("alert")).to_be_visible()
        expect(ui.get_by_label("Due")).to_be_focused()
        ui.get_by_role("button", name="Move row 1 down").press("ArrowDown")
        expect(ui.locator(".edit input").first).to_have_value("Elm")
        expect(ui.get_by_role("button", name="Move row 2 up")).to_be_focused()
        g.keyboard.press("ArrowDown")
        expect(ui.locator(".edit input").last).to_have_value("Ash")
        # The order changes immediately, but the drop target stays inert until the save returns.
        expect(ui.locator(".edit tbody td[inert]")).to_have_count(0)
        ui.locator(".row-handle").last.drag_to(ui.locator(".edit tbody tr").first)
        expect(ui.locator(".edit input").first).to_have_value("Ash")
        east = ui.get_by_role("button", name="East")
        east.press("Space")
        expect(east).to_be_focused()
        expect(east).to_have_attribute("aria-pressed", "false")
        expect(ui.locator("svg.column rect")).to_have_count(1)
        expect(ui.locator("svg.column")).to_have_attribute("aria-label", "West: 1 100%")
        with g.expect_download() as saved:
            ui.get_by_role("button", name="Download PNG").press("Enter")
        assert saved.value.path().read_bytes()[:8] == b"\x89PNG\r\n\x1a\n"
        east.press("Enter")
        expect(ui.locator("svg.column rect")).to_have_count(2)
        assert g.evaluate("document.documentElement.scrollWidth <= innerWidth")
    finally:
        g.set_viewport_size(size)


def quick_presses(g):
    """Rows without a key go by position, so a second press must not reach the row that moved up."""
    ui = preview(g, """a!localVariables(local!rows:{"Ash","Elm","Oak","Yew"},{
      a!forEach(local!rows,a!linkField(links:a!dynamicLink(label:"Remove " & fv!item,saveInto:a!save(local!rows,remove(local!rows,fv!index))))),
      a!textField(label:"Left",readOnly:true,value:joinarray(local!rows,","))})""")
    left = lambda now: expect(ui.get_by_text(now, exact=True)).to_be_visible()
    ui.get_by_text("Remove Elm").evaluate("e => { e.click(); e.click(); }")
    left("Ash,Oak,Yew")
    ui.get_by_text("Remove Yew").click()
    left("Ash,Oak")
    ui = preview(g, """a!localVariables(local!rows:{a!map(n:1,t:"Ash"),a!map(n:2,t:"Elm"),a!map(n:3,t:"Oak")},{
      a!gridLayout(label:"Trees",allowRowReordering:true,rowOrderData:local!rows,rowOrderField:"n",headerCells:a!gridLayoutHeaderCell(label:"Tree"),
        rows:a!forEach(local!rows,a!gridRowLayout(contents:a!textField(value:fv!item.t,saveInto:fv!item.t)))),
      a!textField(label:"Saved",readOnly:true,value:joinarray(a!forEach(local!rows,fv!item.n & fv!item.t)," "))})""")
    saved = lambda now: expect(ui.get_by_text(now, exact=True)).to_be_visible()
    ui.get_by_role("button", name="Move row 3 up").press("ArrowUp")
    expect(ui.get_by_role("button", name="Move row 2 up")).to_be_focused()
    g.keyboard.press("ArrowUp")
    saved("1Oak 2Ash 3Elm")
    expect(ui.locator(".edit input").first).to_have_value("Oak")
    expect(ui.get_by_role("button", name="Move row 1 down")).to_be_focused()
    # Answers can be slow. Until the new order is drawn, nothing in the rows may act for the row that was there before
    g.evaluate("""() => { const real = window.fetch; window.real = real; window.fetch = async (...a) => {
        if (String(a[0]).endsWith('/event')) await new Promise(ok => setTimeout(ok, 500)); return real(...a); }; }""")
    try:
        ui.get_by_role("button", name="Move row 1 down").click()
        assert ui.locator(".edit tbody td[inert]").count() == 3
        expect(ui.locator(".edit tbody td[inert]")).to_have_count(0)
        ui.locator(".edit input").first.fill("Birch")
        ui.locator(".edit input").first.press("Tab")
        saved("1Birch 2Oak 3Elm")
    finally:
        g.evaluate("window.fetch = window.real")


def typed_entries(g):
    ui = preview(g, """a!localVariables(local!day,local!at,local!cost,local!n,{
        a!dateField(label:"Day",value:local!day,saveInto:local!day),
        a!dateTimeField(label:"Meeting",value:local!at,saveInto:local!at),
        a!floatingPointField(label:"Price",value:local!cost,saveInto:local!cost),
        a!integerField(label:"Count",value:local!n,saveInto:local!n),
        a!buttonWidget(label:"Other",validationGroup:"other",saveInto:a!save(local!n,7)),
        a!buttonWidget(label:"Review",validate:true)})""")
    def enter(label, value):
        x = ui.get_by_label(label, exact=True)
        x.fill(value)
        x.press("Tab")
    day = ui.get_by_label("Day", exact=True)
    def impossible():
        day.focus()
        for keys in ("02", "31", "2028"): g.keyboard.type(keys)
        ui.get_by_label("Count").focus()
        expect(day).to_have_attribute("aria-invalid", "true")
        expect(ui.get_by_text("This date doesn’t exist", exact=False)).to_be_visible()
    impossible()
    with g.expect_response(lambda r: r.url.endswith("/event")):
        enter("Count", " 1 234 ")
    expect(ui.get_by_label("Count")).to_have_value("1234")
    ui.get_by_role("button", name="Other").press("Enter")
    expect(ui.get_by_label("Count")).to_have_value("7")
    expect(day).to_have_attribute("aria-invalid", "true")
    ui.get_by_role("button", name="Review").press("Enter")
    expect(day).to_be_focused()
    enter("Day", "2028-02-29")
    enter("Meeting", "2028-02-29T23:59")
    expect(ui.get_by_role("alert")).to_have_count(0)
    locale = g.evaluate("async () => (await import('/suite/static/core.js')).session.user.locale")
    def language(value):
        g.evaluate("async value => { (await import('/suite/static/core.js')).session.user.locale = value; }", value)
    try:
        language("de_DE")
        with g.expect_response(lambda r: r.url.endswith("/event") and r.request.post_data_json.get("value") == "1234.56") as saved:
            enter("Price", " 1.234,56 ")
        assert saved.value.ok
        expect(ui.get_by_label("Price")).to_have_value("1234,56")
    finally:
        language(locale)


def stale_screen(g):
    ui = preview(g, 'a!localVariables(local!note,a!textField(label:"Note",value:local!note,saveInto:local!note))')
    # A second editor advances the very same revision first.
    def advance(route):
        body = route.request.post_data_json
        body["value"] = "first editor"
        body["key"] += "other"
        assert route.fetch(post_data=body).ok
        route.continue_()
    g.route("**/suite/api/event", advance, times=1)
    note = ui.get_by_label("Note")
    note.fill("second editor")
    note.press("Tab")
    expect(ui.get_by_role("alert")).to_contain_text("Copy any unsaved")
    expect(note).to_have_value("second editor")


def concurrent_editors(g, url):
    tag, create, _ = application(g)
    model = create("processModel")
    path = "studio/objects/" + model
    obj = api(g, "GET", path)
    graph = obj["model"]
    graph["nodes"][0].update(to=[dict(to=2)])
    graph["nodes"].append(dict(id=2, kind="internal.17", name=tag, x=240, y=150,
        form=dict(expression='a!formLayout(label:"Process priority " & pp!priority,buttons:a!buttonLayout(primaryButtons:a!buttonWidget(label:"Done",submit:true)))', interface=None, inputs=[]),
        assignees=[dict(kind="expression", value="pp!initiator")], to=[dict(to=1)]))
    api(g, "PUT", path, dict(version=obj["version"], model=graph))

    def priority(page, value, action="Done"):
        page.get_by_role("button", name="Process Properties", exact=True).press("Enter")
        d = page.get_by_role("dialog")
        control = d.get_by_label("Process priority", exact=True)
        expect(control).to_have_value("1")
        control.select_option(value)
        d.get_by_role("button", name=action, exact=True).press("Enter")

    # Keep the expected 409 responses on the second page.
    other = g.context.new_page()
    errors = []
    other.on("pageerror", lambda e: errors.append(str(e)))
    try:
        for page in (g, other):
            page.goto(url + "/suite/design/object/" + model)
        priority(g, "2", "Cancel")
        priority(g, "0")
        g.locator(".modeler").press("Control+z")
        priority(g, "2", "Cancel")
        g.locator(".modeler").press("Control+Shift+z")
        priority(other, "2")
        for page, status in ((g, 200), (other, 409)):
            with page.expect_response(lambda r: path in r.url and r.request.method == "PUT") as result:
                page.locator(".toolbar").get_by_role("button", name="Save & Publish").press("Enter")
            assert result.value.status == status, result.value.text()
        expect(other.get_by_role("dialog")).to_contain_text("Copy")
        assert api(g, "GET", path)["model"]["priority"] == 0
        other.get_by_role("button", name="Keep editing").click()
        pid = api(g, "POST", path + "/start", dict(inputs={}))["id"]
        task = next(x["id"] for x in api(g, "GET", "tasks") if x["name"] == tag)
        for page in (g, other):
            page.goto(url + "/suite/tasks/" + str(task))
            expect(page.get_by_text("Process priority High", exact=True)).to_be_visible()
            expect(page.get_by_role("button", name="Done", exact=True)).to_be_visible()
        g.get_by_role("button", name="Done", exact=True).press("Enter")
        expect(g).to_have_url(url + "/suite/")
        other.get_by_role("button", name="Done", exact=True).press("Enter")
        expect(other.locator(".screen [role=alert]")).to_contain_text("return Home")
        assert api(g, "GET", f"studio/process/{pid}")["status"] == "completed"
        stale_screen(other)
        assert not errors, errors
    finally:
        other.close()


def daily_pages(g, url):
    # Synthetic responses keep the layout test independent of installed apps.
    page = g.context.new_page()
    page.set_viewport_size({"width": 360, "height": 720})
    long = "Long" * 34
    at = "2026-01-01T00:00:00Z"
    errors = []
    page.on("pageerror", lambda e: errors.append(str(e)))
    def fits():
        assert page.evaluate("document.documentElement.scrollWidth <= innerWidth"), page.url
    def home(route):
        # Searching and paging happen on the server
        asked = parse_qs(urlsplit(route.request.url).query)
        q, start = asked.get("q", [""])[0], int(asked.get("offset", ["0"])[0])
        tasks = [dict(id=i, name=long + str(i), process="Review", at=at, priority=1) for i in range(300) if q in long + str(i)]
        route.fulfill(json=dict(tasks=tasks[start:start + 50], moreTasks=len(tasks) > start + 50, sites=[], reports=[], mentions=[]))
    def news(route):
        items = [dict(id=1, message=long, author=long, feed=long, at=at, tags=[], comments=[])]
        route.fulfill(json=dict(feeds=[dict(uuid="one", name=long), dict(uuid="two", name="Other")], entries=items))
    def record(route):
        views = [dict(name=long, url="first"), dict(name="Details", url="details")]
        route.fulfill(json=dict(screen="test", title=long, record=dict(type="trial", views=views, actions=[]), ui=[]))
    try:
        page.route(re.compile(r"/suite/api/home(\?|$)"), home)
        page.route("**/suite/api/news?*", news)
        page.route("**/suite/api/news", news)
        page.route("**/suite/api/screen", record)
        page.goto(url + "/suite/")
        search = page.get_by_role("searchbox", name="Task, process or ID")
        expect(page.get_by_text("1–50", exact=True)).to_be_visible()
        fits()
        page.get_by_role("button", name="Older", exact=True).click()
        expect(page.get_by_text("51–100", exact=True)).to_be_visible()
        search.fill("missing"); search.press("Enter")
        expect(page.get_by_text("No matching tasks on this page.", exact=True)).to_be_visible()
        search.fill("299"); search.press("Enter")
        expect(page.get_by_role("link", name=long + "299")).to_be_visible()
        fits()
        page.goto(url + "/suite/news")
        feed = page.get_by_label("Feed", exact=True)
        feed.select_option("one")
        note = page.get_by_label("New post")
        note.fill("For the first feed")
        feed.select_option("two")
        expect(note).to_have_value("")
        feed.select_option("one")
        expect(note).to_have_value("For the first feed")
        expect(page.locator(".entry")).to_be_visible()
        fits()
        page.goto(url + "/suite/records/trial/1")
        page.get_by_role("tab", name=long).press("End")
        expect(page.get_by_role("tab", name="Details")).to_be_focused()
        fits()
        assert not errors, errors
    finally:
        page.close()
