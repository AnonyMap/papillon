"""Workbench New and Save responses on an isolated e2e catalog."""
from urllib.parse import quote

STUDIO = "/suite/api/studio/"
KINDS = ("constant datatype recordType rule interface decision integration connectedSystem "
         "webApi processModel group site portal folder document").split()


def document(client, app, parent, name, filename="note.txt"):
    body = b""
    for key, value in (("app", app), ("parent", parent), ("name", name)):
        body += f'--new\r\nContent-Disposition: form-data; name="{key}"\r\n\r\n{value}\r\n'.encode()
    body += f'--new\r\nContent-Disposition: form-data; name="file"; filename="{filename}"\r\n\r\nhi\r\n--new--\r\n'.encode()
    return client("POST", STUDIO + "documents", body, content_type="multipart/form-data; boundary=new")


def exercise(client):
    status, result = client("POST", STUDIO + "apps", dict(name="Save practice", prefix="SP"))
    assert status == 200, result
    app = result["uuid"]
    objects = STUDIO + "objects"
    status, result = client("POST", objects, dict(app=app, kind="folder", name="Practice files"))
    assert status == 200, result
    folder = result["uuid"]
    missing = "00000000-0000-0000-0000-000000000123"
    status, result = client("POST", objects, dict(app=app, kind="folder", name="Removed"))
    assert status == 200, result
    deleted = result["uuid"]
    assert client("DELETE", objects + "/" + deleted)[0] == 200
    errors = []

    def check(case, response, expected=200, *words):
        status, result = response
        message = result.get("error", "")
        print(f"  {kind:16} {case:16} {status} {message}")
        leaked = ("invalid type:", "missing field", "db error", "server log", "serde")
        if status != expected or any(w not in message.lower() for w in words) or any(w in message.lower() for w in leaked):
            errors.append((kind, case, status, message))
        return result

    def name_case(case, label, rejected, hint):
        check(case, create(label), 400 if rejected else 200, *(("name", hint) if rejected else ()))

    for kind in KINDS:
        name = "SP_" + kind
        def create(label, **options):
            if kind == "document":
                return document(client, options.pop("app", app), options.pop("parent", folder), label, **options)
            slug = label.lower().replace(" ", "-").replace("_", "-")
            body = dict(app=app, kind=kind, name=label)
            if kind == "recordType": body["table"] = slug.replace("-", "_")
            if kind in ("webApi", "portal", "site"): body["url"] = slug
            if kind == "constant": body.update(type="Integer", value="3")
            return client("POST", objects, {**body, **options})

        uid = check("create", create(name))["uuid"]
        if kind == "document":
            fallback = check("empty", create(""))["uuid"]
            assert client("GET", objects + "/" + fallback)[1]["name"] == "note"
        else:
            check("empty", create(""), 400, "name", "give")
        code = kind in ("constant", "datatype", "rule", "interface", "decision", "integration")
        name_case("spaces", name + " Two", code, "letters")
        name_case("digit", "2" + name, kind == "datatype", "letter")
        repeat = kind in ("folder", "document", "processModel", "connectedSystem")
        name_case("taken", name, not repeat, "choose")
        long_name = name.ljust(300, "x")
        limits = {"datatype": ("name", "100"), "portal": ("address", "60"), "recordType": ("table", "63")}
        check("long", create(long_name), 400 if kind in limits else 200, *limits.get(kind, ()))
        if kind == "recordType":
            check("short table", create(long_name, table="t" * 63))
            check("long table", create(name + "Table", table="t" * 64), 400, "table", "63")
            check("reserved table", create(name + "Reserved", table="pp_bad"), 400, "table", "pp_")
        if kind in ("portal", "site"):
            check("taken address", create(name + "Other", url=name.lower().replace("_", "-")), 400, "address", "choose")
        if kind == "portal":
            check("short address", create(long_name, url="short"))
        if kind == "datatype":
            check("100 letters", create(name.ljust(100, "x")))
            check("long field", create(name + "Field", fields=[dict(name="f"*101, type="Text")]), 400, "field", "100")
        if kind == "document":
            check("deleted object", client("PUT", objects + "/" + deleted, dict(version=1, change=dict(name="Later"))),
                  404, "object", "copy")
            check("deleted folder", create(name + "Deleted", parent=deleted), 404, "folder", "choose")
        if kind == "group":
            check("parent", create(name + "Parent", parent=missing), 404, "parent group", "choose")
            check("group member", create(name + "Child", members=[dict(id=missing, group=True)]), 400, "member", "choose")
            check("missing member", create(name + "Member", members=[dict(id="nobody", group=False)]), 400, "member", "choose")
        if kind == "constant":
            check("missing value", create(name + "Gone", type="Document", value=[missing]))
        if kind in ("rule", "interface", "webApi"):
            check("missing rule", create(name + "Gone", expression="rule!SP_Gone()"))
        ref = {"recordType": "sourceRule", "integration": "connectedSystem", "group": "groupType"}.get(kind)
        if not ref:
            ref = "parent" if kind in ("constant", "rule", "interface", "decision", "processModel", "folder", "document") else "app"
        field = dict(sourceRule="data source", connectedSystem="connected system", groupType="group type",
                     parent="folder", app="application")[ref]
        check("missing", create(name + "Ref", **{ref: missing}), 400 if ref == "groupType" else 404, field, "choose")

        wrong = dict(constant=dict(value="not a number"), datatype=dict(fields=[dict(name="size", type="Bogus")]),
                     recordType=dict(fields=[dict(name="size", type="Bogus", key=True)]),
                     group=dict(members=[dict(id="admin", group="false")]), document=dict(filename="bad.??"),
                     connectedSystem=dict(baseUrl=42), integration=dict(connectedSystem=42),
                     portal=dict(url=42), site=dict(url=42), webApi=dict(url=42))
        rejected = dict(datatype=("size", "type", "choose"), recordType=("size", "type", "use"),
                        group=("member", "person", "group"), document=("file", "extension"),
                        portal=("address", "use"), site=("address", "use"), webApi=("address", "use"))
        check("wrong type", create(name + "Type", **wrong.get(kind, dict(description=42))),
              400 if kind in rejected else 200, *rejected.get(kind, ()))

        path = objects + "/" + quote(uid, safe="")
        status, before = client("GET", path)
        assert status == 200, before
        def edit(**body):
            return client("PUT", path, dict(version=before["version"], **body))
        check("edit name", edit(change=dict(name=42)), 400, "name", "text")
        if kind == "constant":
            check("edit value", edit(change=dict(value=[42])), 400, "value", "text")
        if kind == "site":
            check("edit address", edit(change=dict(fields=dict(urlStub=42))), 400, "web address", "text")
        if kind == "rule":
            check("edit folder", edit(change=dict(fields=dict(parentUuid=deleted))), 404, "folder", "choose")
            check("edit inputs", edit(change=dict(params=[dict(name="size")])), 400, "input", "type")
            check("edit expression", edit(change=dict(expression=False)), 400, "expression", "text")
        if kind == "integration":
            check("edit system", edit(config=dict(connectedSystem=missing)), 404, "connected system", "choose")
        if kind == "processModel":
            check("edit priority", edit(model=dict(name=name, priority="high")), 400, "priority", "number")
            check("edit nodes", edit(model=dict(name=name, nodes=False)), 400, "nodes")
        if kind == "portal":
            check("page target", edit(portal=dict(pages=[dict(name="Home", url="home", target=missing)])), 400, "home", "choose", "interface")
        status, after = client("GET", path)
        assert status == 200 and (after["name"], after["version"]) == (before["name"], before["version"])
    assert not errors, errors
