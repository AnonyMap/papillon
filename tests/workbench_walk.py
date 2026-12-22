"""A repeatable walk across five open Workbench tabs."""
import random
from playwright.sync_api import expect


def workbench_walk(home, url, tag, seed=18096):
    rng = random.Random(seed)
    objects = home.evaluate("""async tag => {
      const {api} = await import('/suite/static/core.js');
      const make = async (kind, options = {}) => (await api('POST', 'studio/objects',
        {kind, name:'Walk' + tag + '_' + kind, ...options})).uuid;
      return {
        rule: await make('rule', {expression:'"First"'}),
        form: await make('interface', {expression:'{a!textField(label:"Red"),a!textField(label:"Blue")}'}),
        record: await make('recordType', {table:'walk_' + tag.toLowerCase(),
          fields:[{name:'id', type:'Integer', key:true}, {name:'title', type:'Text'}]}),
        model: await make('processModel'),
        site: await make('site', {url:'walk-' + tag.toLowerCase()})
      };
    }""", tag)
    tabs, errors, trace, wanted = {}, [], [], {}
    address = "renamed-" + tag.lower()
    names = dict(site="Display Name", record="Plural name", rule="Expression")

    def read(kind):
        page = tabs[kind]
        if kind == "form":
            expect(page.locator(".canvas .field .lbl")).to_have_text(wanted[kind])
        elif kind == "model":
            expect(circle).to_have_attribute(axis, wanted[kind])
        else:
            expect(page.get_by_label(names[kind], exact=True)).to_have_value(wanted[kind])
            if kind == "site":
                expect(site_url).to_have_value(address)
        assert not errors, errors

    try:
        for kind, uid in objects.items():
            page = tabs[kind] = home.context.new_page()
            page.on("pageerror", lambda e: errors.append(str(e)))
            page.set_default_timeout(4000)
            page.goto(url + "/suite/design/object/" + uid)

        # Leave edits pending while working on other objects.
        for kind in rng.sample(list(tabs), len(tabs)):
            page = tabs[kind]
            page.bring_to_front()
            trace.append(("edit", kind))
            press = page.keyboard.press
            save = page.locator('.ed-head [title="Ctrl+S"]')
            expect(save).to_be_disabled()
            if kind == "form":
                labels = ["Red", "Blue"]
                source = rng.randrange(2)
                target = 1 - source
                fields = page.locator(".canvas .field")
                fields.nth(source).click()
                press("Control+c")
                fields.nth(target).click()
                press("Control+v")
                labels.insert(target + 1, labels[source])
                expect(fields.locator(".lbl")).to_have_text(labels)
                press("Alt+ArrowUp")
                press("Control+z")
                expect(fields.locator(".lbl")).to_have_text(labels)
                press("Control+y")
                labels.insert(target, labels.pop(target + 1))
                wanted[kind] = labels
            elif kind == "model":
                node = page.locator(".node").nth(rng.randrange(2))
                node.press("Space")
                circle = node.locator("circle.shape")
                axis, key = rng.choice([("cx", "ArrowRight"), ("cy", "ArrowDown")])
                before = circle.get_attribute(axis)
                press(key)
                expect(node).to_be_focused()
                press("Control+z")
                expect(circle).to_have_attribute(axis, before)
                press("Control+y")
                wanted[kind] = str(int(before) + 10)
            else:
                if kind == "record":
                    page.get_by_text("Title and Names", exact=True).click()
                if kind == "site":
                    site_url = page.get_by_label("Web Address Identifier", exact=True)
                    site_url.fill("bad address")
                    expect(save).to_be_enabled()
                    press("Control+s")
                    expect(page.get_by_role("alert")).to_contain_text("web address")
                    expect(save).to_be_enabled()
                    site_url.fill(address)
                value = "Walk" + str(rng.randrange(10000))
                wanted[kind] = '"' + value + '"' if kind == "rule" else value
                field = page.get_by_label(names[kind], exact=True)
                if kind == "rule":
                    field.press("Control+h")
                    expect(page.get_by_role("heading", name="Test Output", level=2)).to_be_visible()
                    page.get_by_label("Find", exact=True).fill("First")
                    press("Enter")
                    press("Escape")
                    expect(field).to_be_focused()
                    expect(save).to_be_disabled()
                field.fill(wanted[kind])
                expect(field).to_be_focused()
            read(kind)

        # Publish in a different order. A saved version must survive a fresh read.
        for kind in rng.sample(list(tabs), len(tabs)):
            page = tabs[kind]
            page.bring_to_front()
            trace.append(("save", kind))
            read(kind)
            save = page.locator('.ed-head [title="Ctrl+S"]')
            expect(save).to_be_enabled()
            if kind == "model":
                save.click()
            else:
                if kind == "form":
                    field = page.locator("#p-label")
                    wanted[kind][target] = "New" + str(rng.randrange(1000))
                    field.fill(wanted[kind][target])
                    field.press("Home")
                    field.press("Shift+ArrowRight")
                else:
                    field = page.get_by_label(names[kind], exact=True)
                expect(field).to_be_focused()
                page.keyboard.press("Control+s")
            expect(page.locator(".ed-head .saved")).to_have_text("Version 2")
            expect(save).to_be_disabled()
            read(kind)
            if kind != "model":
                expect(field).to_be_focused()
            if kind == "form":
                assert field.evaluate("e => [e.selectionStart, e.selectionEnd]") == [0, 1]
            page.reload()
            read(kind)
            page.goto(url + "/suite/design")
            page.go_back()
            read(kind)
            expect(save).to_be_disabled()
            if kind == "form":
                page.locator(".canvas .field").nth(target).click()
                label = page.locator("#p-label")
                label.fill("Draft")
                expect(save).to_be_enabled()
                label.fill(wanted[kind][target])
                expect(save).to_be_disabled()
                # Type again while the first save is still on its way.
                endpoint = url + "/suite/api/studio/objects/" + objects[kind]
                held, preview = [], []
                page.route("**/api/screen", lambda r: preview.append(r), times=1)
                page.route(endpoint, lambda r: held.append(r) if r.request.method == "PUT" else r.continue_())
                label.fill("First")
                with page.expect_request("**/api/screen"), page.expect_request(lambda r: r.method == "PUT"):
                    save.click()
                label.press("Control+a")
                preview[0].continue_()
                expect(page.locator(".canvas .field .lbl").nth(target)).to_have_text("First")
                expect(label).to_be_focused()
                assert label.evaluate("e => [e.selectionStart, e.selectionEnd]") == [0, 5]
                page.keyboard.insert_text("Kept")
                expect(save).to_be_disabled()
                held[0].continue_()
                page.unroute(endpoint)
                expect(page.locator(".toast", has_text="newer edits")).to_be_visible()
                expect(save).to_be_enabled()
                expect(label).to_be_focused()
                expect(label).to_have_value("Kept")
                wanted[kind][target] = "Kept"
                page.keyboard.press("Control+s")
                expect(page.locator(".ed-head .saved")).to_have_text("Version 4")
                page.reload()
                read(kind)
    except Exception as e:
        raise AssertionError((seed, trace, errors, str(e))) from e
    finally:
        for page in tabs.values():
            page.close()
