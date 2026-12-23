"""Repeatable edits to small generated forms, including lost answers and races."""
import random


def form(rng):
    rows = rng.sample(range(10, 99), rng.randint(2, 4))
    state = dict(note="start", amount=1, day={"$date": "2026-01-01"}, pick=1, flags=[],
                 copy="start", rows=[dict(n=n) for n in rows], clicks=0)
    controls = [
        'a!textField(label:"note",value:local!note,saveInto:local!note,showWhen:local!pick=1)',
        'a!integerField(label:"amount",value:local!amount,saveInto:local!amount,validations:if(local!amount<0,"Negative",null))',
        'a!dateField(label:"day",value:local!day,saveInto:local!day)',
        'a!dropdownField(label:"pick",choiceLabels:{"Show","Hide"},choiceValues:{1,2},value:local!pick,saveInto:local!pick)',
        'a!checkboxField(label:"flags",choiceLabels:{"A","B"},choiceValues:{1,2},value:local!flags,saveInto:local!flags)',
        'a!textField(label:"copy",value:local!copy,saveInto:local!copy)',
        'a!buttonWidget(label:"Check",validate:true,saveInto:a!save(local!clicks,local!clicks+1))',
        'a!buttonWidget(label:"Add",saveInto:a!save(local!rows,append(local!rows,a!map(n:0))))',
        'a!forEach(local!rows,a!buttonWidget(label:"Drop"&fv!index,saveInto:a!save(local!rows,remove(local!rows,fv!index))))',
        '''a!gridLayout(label:"Numbers",headerCells:a!gridLayoutHeaderCell(label:"Value"),
            rows:a!forEach(local!rows,a!gridRowLayout(contents:
                a!integerField(label:"Row"&fv!index,value:fv!item.n,saveInto:fv!item.n))))''',
    ]
    rng.shuffle(controls)
    source = '''a!localVariables(local!note:"start",local!amount:1,local!day:date(2026,1,1),
        local!pick:1,local!flags:{},local!clicks:0,
        local!copy:a!refreshVariable(value:local!note,refreshOnReferencedVarChange:false,refreshOnVarChange:local!pick),
        local!rows:{%s},{%s})''' % (",".join(f"a!map(n:{n})" for n in rows), ",\n".join(controls))
    return source, state


def apply(state, label, value):
    if label == "Add": state["rows"].append(dict(n=0))
    elif label.startswith("Drop"): state["rows"].pop(int(label[4:])-1)
    elif label.startswith("Row"): state["rows"][int(label[3:])-1]["n"] = value
    elif label == "Check": state["clicks"] += 1
    elif label == "day": state[label] = {"$date": value}
    elif label == "flags": state[label] = value or None
    else:
        if label == "pick" and value != state[label]: state["copy"] = state["note"]
        state[label] = value


def walk(client, a, b, race, find, labelled):
    rng = random.Random(18096)
    blocked = saved = 0
    for case in range(4):
        source, state = form(rng)
        code, screen = client("POST", "/suite/api/screen", dict(kind="preview", expression=source))
        assert code == 200, screen
        revision = 0
        screen_id = screen["screen"]

        def verify(reply):
            assert reply["revision"] == revision, reply
            assert reply["vars"]["local"] == state, (reply["vars"], state)
            ui = reply["ui"]
            assert bool(find(ui, labelled("note"))) == (state["pick"] == 1)
            for i, row in enumerate(state["rows"], 1):
                assert find(ui, labelled(f"Row{i}"))["value"] == row["n"]
            assert not find(ui, labelled(f'Row{len(state["rows"])+1}'))

        def event(label, value):
            return dict(screen=screen_id, revision=revision, key=f"{step}-{label}",
                        id=find(screen["ui"], labelled(label))["#id"], value=value)

        def send(body, node):
            return client("POST", "/suite/api/event", body, node=node)

        verify(screen)
        for step in range(60):
            n = len(state["rows"])
            options = [("amount", rng.randint(-3, 5)), ("day", f"2026-02-{rng.randint(1,28):02}"),
                       ("pick", 3-state["pick"]), ("flags", rng.choice([[], [1], [2], [1,2]])),
                       ("copy", f"draft {step}"), ("Check", None)]
            if state["pick"] == 1: options.append(("note", f"note {step}"))
            if n < 6: options.append(("Add", None))
            if n:
                options.append((f"Drop{rng.randint(1,n)}", None))
                options.append((f"Row{rng.randint(1,n)}", rng.randrange(100)))
            label, value = rng.choice(options)
            try:
                if step % 15 == 0:
                    # Two different edits on one revision. Retry the loser on the fresh screen.
                    edits = [("Add", None), ("amount", -step-1)]
                    requests = [event(*edit) for edit in edits]
                    results = race(a, b, lambda node: send(requests[int(node is b)], node))
                    assert sorted(c for c, _ in results) == [200, 409], results
                    winner = int(results[1][0] == 200)
                    screen = results[winner][1]
                    apply(state, *edits[winner])
                    revision += 1
                    verify(screen)
                    label, value = edits[1-winner]
                body = event(label, value)
                node, other = (a,b) if rng.randrange(2) else (b,a)
                if step % 15 == 0:
                    # Both nodes receive the retry with the same key.
                    first, second = race(a, b, lambda target: send(body, target))
                    assert first[0] == second[0] == 200, (first, second)
                    code, reply = first
                else:
                    code, reply = send(body, node)
                assert code == 200, (code, reply)
                if label == "Check" and state["amount"] < 0:
                    assert [p["message"] for p in reply["problems"]] == ["Negative"], reply
                    blocked += 1
                    code, unchanged = send(last, other)
                    assert code == 200, unchanged
                    verify(unchanged)
                    continue
                apply(state, label, value)
                revision += 1
                screen, last = reply, body
                verify(screen)
                if step % 15 == 0: verify(second[1])
                if step % 5 == 0:
                    assert send(dict(body, key=f"old-{step}"), other)[0] == 409
                    code, again = send(body, other)
                    assert code == 200, again
                    verify(again)
            except Exception as error:
                raise AssertionError((case, step, label, value, source)) from error
        saved += revision
    return saved, blocked
