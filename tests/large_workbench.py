"""Optional Chromium timings on an authenticated demo page. No objects are saved."""
from statistics import median


def model(size):
    nodes = [dict(id=i, name=f"Review {i}", kind="internal.17", x=100 + i % 15 * 120,
                  y=100 + i // 15 * 120, params=[], outputs=[], rules=[], timers=[], conditions=[],
                  exceptions=[], escalations=[], assignees=[], to=[dict(to=i+1)] if i < size else [])
             for i in range(1, size+1)]
    return dict(name="Reviews", kind="processModel", level="editor", uuid="bench", version=1,
                model=dict(nodes=nodes, lanes=[], pvs=[], processName="Reviews"))


def measure(g, url):
    objects = [dict(name=f"Item {i:04}", uuid=str(i), description="", kind="rule") for i in range(2000)]
    g.route("**/studio/objects", lambda r: r.fulfill(json=objects))
    g.route("**/studio/objects/bench", lambda r: r.fulfill(json=model(150)) if r.request.method == "GET" else r.abort())

    def bench(action):
        # Force layout before stopping the clock. Discard the first two samples.
        samples = g.evaluate("""async () => {
          const times = [];
          for(let i=0;i<13;i++) {
            const start = performance.now();
            """ + action + """
            void document.body.offsetHeight;
            times.push(performance.now()-start);
          }
          return times.slice(2);
        }""")
        return round(median(samples), 2)

    g.goto(url + "/suite/design/objects")
    g.locator(".objects tbody input").first.wait_for()
    print("Select a row (ms)", bench("document.querySelector('.objects tbody input').click();"))
    g.goto(url + "/suite/design/object/bench")
    g.locator(".modeler .node").first.wait_for()
    print("Select a step (ms)", bench("""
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
    print("Type in interface expression (ms)", bench("document.execCommand('insertText', false, 'x');"))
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
        browser.close()
