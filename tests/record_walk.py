"""Exercise edits, replies and personal filters on a made-up record."""
import random
import re
from playwright.sync_api import expect


def make_record(home, tag):
    return home.evaluate("""async tag => {
      const {api} = await import('/suite/static/core.js');
      const name = 'Log ' + tag, ref = 'recordType!' + name;
      const {uuid} = await api('POST', 'studio/objects', {
        kind:'recordType', name, table:'log_' + tag.toLowerCase(), fields:[
          {name:'id', type:'Integer', key:true}, {name:'title', type:'Text'},
          {name:'author', type:'Text'}, {name:'stamp', type:'DateTime'}
        ]});
      const path = 'studio/objects/' + uuid;
      for (const title of ['Mint', 'Rose']) await api('POST', path + '/preview', {
        action:'add', version:1, row:{title, author:'admin', stamp:'2025-02-01T12:00'}});
      const ui = `a!localVariables(
        local!pots:{a!map(title:"Blue"),a!map(title:"Red"),a!map(title:"Gold")}, {
        a!gridLayout(label:"Pots", allowRowReordering:true, rowOrderData:local!pots,
          headerCells:a!gridLayoutHeaderCell(label:"Color"),
          rows:a!forEach(local!pots,a!gridRowLayout(contents:
            a!textField(value:fv!item.title,saveInto:fv!item.title)))),
        a!eventHistoryListField(label:"Journal",eventData:a!eventData(
          recordType:'${ref}',timestamp:'${ref}.fields.stamp',user:'${ref}.fields.author',
          comment:'${ref}.fields.title',eventTypeName:"Planted",
          filters:a!queryFilter(field:'${ref}.fields.id',operator:"=",value:1)))})`;
      const {data} = await api('GET', path);
      await api('PUT', path, {version:1, lists:{
        views:[{name:'"Garden"', url:'garden', visible:'', ui}],
        filters:[{name:'Plant', label:'Plant', field:data.fields[1].uuid}]
      }});
      return uuid;
    }""", tag)


