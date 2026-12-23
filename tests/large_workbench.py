"""Optional Chromium timings on an authenticated demo page. No objects are saved."""
from statistics import median


def model(size):
    nodes = [dict(id=i, name=f"Review {i}", kind="internal.17", x=100 + i % 15 * 120,
                  y=100 + i // 15 * 120, params=[], outputs=[], rules=[], timers=[], conditions=[],
                  exceptions=[], escalations=[], assignees=[], to=[dict(to=i+1)] if i < size else [])
             for i in range(1, size+1)]
    return dict(name="Reviews", kind="processModel", level="editor", uuid="bench", version=1,
                model=dict(nodes=nodes, lanes=[], pvs=[], processName="Reviews"))


def bench(g, action, samples=11):
    # Force layout before stopping the clock. Discard the first two samples.
    times = g.evaluate("""async samples => {
      const times = [];
      for(let i=0;i<samples+2;i++) {
        const start = performance.now();
        """ + action + """
        void document.body.offsetHeight;
        times.push(performance.now()-start);
      }
      return times.slice(2);
    }""", samples)
    return round(median(times), 2)


def measure(g, url):
    objects = [dict(name=f"Item {i:04}", uuid=str(i), description="", kind="rule") for i in range(2000)]
    g.route("**/studio/objects", lambda r: r.fulfill(json=objects))
    g.route("**/studio/objects/bench", lambda r: r.fulfill(json=model(150)) if r.request.method == "GET" else r.abort())

    g.goto(url + "/suite/design/objects")
    g.locator(".objects tbody input").first.wait_for()
    print("Select a row (ms)", bench(g, "document.querySelector('.objects tbody input').click();"))
    g.goto(url + "/suite/design/object/bench")
    g.locator(".modeler .node").first.wait_for()
    print("Select a step (ms)", bench(g, """
      document.querySelectorAll('.modeler .node')[i].dispatchEvent(new PointerEvent('pointerdown', {bubbles:true}));
      window.dispatchEvent(new PointerEvent('pointerup'));
    """))
    # Measure typing in the real editor with a fixed preview response.
    source = "{" + ",\n".join(['a!textField(label: "Item")'] * 3000) + "}"
    interface = dict(name="Items", kind="interface", level="editor", uuid="long", version=1,
                     data=dict(definition=source, params=[]))
    g.route("**/studio/objects/long", lambda r: r.fulfill(json=interface) if r.request.method == "GET" else r.abort())
    g.route("**/studio/objects/long/tests", lambda r: r.fulfill(json=dict(cases=[])))
    g.route("**/api/screen", lambda r: r.fulfill(json=dict(screen="preview", ui=[], revision=0)))
    g.goto(url + "/suite/design/object/long")
    g.get_by_role("button", name="Expression mode").click()
    g.get_by_label("Interface expression", exact=True).evaluate("ta => { ta.focus(); ta.setSelectionRange(40000,40000); }")
    print("Type in interface expression (ms)", bench(g, "document.execCommand('insertText', false, 'x');"))
    assert g.evaluate("document.activeElement.value.slice(40000,40013)") == "x"*13
    assert g.evaluate("""() => {
      const ta = document.activeElement;
      const correct = () => ta.previousElementSibling.textContent === ta.value + '\\n' &&
          ta.closest('.editor').querySelector('.gutter').childElementCount === ta.value.split('\\n').length;
      if (!correct()) return false;
      const original = ta.value;
      ta.setSelectionRange(0, 5);
      document.execCommand('insertText', false, '/*\\n');
      if (!correct() || !ta.previousElementSibling.querySelector('.hl-c')) return false;
      document.execCommand('undo');
      return correct() && ta.value === original;
    }""")


