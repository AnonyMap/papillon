"""Two Workbench writers. Compare against edits to the opened document in save order."""
from copy import deepcopy
import random
import re
from urllib.parse import quote


def snapshot(obj):
    view = {k: deepcopy(obj.get(k)) for k in ("uuid", "kind", "name", "description", "parent", "data", "model", "table")}
    data = view["data"]
    if not data.get("roles"):
        data.pop("roles", None)
    if view["kind"] == "recordType":
        # Historical references display the live name of the same UUID.
        data["titleExpr"] = re.sub(r"recordType![^.]+\.", "recordType!self.", data["titleExpr"])
    if view["table"]:
        data.pop("definition")  # Parsed decision table is compared instead.
    return view


def edit(base, op, text, group):
    """The request can carry a whole form. The expected edit touches only the chosen paths."""
    d = deepcopy(base["data"])
    change = dict(name=base["name"], description=base["description"])
    edits = {}
    body = dict(change=change)
    if op in change:
        change[op] = edits[op,] = text
        if base["model"]:
            edits["model", op] = text
        if base["kind"] == "site" and op == "description":
            edits["data", "settings", op] = text
    elif op == "expression":
        key = "expression" if base["kind"] == "webApi" else "definition"
        change[op] = edits["data", key] = '"' + text + '"'
    elif op in ("add", "remove", "reverse", "input"):
        params = d["params"]
        if op == "add":
            params.append(dict(params[0], name=text))
        elif op == "remove":
            params.pop()
        elif op == "reverse":
            params.reverse()
        else:
            params[0]["description"] = text
        change["params"] = edits["data", "params"] = params
    elif op == "roles":
        d["roles"]["readers"]["users"] = ["admin"]
        body["roles"] = edits["data", "roles"] = d["roles"]
    elif op == "security":
        fields = {d["fields"][1]["uuid"]: [group]}
        body["lists"] = dict(fieldSecurity=fields)
        edits["data", "fieldSecurity"] = fields
    elif op == "value":
        change["value"] = [text]
        edits["data", "value"] = text
    elif op == "displayName":
        change["fields"] = {op: text}
        edits["data", op] = edits["data", "settings", op] = text
    elif op == "plural":
        change["fields"] = dict(pluralName=text)
        edits["data", op] = text
    elif op in ("x", "y"):
        model = body["model"] = deepcopy(base["model"])
        model["nodes"][0][op] += int(text[-3:])
        edits["model", "nodes", 0, op] = model["nodes"][0][op]
    elif op == "decision":
        table = body["table"] = deepcopy(base["table"])
        table["outputs"][0]["name"] = text
        edits["table", "outputs", 0, "name"] = text
        edits["data", "outputs"] = [text]
    elif op == "column":
        d["columns"][0]["name"] = text
        body["report"] = dict(columns=d["columns"])
        edits["data", "columns"] = d["columns"]
    elif op == "translation":
        strings = [dict(uuid="00000000-0000-4000-8000-000000000001", key="welcome", values=dict(en_US=text))]
        body["translations"] = dict(defaultLocale="en_US", locales=["en_US"], strings=strings)
        edits["data", "strings"] = strings
    elif op == "field":
        d["fields"][1]["name"] = text
        body["lists"] = dict(fields=d["fields"])
        edits["data", "fields"] = d["fields"]
    else:
        raise AssertionError(op)
    return body, edits


