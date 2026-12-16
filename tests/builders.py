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
