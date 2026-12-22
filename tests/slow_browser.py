"""Inject uncertain replies at the screen transport and Workbench HTTP boundary."""
from playwright.sync_api import expect
from large_workbench import model


def slow_browser(g, url):
    g.evaluate("""async () => {
      const {runScreen} = await import('/suite/static/render.js');
      const host = document.createElement('main');
      document.body.replaceChildren(host);
      const ui = [
        {'#t':'textField', '#id':'name', label:'Name'},
        {'#t':'gridField', '#id':'rows', columns:[{label:'Item'}], batch:1, totalCount:3, rows:{cells:[['One']]}},
        {'#t':'fileUploadField', '#id':'upload', label:'File'},
        {'#t':'buttonWidget', '#id':'submit', label:'Finish', submit:true}
      ];
      window.calls = [];
      let revision = 0;
      const replies = new Map();
      window.form = runScreen(host, {ui, screen:'slow', revision}, {
        go:{portalPage:true, upload:() => new Promise((ok, fail) => {
          window.finishUpload = () => ok([{id:7}]);
          window.dropUpload = () => fail(new TypeError('Upload interrupted'));
        })},
        event:async b => {
          calls.push({...b});
          if (replies.has(b.key)) return replies.get(b.key);
          if (b.id === 'name') ui[0].value = b.value;
          if (b.grid) ui[1].startIndex = b.grid.start;
          if (b.id === 'upload') ui[2].value = b.value.map(id => ({id}));
          const reply = {ui:structuredClone(ui), revision:++revision};
          replies.set(b.key, reply);
          if (calls.length === 1 || b.grid) throw new TypeError('Lost answer after commit');
          return reply;
        }
      });
    }""")
    name = g.get_by_label("Name", exact=True)
    name.fill("Ada")
    name.press("Tab")
    name.fill("Ada B")
    expect(g.locator(".screen.busy")).to_have_count(0)
    g.evaluate("form.redraw()")
    expect(name).to_have_value("Ada B")
    expect(name).to_be_focused()
    assert g.evaluate("calls[0].key === calls[1].key && calls[0].revision === calls[1].revision")
    name.press("Tab")
    expect(g.locator(".screen.busy")).to_have_count(0)
    assert g.evaluate("calls.filter(x => x.value === 'Ada B').length") == 1
    g.get_by_label("Next page").evaluate("b => {b.click(); b.click()}")
    expect(g.locator(".screen.busy")).to_have_count(0)
    pages = g.evaluate("calls.filter(x => x.grid)")
    assert len(pages) == 2 and pages[0] == pages[1] and pages[0]["grid"]["start"] == 2
    expect(g.locator(".pager")).to_contain_text("2–2 of 3")
    file = g.locator("input[type=file]")
    data = dict(name="note.pdf", mimeType="application/pdf", buffer=b"demo")
    file.set_input_files(data)
    g.evaluate("form.redraw()")
    expect(file).to_be_disabled()
    g.get_by_text("Finish", exact=True).click()
    assert g.evaluate("!calls.some(x => x.submit)")
    g.evaluate("finishUpload()")
    expect(g.get_by_text("Uploaded file", exact=True)).to_be_visible()
    assert g.evaluate("calls.filter(x => x.id === 'upload').length") == 1
    file.set_input_files(data)
    g.evaluate("dropUpload()")
    expect(g.get_by_text("Upload interrupted", exact=False)).to_be_visible()
    expect(file).to_be_enabled()
    expect(g.get_by_text("Uploaded file", exact=True)).to_be_visible()
    g.evaluate("form.stop()")
    timing(g, url)


def timing(g, url):
    current = model(2)
    g.route("**/studio/objects/bench", lambda r: r.fulfill(json=current) if r.request.method == "GET" else r.abort())
    g.goto(url + "/suite/design/object/bench")
    node = g.locator(".modeler .node").first
    node.press("Enter")
    d = g.locator("dialog[open]")
    d.get_by_text("Assignment", exact=True).click()
    d.get_by_label("Priority").select_option("0")
    d.get_by_text("Data", exact=True).click()
    d.get_by_label("Work out the starting values").check()
    d.get_by_text("Start and repeat", exact=True).click()
    d.get_by_label("Start this step").select_option("at")
    date = d.get_by_label("Date and time to start", exact=True)
    date.fill("")
    d.get_by_text("General", exact=True).click()
    d.get_by_text("Start and repeat", exact=True).click()
    expect(date).to_be_visible()
    d.get_by_text("Done", exact=True).click()
    expect(d.get_by_text("Enter the date to wait for")).to_be_visible()
    d.get_by_label("Start this step").select_option("after")
    d.get_by_label("Wait: how many").fill("2")
    d.get_by_label("Run this step").select_option("4")
    d.get_by_label("How many times", exact=True).fill("3")
    d.get_by_label("Move on").select_option("count")
    d.get_by_label("Run one instance").check()
    expect(d.get_by_label("Move on")).to_have_count(0)
    d.get_by_label("Run one instance").uncheck()
    d.get_by_label("How many have to be done", exact=True).fill("4")
    d.get_by_label("If the flow comes back").select_option("keep")
    done = d.get_by_text("Done", exact=True)
    done.click()
    expect(g.get_by_text("must be a whole number", exact=False)).to_be_visible()
    d.get_by_label("How many have to be done", exact=True).fill("2")
    done.click()
    expect(node).to_have_accessible_name("User input task: Review 1, Delayed start, Repeats")

    # Cancelling another visit must leave both markers and the saved values intact.
    node.press("Enter")
    d.get_by_text("Start and repeat", exact=True).click()
    d.get_by_label("Start this step").select_option("")
    d.get_by_text("Cancel", exact=True).click()
    expect(node).to_have_accessible_name("User input task: Review 1, Delayed start, Repeats")

    # Delay a draft, press Save Draft again, then move a step before the reply.
    pending = []
    g.route("**/studio/objects/bench/draft", lambda route: pending.append(route))

    def draft():
        g.get_by_text("File", exact=True).first.click()
        g.get_by_text("Save Draft", exact=True).click()

    with g.expect_request("**/studio/objects/bench/draft"):
        draft()
    draft()
    node.press("ArrowRight")
    assert len(pending) == 1
    saved = pending[0].request.post_data_json["model"]["nodes"][0]
    assert saved["priority"] == 0 and saved["refresh"] and saved["reentry"] == "keep"
    assert saved["timers"][0]["amounts"] == [["hours", "2"]]
    assert saved["multi"]["after"] == "count" and saved["multi"]["count"] == "2"
    current["draft"] = dict(at="2026-01-01T00:00:00Z")
    pending[0].fulfill(json=current["draft"])
    expect(g.get_by_text("Draft saved, but newer edits are still unsaved")).to_be_visible()
    expect(g.locator(".dirty")).to_have_text("Unsaved changes")
    with g.expect_request("**/studio/objects/bench/draft"):
        draft()
    expect(g.locator(".dirty")).to_have_text("Unsaved changes")
    assert len(pending) == 2
    assert pending[1].request.post_data_json["model"]["nodes"][0]["x"] == saved["x"] + 10
    pending[1].abort()
    expect(g.get_by_text("Papillon isn’t answering", exact=False)).to_be_visible()
    expect(g.locator(".dirty")).to_have_text("Unsaved changes")