def exercise(admin, other, race, seed=18124):
    rng = random.Random(seed)
    clients = [admin, other]
    root = "/suite/api/studio/objects/"
    kinds = """group rule interface recordType processModel site decision datatype constant
        webApi report processReport integration connectedSystem groupType translationSet
        folder rulesFolder processModelFolder communityKnowledgeCenter portal tempoFeed
        dataStore application document""".split()
    inputs = "expression add remove reverse input roles".split()
    extra = dict(rule=inputs, interface=inputs, recordType=["plural", "security"],
                 site=["displayName"], processModel=["x", "y"], decision=["decision"],
                 datatype=["field"], constant=["value"], webApi=["expression"],
                 report=["expression"], translationSet=["translation"], processReport=["column"])
    pairs = merged = conflicts = 0

    def ok(response):
        status, value = response
        assert status == 200, (context, status, value)
        return value

    def compare(got, expected):
        diff = {k: (got.get(k), v) for k, v in expected.items() if got.get(k) != v}
        assert not diff, (context, diff)

    for kind in kinds:
        context = seed, kind
        slug = "mw" + str(seed) + kind.lower()
        spec = dict(kind=kind, name=slug, url=slug, table=slug, expression="1", type="Text", value=["red"])
        if kind in ("rule", "interface"):
            spec["params"] = [dict(name=n, type="Text") for n in ("left", "right")]
        if kind in ("recordType", "datatype"):
            spec["fields"] = [dict(name="id", type="Integer", key=True), dict(name="title", type="Text")]
        uid = ok(admin("POST", root[:-1], spec))["uuid"]
        if kind == "group":
            group = uid
        path = root + quote(uid, safe="")
        original = snapshot(ok(admin("GET", path)))
        choices = ["description"] + ([] if kind == "datatype" else ["name"]) + extra.get(kind, [])
        cases = [(op, rng.choice(choices)) for op in choices]
        cases += [tuple(rng.choices(choices, k=2)) for _ in range(24)]
        if kind == "rule":
            cases.append(("reverse", "reverse"))
        if kind == "recordType":
            cases.insert(0, ("security", "description"))
            cases.insert(1, ("description", "security"))
        for turn, ops in enumerate(cases):
            pairs += 1
            order = [0, 1]
            rng.shuffle(order)
            mode = rng.choice(["race", "serial", "serial", "restore"])
            if kind in ("rule", "interface") and turn == 0:
                mode = "duplicate"
            if kind == "recordType" and turn < 2:
                mode, order = "serial", [0, 1]
            context = seed, kind, turn, ops, mode, order
            opened = [ok(c("GET", path)) for c in clients]
            version = opened[0]["version"]
            assert opened[1]["version"] == version, context
            for obj in opened:
                compare(snapshot(obj), original)
            requests = [edit(snapshot(obj), ops[i], f"{slug}Edit{2*turn+i+1:03}", group)
                        for i, obj in enumerate(opened)]

            def save(i):
                return clients[i]("PUT", path, dict(version=version, **requests[i][0]))

            def restore():
                ok(admin("POST", path + "/restore", dict(version=1)))

            if mode == "race":
                results = race(0, 1, save)
                order.sort(key=lambda i: results[i][1]["version"] if results[i][0] == 200 else 999)
            else:
                results = [None, None]
                results[order[0]] = save(order[0])
                ok(results[order[0]])
                if mode == "restore":
                    restore()
                if mode == "duplicate":
                    copy = ok(admin("POST", path + "/duplicate", dict(name=slug+"Copy")))
                    assert copy["uuid"] != uid, context
                results[order[1]] = save(order[1])

            expected, written, touched = deepcopy(original), [], set()
            for pos, i in enumerate(order):
                code, result = results[i]
                if pos and code == 409:
                    assert "conflict" in str(result).lower(), (context, result)
                    conflicts += 1
                    continue
                ok(results[i])
                assert result["version"] == version + len(written) + 1, (context, result)
                if pos:
                    merged += 1
                    assert result["merged"], context
                    for key in touched.intersection(requests[i][1]):
                        assert requests[0][1][key] == requests[1][1][key], context
                    assert not touched or not {"security", "roles"}.intersection(ops), context
                for keys, value in requests[i][1].items():
                    target = expected
                    for key in keys[:-1]:
                        target = target[key]
                    target[keys[-1]] = value
                    touched.add(keys)
                written.append((["admin", "other"][i], deepcopy(expected)))
                if not pos and mode == "restore":
                    expected, touched = deepcopy(original), set()
                    written.append(("admin", original))
            current = ok(other("GET", path))
            assert current["version"] == version + len(written), context
            compare(snapshot(current), expected)
            # Archive even the last save. /versions/current would just return the live object.
            restore()
            history = ok(admin("GET", path+"/versions"))
            for offset, (author, state) in enumerate(written):
                v = version + offset + 1
                entry = history[len(written)-1-offset]
                assert (entry["version"], entry["by"]) == (v, author), (context, entry)
                compare(snapshot(ok(other("GET", path+f"/versions/{v}"))), state)
    assert merged and conflicts
    return len(kinds), pairs, merged, conflicts
