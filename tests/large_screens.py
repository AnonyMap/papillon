"""Synthetic screens shared by the HTTP and Chromium checks."""
from statistics import median


def screens():
    field = 'a!textField(label:"Entry",value:local!x,saveInto:local!x)'
    cases = {
        "fields": field + ',a!forEach(enumerate(299),a!textField(label:"Field "&fv!index))',
        "edit": '''a!gridLayout(headerCells:{a!gridLayoutHeaderCell(label:"Name")},
            rows:a!forEach(enumerate(200),a!gridRowLayout(contents:
              a!textField(label:"Entry",value:local!x[fv!index],saveInto:local!x[fv!index]))))''',
        "grid": field + ''',a!gridField(label:"Links",pageSize:100,data:enumerate(100),columns:{
            a!gridColumn(label:"Link",value:a!linkField(links:a!safeLink(label:"Row "&fv!index,uri:"https://example.org"))),
            a!gridColumn(label:"Image",value:a!imageField(images:a!webImage(
              source:"data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///ywAAAAAAQABAAACAUwAOw==",altText:"Dot")))})''',
        "chart": field + ''',a!lineChartField(label:"Plot",categories:enumerate(5000),
            series:a!chartSeries(label:"Score",data:enumerate(5000)))''',
    }
    for name, body in cases.items():
        initial = 'repeat(200,"")' if name == "edit" else '""'
        yield name, 'a!localVariables(local!x:' + initial + ',{' + body + '})'


def large_screens(g, samples=3, baseline=False):
    """Use a signed-in designer page. Include style and layout, exclude paint."""
    from playwright.sync_api import expect
    for name, expression in screens():
        counts = g.evaluate("""async expression => {
          const {api} = await import('/suite/static/core.js');
          const {runScreen} = await import('/suite/static/render.js');
          window.live?.stop();
          const box = document.createElement('main');
          document.body.replaceChildren(box);
          const res = await api('POST', 'screen', {kind:'preview', expression});
          window.count = 0;
          window.live = runScreen(box, res, {
            go:{},
            event:async body => {
              const r = await api('POST','event',body);
              window.reply = performance.now();
              return r;
            },
            drawn(){ box.offsetHeight; window.done = performance.now(); window.count++; }
          });
          window.last = box.lastElementChild;
          return ['input','tbody tr','a','img','circle'].map(s => box.querySelectorAll(s).length);
        }""", expression)
        assert counts == {"fields":[300,0,0,0,0], "edit":[200,200,0,0,0],
                          "grid":[1,100,100,100,0], "chart":[1,5000,0,0,5000]}[name], counts
        times = []
        entry = g.locator("main input").first
        for i in range(samples + 1):
            entry.focus()
            g.evaluate("window.started = performance.now()")
            g.keyboard.type("abcdef")
            g.evaluate("() => { document.body.offsetHeight; window.save = performance.now(); document.activeElement.blur(); }")
            expect(g.locator("main.busy")).to_have_count(0)
            assert g.evaluate("count") == i + 2
            times.append(g.evaluate("[(save-started)/6,done-save,done-reply]"))
            expect(entry).to_have_value("abcdef" * (i + 1))
        print(name, "median ms/key, blur to layout, reply to layout", [round(median(v), 2) for v in zip(*times[1:])])
        kept = g.evaluate("last.isConnected")
        redraw = g.evaluate("""samples => {
          const ms = [];
          for (let i = 0; i <= samples; i++) {
            const start = performance.now();
            live.redraw();
            ms.push(done - start);
          }
          return ms.slice(1);
        }""", samples)
        print(name, "full redraw including layout (ms)", round(median(redraw), 2))
        if not baseline:
            assert kept, "unrelated content was rebuilt"
        g.evaluate("live.stop()")

    # A dependent label and a validation must still redraw. Hold the reply
    # while the user starts another entry, then verify both the draft and save.
    g.evaluate("""async () => {
      const {runScreen} = await import('/suite/static/render.js');
      const field = (id, value) => ({'#t':'textField', '#id':id, label:id, value});
      const ui = [field('Sender',''),field('Recipient',''),field('Copy','')];
      window.saves = [];
      window.live = runScreen(document.querySelector('main'), {screen:'reply',ui}, {
        event: async ({id,value}) => {
          saves.push([id,value]);
          if (id === 'Sender') await new Promise(ok => window.release = ok);
          const next = structuredClone(live.ui);
          next.find(x => x.label === id).value = value;
          if (id === 'Sender') next[2] = {...field('Copy',value),readOnly:true};
          return {ui:next, problems:value === 'Bea' ? [{id,message:'Check recipient'}] : undefined};
        }
      });
    }""")
    sender, recipient = g.get_by_label("Sender"), g.get_by_label("Recipient")
    sender.fill("Ada")
    sender.press("Tab")
    recipient.fill("Bea")
    g.evaluate("release()")
    expect(g.locator(".ro")).to_have_text("Ada")
    expect(recipient).to_have_value("Bea")
    expect(recipient).to_be_focused()
    recipient.press("Tab")
    expect(g.locator("main.busy")).to_have_count(0)
    expect(g.get_by_text("Check recipient")).to_be_visible()
    recipient.fill("Beatrice")
    recipient.press("Tab")
    expect(g.get_by_text("Check recipient")).to_have_count(0)
    assert g.evaluate("saves") == [["Sender", "Ada"], ["Recipient", "Bea"], ["Recipient", "Beatrice"]]
    g.evaluate("live.stop()")
