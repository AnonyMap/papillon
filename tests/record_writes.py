"""Compare preview saves and their event journals with a small serial model."""
import copy
import hashlib
import json
import random
from concurrent.futures import ThreadPoolExecutor
from threading import Barrier

SEED = 81249
COLUMNS = {"Box": ["qty", "note"], "Part": ["box", "qty"]}


def record(kind, row):
    args = []
    for k, v in row.items():
        if k == "parts":
            kids = ",".join(record("Part", child) for child in v)
            args.append("'recordType!WR Box.relationships.parts':{" + kids + "}")
        else:
            args.append(k + ":" + ("null" if v is None else json.dumps(v,ensure_ascii=False)))
    return f"'recordType!WR {kind}'(" + ",".join(args) + ")"


def apply(model, kind, rows, delete=False):
    table, events = model[kind]
    for row in rows:
        key = row.get("id", 1)
        before = table.get(key, {})
        if delete:
            if table.pop(key, None) is not None:
                events.append([key, "Deleted", {}])
            continue
        after = {k: row.get(k, before.get(k)) for k in COLUMNS[kind]}
        changes = {k: [before.get(k), v] for k, v in after.items() if before.get(k) != v}
        if key not in table or changes:
            events.append([key, "Updated" if key in table else "Created", changes])
        if kind == "Box":
            after["cf_twice"] = 2 * (after["qty"] or 0)
            apply(model, "Part", [dict(part, box=key) for part in row.get("parts", [])])
        table[key] = after


def exercise(adm, b, made, sql, sql_one, Screen, check):
    rng = random.Random(SEED)
    objects = {}
    queries = []
    for kind, names in COLUMNS.items():
        table = "wr_" + kind.lower()
        fields = [dict(name="id", type="Integer", key=True)]
        fields.extend(dict(name=k, type="Text" if k=="note" else "Integer") for k in names)
        obj = objects[kind] = made("WR "+kind, table, fields)
        journal = "pp_events_" + hashlib.sha256(obj["uuid"].encode()).hexdigest()[:40]
        queries.append(f"""json_build_array(
            coalesce((select json_object_agg(id,to_jsonb(t)-'id') from appdata.{table} t),'{{}}'),
            coalesce((select json_agg(json_build_array(record_id::int,operation,
                coalesce((select json_object_agg(key,json_build_array(value->'old',value->'new'))
                          from jsonb_each(changes)),'{{}}')) order by seq) from {journal}),'[]'))""")
    for kind, obj in objects.items():
        lists = dict(events=True)
        if kind == "Box":
            lists["fields"] = obj["data"]["fields"] + [dict(name="twice", type="Integer", custom=True,
                expr="2 * a!defaultValue(rv!record['recordType!WR Box.fields.qty'],0)")]
            lists["relationships"] = [{"name":"parts","type":"ONE_TO_MANY","target":objects["Part"]["uuid"],
                "from":obj["data"]["fields"][0]["uuid"],"to":objects["Part"]["data"]["fields"][1]["uuid"]}]
        c,r = adm("PUT","/suite/api/studio/objects/"+obj["uuid"],dict(version=obj["version"],lists=lists))
        assert c==200,r
    assert sql("alter table appdata.wr_part add check(qty >= 0)")
    model = {kind: [{}, []] for kind in COLUMNS}
    step = 0

    def verify(*expected):
        nonlocal step
        step += 1
        actual = json.loads(sql_one("select json_build_array("+",".join(queries)+")"))
        observed = {kind: [{int(k):v for k,v in rows.items()},events]
                    for kind,(rows,events) in zip(COLUMNS,actual)}
        for candidate in expected:
            if candidate == observed: return candidate
        raise AssertionError((SEED,step,observed,expected))

    def form(kind, rows, delete=False):
        service = "deleteRecords" if delete else "writeRecords"
        data = ",".join(record(kind,r) for r in rows)
        expression = 'a!buttonWidget(label:"Save",saveInto:a!' + service + '(records:{' + data + '}))'
        screen = Screen(adm,kind="preview",expression=expression)
        assert screen.status==200,(expression,screen.r)
        return screen

    def save(rows, kind="Box", delete=False, fail=False):
        c,r = form(kind, rows, delete).send("Save")
        assert c == (400 if fail else 200), (SEED,step,rows,c,r)
        if not fail: apply(model,kind,rows,delete)
        verify(model)

    save([dict(qty=3,note="first",parts=[dict(qty=2)])])
    save([dict(id=1,qty=None),dict(id=1,note="last"),dict(id=1,note="last")])
    save([dict(id=1),dict(id="bad")],delete=True,fail=True)
    for i in range(36):
        key = rng.randint(1,7)
        child = rng.randint(1,9)
        qty = rng.choice([None,0,1,4,7])
        row = dict(id=key,qty=qty,note=rng.choice([None,"A","青","B"]))
        if i%6==0:
            save([row,dict(id=key,parts=[dict(id=child,qty=4),dict(id=child,qty=qty)])])
        elif i%6==1:
            save([row,dict(id=key,qty="wrong")],fail=True)
        elif i%6==2:
            save([row,dict(id=key,parts=[dict(id=child,qty=5),dict(id=child+1,qty=-1)])],fail=True)
        elif i%6==3:
            save([dict(id=child),dict(id=child)],"Part",delete=True)
        elif i%6==4:
            save([dict(id=key),dict(id=key)],delete=True)
        else:
            save([row,dict(id=key,qty=rng.randrange(10)),dict(id=key,note=None)])

    # Each transaction touches the same two keys in the same order. Either
    # serial order is legal, including the old values in the second journal.
    with ThreadPoolExecutor(2) as pool:
        for i in range(8):
            batches = [[dict(id=1,qty=100+i),dict(id=2,note=f"a{i}")],
                       [dict(id=1,note=f"b{i}"),dict(id=2,note=f"b{i}")]]
            gate = Barrier(2)
            def send(screen,node):
                gate.wait(timeout=5)
                return screen.send("Save",node=node)
            screens = [form("Box",rows) for rows in batches]
            futures = [pool.submit(send,s,n) for s,n in zip(screens,[None,b])]
            for future in futures:
                c,r = future.result()
                assert c==200,(SEED,step,c,r)
            other = copy.deepcopy(model)
            for rows in batches: apply(model,"Box",rows)
            for rows in reversed(batches): apply(other,"Box",rows)
            model = verify(model,other)
    check(f"record writes and events match after {step} steps (seed {SEED})",True)
