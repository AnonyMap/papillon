"""Seeded edits through the designer, checked against the source we put in."""
import random
import re
from playwright.sync_api import expect


def roundtrips(home, url, tag, seed=18124):
    rng = random.Random(seed)
    page = home.context.new_page()
    errors = []
    page.on("pageerror", lambda e: errors.append(str(e)))

    def make(kind, **options):
        return home.evaluate("""async body => {
          const {api} = await import('/suite/static/core.js');
          return (await api('POST', 'studio/objects', body)).uuid;
        }""", dict(kind=kind, name=kind + tag + str(rng.randrange(100000)), **options))

    def read(uid):
        return home.evaluate("""async id => {
          const {api} = await import('/suite/static/core.js');
          return api('GET', 'studio/objects/' + id);
        }""", uid)

    def save(uid):
        with page.expect_response(lambda r: r.request.method == "PUT" and r.url.endswith("/" + uid)) as reply:
            page.keyboard.press("Control+s")
        assert reply.value.ok, reply.value.text()
        expect(page.locator(".ed-head .saved")).to_be_visible()
        return read(uid)

    try:
        rule = read(make("rule", expression="ri!word", params=[dict(name="word", type="Text")]))["name"]
        for case in range(3):
            fields = []
            for i in range(rng.randint(3, 5)):
                space = rng.choice(["", "  ", "\t", "\n  "])
                label = f'label{space}: /* label */ "L{i}" /* tail */'
                args = [label, 'showWhen:local!ok']
                rng.shuffle(args)
                fields.append("a!textField(" + ("," + space).join(args) + ")")
            # Keep separators independent of the calls so moving a field cannot
            # move a comment or accidentally change an unrelated argument.
            gaps = [f" /* {i}, */ , /* keep {i} */ " for i in range(len(fields)-1)]
            prefix = '/* 🍐 */ a!localVariables(local!ok: true, {\n'
            suffix = ',a!forEach(items: {1,2}, expression: a!richTextDisplayField(value: ' \
                     f'{{rule!{rule}("one"),rule!{rule}(word: "two")}}))}})'
            for _ in range(case + 1):
                prefix += rng.choice(["a!sectionLayout", "a!cardLayout"]) + "(contents:{"
                suffix = "})" + suffix

            def source():
                return prefix + fields[0] + "".join(g + f for g, f in zip(gaps, fields[1:])) + suffix

            original = source()
            uid = make("interface", expression=original)
            with page.expect_response("**/api/screen") as preview:
                page.goto(url + "/suite/design/object/" + uid)
            assert preview.value.request.post_data_json["expression"] == original
            labels = page.locator(".canvas .field .lbl")
            expect(labels).to_have_count(len(fields))
            # A clean editor ignores Save. Check the actual write after undo too.
            page.keyboard.press("Control+s")
            assert read(uid)["data"]["definition"] == original
            history = [original]

            def check(action, expected):
                with page.expect_response("**/api/screen") as reply:
                    action()
                response = reply.value
                assert response.request.post_data_json["expression"] == expected, response.request.post_data_json
                assert response.ok, response.text()
                expect(labels).to_have_text(re.findall(r'"(L[0-9]+|New[0-9]+)"', expected))
                assert not errors, errors

            for op in rng.sample(["label", "duplicate", "move", "delete", "label"], 5):
                i = rng.randrange(len(fields))
                if op == "move":
                    i = rng.choice([j for j in range(len(fields)-1) if fields[j] != fields[j+1]])
                labels.nth(i).click()
                if op == "label":
                    control = page.locator("#p-label")
                    old = control.input_value()
                    new = f"New{rng.randrange(10000)}"
                    assert old and f'"{old}"' in fields[i]
                    fields[i] = fields[i].replace(f'"{old}"', f'"{new}"')
                    control.fill(new)
                    key = "Tab"
                elif op == "move":
                    fields[i], fields[i+1] = fields[i+1], fields[i]
                    key = "Alt+ArrowDown"
                elif op == "duplicate":
                    line = source().split(fields[i])[0].split("\n")[-1]
                    gaps.insert(i, ",\n" + re.match(r"[ \t]*", line)[0])
                    fields.insert(i, fields[i])
                    key = "Control+d"
                else:
                    j = min(i, len(gaps)-1)
                    separator = gaps.pop(j)
                    gap = separator.replace(" , ", "  ") if "/*" in separator else ""
                    fields.pop(i)
                    if i == len(fields):
                        suffix = gap + suffix
                    elif i:
                        gaps[i-1] += gap
                    else:
                        prefix += gap
                    key = "Delete"
                check(lambda: page.keyboard.press(key), source())
                history.append(source())
            for expected in reversed(history[:-1]):
                check(lambda: page.keyboard.press("Control+z"), expected)
            check(lambda: page.keyboard.press("Control+y"), history[1])
            check(lambda: page.keyboard.press("Control+z"), original)
            assert save(uid)["data"]["definition"] == original

        uid = make("processModel")
        before = read(uid)["model"]
        page.goto(url + "/suite/design/object/" + uid)
        node = page.locator(".modeler .node").nth(rng.randrange(len(before["nodes"])))
        node.press("Space")
        circle = node.locator("circle.shape")
        axis, key = rng.choice([("cx", "ArrowRight"), ("cy", "ArrowDown")])
        before_move = circle.get_attribute(axis)
        page.keyboard.press(key)
        expect(circle).to_have_attribute(axis, str(int(before_move)+10))
        page.keyboard.press("Control+z")
        expect(circle).to_have_attribute(axis, before_move)
        assert save(uid)["model"] == before
        assert not errors, errors
    except Exception as e:
        raise AssertionError((seed, tag, errors, page.locator("body").inner_text()[-500:])) from e
    finally:
        page.close()