def large_editors(g, url):
    """Include layout, check edits independently of machine-dependent times."""
    from playwright.sync_api import expect
    groups = [dict(kind="group", name=f"Group {i}", uuid=str(i)) for i in range(20)]
    fields = [dict(name=f"f{i}", label=f"Field {i}", uuid=f"f{i}", key=i == 0, type="Text") for i in range(200)]
    columns = [f"""a!gridColumn(label:"Field {i}", sortField:'recordType!Bench.fields.f{i}',
                   value:fv!row['recordType!Bench.fields.f{i}'])""" for i in range(200)]
    record = dict(kind="recordType", name="Bench", uuid="wide", level="admin", version=1,
                  data=dict(fields=fields, relationships=[], actions=[], views=[], filters=[],
                            listExpr="a!gridField(columns:{" + ",".join(columns) + "})"))
    pages = [dict(name=f"Page {i}", url=f"p{i}", targetType="interface", icon="f015", target="form") for i in range(200)]
    site = dict(kind="site", name="Desk", uuid="desk", level="admin", version=1,
                data=dict(displayName="Desk", urlStub="desk", pages=pages, settings={}))
    g.route("**/studio/objects", lambda r: r.fulfill(json=[*groups, dict(kind="interface", name="Form", uuid="form")]))
    g.route("**/studio/objects/wide", lambda r: r.fulfill(json=record) if r.request.method == "GET" else r.abort())
    g.route("**/studio/objects/desk", lambda r: r.fulfill(json=site) if r.request.method == "GET" else r.abort())
    g.route("**/studio/objects/wide/uses", lambda r: r.fulfill(json=dict(usedBy=[])))
    g.route("**/studio/test", lambda r: r.fulfill(json=dict(value=0)))
    g.goto(url + "/suite/design/object/wide")
    g.locator('[data-n="Data Model"]').click()
    label = g.get_by_label("Display name", exact=True).nth(199)
    label.focus()
    typing = "document.execCommand('insertText', false, 'x');"
    print("Type in field label (ms)", bench(g, typing, 3))
    expect(label).to_have_value("Field 199xxxxx")
    print("Open list (ms)", bench(g, """document.querySelector('[data-n="List"]').click();""", 3))
    print("Move column (ms)", bench(g, """document.querySelector('[aria-label^="Move down Field"]').click();""", 3))
    expect(g.locator(".stage tbody tr").first).to_contain_text("Field 1")
    # Crossing a page boundary still moves exactly one column in the full list.
    g.get_by_role("button", name="Next", exact=True).click()
    g.get_by_role("button", name="Move up Field 50", exact=True).click()
    expect(g.locator(".stage tbody tr").first).to_contain_text("Field 49")
    g.get_by_role("button", name="Undo", exact=True).click()
    expect(g.locator(".stage tbody tr").first).to_contain_text("Field 50")
    print("Open security (ms)", bench(g, """document.querySelector('[data-n="Security"]').click();""", 3))
    who = g.locator('.list-table select')
    expect(who).to_have_count(50)
    print("Assign a group (ms)", bench(g, """const pick = document.querySelectorAll('.list-table select')[25];
        pick.selectedIndex = 1; pick.dispatchEvent(new Event('change'));""", 3))
    expect(g.locator(".list-table .chip")).to_have_count(5)
    search = g.locator('.list-table input[type=search]')
    search.fill("199xxxxx")
    expect(who).to_have_count(1)
    who.select_option("1")
    expect(who).to_be_focused()
    g.get_by_role("button", name="Undo", exact=True).click()
    expect(search).to_have_value("199xxxxx")
    expect(g.locator(".list-table .chip")).to_have_count(0)
    g.get_by_role("button", name="Redo", exact=True).click()
    expect(g.locator(".list-table .chip")).to_have_text("Group 1")
    search.fill("")
    expect(g.locator(".list-table .chip")).to_have_count(5)

    g.goto(url + "/suite/design/object/desk")
    name = g.get_by_label("Display Name", exact=True)
    name.focus()
    links = g.locator(".brand-box nav a")
    expect(links).to_have_count(200)
    last = links.last.element_handle()
    print("Type in site name (ms)", bench(g, typing, 3))
    expect(name).to_be_focused()
    expect(g.locator(".site-logo strong")).to_have_text("Deskxxxxx")
    assert last.evaluate("e => e.isConnected")
    print("Move a page (ms)", bench(g, """const rows = document.querySelectorAll('.card-row');
        const dataTransfer = new DataTransfer();
        for (const [i, type] of [[198,'dragstart'], [199,'drop']])
          rows[i].dispatchEvent(new DragEvent(type, {bubbles:true, dataTransfer}));""", 3))
    expect(links.last).to_have_text("Page 198")
    expect(g.locator(".card-row strong").last).to_have_text("Page 198")
    g.get_by_role("button", name="Actions for Page 198", exact=True).click()
    g.get_by_role("menuitem", name="Move up").click()
    expect(links.last).to_have_text("Page 199")
    g.get_by_role("button", name="Undo", exact=True).click()
    expect(links.last).to_have_text("Page 198")
    g.get_by_role("button", name="Undo", exact=True).click()
    expect(links.last).to_have_text("Page 199")
    expect(name).to_have_value("Deskxxxxx")


if __name__ == "__main__":
    import sys
    from playwright.sync_api import sync_playwright, expect
    url = sys.argv[1].rstrip("/")
    with sync_playwright() as p:
        browser = p.chromium.launch()
        page = browser.new_page()
        page.goto(url + "/suite/")
        page.get_by_label("Username").fill("admin")
        page.get_by_label("Password").fill("papillon-demo")
        page.get_by_role("button", name="Sign in").click()
        expect(page.get_by_role("heading", name="Home")).to_be_visible()
        measure(page, url)
        large_editors(page, url)
        browser.close()