def record_walk(home, url, tag, seed=18096):
    rng = random.Random(seed)
    path = url + "/suite/records/" + make_record(home, tag)
    g = home.context.new_page()
    g.set_default_timeout(4000)
    errors, trace, replies = [], [], []
    g.on("pageerror", lambda e: errors.append(str(e)))
    # Escape asks before it throws away a typed reply or name
    g.on("dialog", lambda d: d.accept())
    button = lambda name: g.get_by_role("button", name=name, exact=True)
    press = g.keyboard.press
    cells = g.get_by_role("textbox", name="Color")
    messages = g.get_by_role("list", name="Replies").locator("p")
    initial = ["Blue", "Red", "Gold"]
    colors = initial.copy()

    def check():
        g.locator(".screen.busy").wait_for(state="hidden")
        expect(cells).to_have_count(3)
        shown = cells.evaluate_all("xs => xs.map(x => x.value)")
        assert shown == colors, (shown, colors)
        expect(messages).to_have_text(replies)
        assert not errors, errors

    try:
        g.goto(path + "/1/garden")
        check()
        actions = ["edit", "move", "reply", "cancel"] * 2 + ["paste"]
        rng.shuffle(actions)
        for action in actions:
            i = rng.randrange(3)
            trace.append((action, i))
            if action in ("edit", "paste"):
                cell = cells.nth(i)
                if action == "paste":
                    source = (i + 1) % 3
                    cells.nth(source).press("Control+a")
                    press("Control+c")
                    cell.press("End")
                    press("Control+v")
                    value = colors[i] + colors[source]
                    expect(cell).to_have_value(value)
                    press("Control+z")
                    expect(cell).to_have_value(colors[i])
                    press("Control+Shift+z")
                    expect(cell).to_have_value(value)
                else:
                    value = rng.choice(["Sky", "Sea", "Sand"]) + str(len(trace))
                    cell.fill(value)
                expect(cell).to_be_focused()
                press("Tab")
                colors[i] = value
                focus = f"Move row {i+2} up" if i < 2 else "Reply"
            elif action == "move":
                j = rng.choice([n for n in (i - 1, i + 1) if 0 <= n < 3])
                direction = "down" if j > i else "up"
                button(f"Move row {i+1} {direction}").press("Enter")
                colors.insert(j, colors.pop(i))
                after = ["down", direction, "up"][j]
                focus = f"Move row {j+1} {after}"
            else:
                button("Reply").press("Enter")
                draft = g.get_by_role("textbox", name="Reply")
                expect(draft).to_be_focused()
                dialog = g.get_by_role("dialog", name="Reply to comment")
                expect(draft).to_have_accessible_description("Mint")
                if action == "cancel":
                    draft.fill("   ")
                    button("Post reply").press("Enter")
                    expect(dialog.get_by_role("alert")).to_have_text("Enter a reply.")
                    expect(draft).to_be_focused()
                message = "Note " + str(len(trace))
                draft.fill(message)
                if action == "reply":
                    press("Tab")
                    press("Tab")
                    expect(button("Post reply")).to_be_focused()
                    press("Enter")
                    replies.append(message)
                else:
                    press("Escape")
                focus = "Reply"
            check()
            expect(button(focus)).to_be_focused()

        # Edits to locals last for this screen. Posted replies belong to the record.
        g.goto(path)
        plant = g.get_by_role("combobox", name="Plant")
        rows = g.locator(".screen tbody tr")
        saved = g.get_by_role("combobox", name="Saved filters")
        search = g.get_by_role("searchbox", name="Search", exact=True)
        panel = g.get_by_role("dialog", name="Manage filters")
        name = panel.get_by_label("Filter name")
        choices = ["Mint", "Rose"]
        rng.shuffle(choices)
        for title in choices:
            trace.append(("save", title))
            plant.focus()
            plant.select_option(label=title)
            expect(rows).to_have_text([re.compile(title)])
            expect(plant).to_be_focused()
            if title == choices[0]:
                search.fill(title[:2])
                press("Enter")
                g.locator(".screen.busy").wait_for(state="hidden")
                expect(search).to_be_focused()
            button("Manage filters").press("Enter")
            expect(name).to_be_focused()
            if title == choices[0]:
                button("Save filters").press("Enter")
                expect(name).to_be_focused()
                expect(name).to_have_accessible_description("Enter a name.")
            name.fill("Only " + title)
            press("Tab")
            expect(panel.get_by_role("checkbox", name="Set as default")).to_be_focused()
            if title == choices[0]:
                press("Space")
            press("Tab")
            press("Tab")
            expect(button("Save filters")).to_be_focused()
            press("Enter")
            expect(button("Manage filters")).to_be_focused()
            button("Clear filters").click()
            expect(rows).to_have_count(2)

        g.reload()
        expect(rows).to_have_text([re.compile(choices[0])])
        for title in reversed(choices):
            trace.append(("apply", title))
            saved.focus()
            saved.select_option(label="Only " + title)
            expect(rows).to_have_count(1)
            expect(rows).to_contain_text(title)
            expect(saved).to_be_focused()
            expect(search).to_have_value(title[:2] if title == choices[0] else "")
        button("Manage filters").press("Enter")
        panel.locator("summary").first.press("Enter")
        rename = panel.get_by_label("Rename Only " + choices[0])
        rename.fill("Only " + choices[1])
        press("Tab")
        press("Enter")
        expect(rename).to_be_focused()
        expect(rename).to_have_accessible_description("Enter a unique name.")
        press("Escape")
        expect(button("Manage filters")).to_be_focused()
        g.go_back()
        colors = initial
        check()
    except Exception as e:
        raise AssertionError((seed, trace, errors, str(e))) from e
    finally:
        g.close()
