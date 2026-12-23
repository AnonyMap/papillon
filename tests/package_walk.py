"""Seeded Workbench applications promoted between isolated databases."""
import io, random, uuid, zipfile
from urllib.parse import quote

STUDIO = "/suite/api/studio/"
DEPLOY = "/suite/deployment-management/v2/deployments"


def call(client, verb, path, **body):
    status, result = client(verb, STUDIO + path, body or None)
    assert status == 200, (path, body, result)
    return result


def export(client, app):
    status, data, _ = client.raw("GET", STUDIO + "export/" + app)
    assert status == 200, data
    return data


def files(data):
    # Compare definitions including stored UUID references, role maps and document bytes.
    with zipfile.ZipFile(io.BytesIO(data)) as z:
        assert len(z.namelist()) == len(set(z.namelist()))
        return {n: z.read(n) for n in z.namelist() if n not in ("META-INF/MANIFEST.MF", "META-INF/export.log")}


def members(client, app):
    return {o["uuid"]: (o["kind"], o["name"]) for o in call(client, "GET", "objects?app=" + app)}


def generate(client, wait_for):
    rng = random.Random(518124)
    for trial in range(3):
        tag = "Box" + str(rng.randrange(10000, 99999))
        slug = tag.lower()
        made = call(client, "POST", "apps", name=tag, prefix=tag, generate=True)
        app = made["uuid"]
        def create(kind, name=None, **fields):
            return call(client, "POST", "objects", app=app, kind=kind, name=tag + "_" + (name or kind), **fields)["uuid"]
        def edit(uid, **change):
            path = "objects/" + quote(uid, safe="")
            version = call(client, "GET", path)["version"]
            call(client, "PUT", path, version=version, **change)

        # These two representations can only enter Workbench through import.
        remote, task = (str(uuid.UUID(int=rng.getrandbits(128))) for _ in range(2))
        data = io.BytesIO()
        with zipfile.ZipFile(data, "w") as z:
            z.writestr(f"aiSkill/{remote}.xml", f"""<aiSkillRemoteHaul><remoteDesignObject>
                <uuid>{remote}</uuid><name>{tag}_Sorter</name><content>{trial}</content>
                </remoteDesignObject></aiSkillRemoteHaul>""")
            z.writestr(f"taskReport/{task}.xml", f"""<taskReportHaul>
                <taskReport name="{tag}_Tasks" uuid="{task}"><uiExpr>1</uiExpr></taskReport></taskReportHaul>""")
        status, job = client.form(DEPLOY, dict(name=tag, packageFileName="extra.zip"), [("extra.zip", data.getvalue())])
        assert status == 200 and wait_for(client, "deployments", job["uuid"])["status"] == "COMPLETED", job
        for uid in (remote, task):
            call(client, "POST", f"apps/{app}/members", uuid=uid)

        group = create("group", groupType=create("groupType"))
        dt = create("datatype", fields=[dict(name="id", type="Integer", key=True),
                     dict(name="item", type=rng.choice(["Text", "Date", "Boolean"]))])
        create("dataStore", entities=[dict(name="Items", type=dt)])
        rt = create("recordType", table=slug)
        create("connectedSystem", baseUrl="https://example.invalid")
        create("integration")
        create("integration", "classify", type="ai")
        for kind in ("decision", "processReport", "processModel", "tempoFeed"):
            create(kind)
        messages = create("translationSet")
        edit(messages, translations=dict(defaultLocale="en_US", locales=["en_US"], strings=[
            dict(key="label", values={"en_US": "Bin & shelf " + tag})]))
        constants = []
        for i in range(rng.randint(2, 5)):
            constants.append(create("constant", "size"+str(i), type="Integer", value=[str(rng.randint(1, 90))]))
        expr = " + ".join(f"cons!{tag}_size{i}" for i in rng.sample(range(len(constants)), len(constants)))
        rule = create("rule", expression=expr)
        edit(rule, roles={"readers": dict(groups=[group])})
        show = f'a!richTextDisplayField(value:rule!{tag}_rule())'
        face = create("interface", expression=show)
        create("report", expression=show)
        api = create("webApi", url=slug, method="GET", expression=expr)
        create("portal", url=slug)
        site = create("site", url=slug)
        edit(site, lists=dict(pages=[dict(name="Bins", url="bins", targetType="interface", target=face)]))
        folder = next(o["uuid"] for o in made["made"] if o["kind"] == "folder")
        fields = dict(app=app, parent=folder, name=tag+" Slip")
        body = "".join(f'--up\r\nContent-Disposition: form-data; name="{k}"\r\n\r\n{v}\r\n' for k,v in fields.items())
        body += f'--up\r\nContent-Disposition: form-data; name="file"; filename="slip.txt"\r\n\r\n{tag}\r\n--up--\r\n'
        status, result = client("POST", STUDIO+"documents", body.encode(), content_type="multipart/form-data; boundary=up")
        assert status == 200, result
        original = members(client, app)
        first = export(client, app)
        contents = files(first)
        assert {kind for kind, _ in original.values()} == set("""
            aiSkill communityKnowledgeCenter connectedSystem constant dataStore datatype decision document
            folder group groupType integration interface portal processModel processModelFolder processReport
            recordType report rule rulesFolder site tempoFeed translationSet webApi""".split())
        assert all(uid.encode() in contents[f"content/{rule}.xml"] for uid in constants + [group])
        assert any(n.startswith("translationString/") for n in contents)
        assert any(data == tag.encode() for data in contents.values())
        added = create("group", "Reviewers")
        edit(rule, change=dict(expression=expr+" + 1"), roles={"readers": dict(groups=[added])})
        second = export(client, app)
        updated = members(client, app)
        # A failure on the record type falls between content and web API writes.
        new_group = create("group", "Auditors")
        edit(rule, change=dict(description="Revision three"), roles={"readers": dict(groups=[new_group])})
        for uid in (rt, api):
            edit(uid, change=dict(description="Revision three"))
        third = export(client, app)
        yield app, original, first, updated, second, members(client, app), third


def verify(client, packages, wait_for, sql):
    def deploy(data, script=None):
        meta = dict(name="Round trip", packageFileName="app.zip")
        parts = [("app.zip",data)]
        if script:
            meta["databaseScripts"] = [dict(fileName="check.sql", orderId="1")]
            parts.append(("check.sql", f"create table appdata.walk_probe(i integer default {script})".encode()))
        status, job = client.form(DEPLOY, meta, parts)
        assert status == 200, job
        return wait_for(client, "deployments", job["uuid"])

    def same(app, expected, package):
        assert members(client, app) == expected
        want, got = files(package), files(export(client, app))
        assert got.keys() == want.keys(), got.keys() ^ want.keys()
        assert got == want, [n for n in want if want[n] != got[n]]

    def failing(app):
        return next(uid for uid, (kind, _) in members(client, app).items() if kind == "recordType")

    def versions():
        return {o["uuid"]: o["version"] for o in call(client, "GET", "objects")}

    for trial, (app, original, first, updated, second, final, third) in enumerate(packages, 1):
        for expected, data in [(original, first), (updated, second)]:
            job = deploy(data)
            assert job["status"] == "COMPLETED", job
            same(app, expected, data)
        before = versions()
        job = deploy(second)
        assert job["status"] == "COMPLETED" and job["summary"]["objects"]["imported"] == 0, job
        same(app, updated, second)
        assert versions() == before
        assert sql("""create function stop_walk() returns trigger language plpgsql as $$
            begin raise exception 'injected failure'; end $$;
            create trigger stop_walk before update on pp_object for each row
            when (new.kind='recordType') execute function stop_walk()""")
        try:
            job = deploy(third, script=trial)
            assert job["status"] == "COMPLETED_WITH_IMPORT_ERRORS", job
            assert "injected failure" in str(job), job
            # As in Appian the other objects are imported. The one that failed keeps everything it had, nothing halfway
            assert job["summary"]["objects"]["imported"] > 0 and job["summary"]["objects"]["failed"] == 1, job
            assert versions()[failing(app)] == before[failing(app)]
            want, got = files(second), files(export(client, app))
            name = f"recordType/{failing(app)}.xml"
            assert got[name] == want[name]
            assert job["summary"]["databaseScripts"][0]["status"] == "APPLIED", job
        finally:
            assert sql("drop trigger stop_walk on pp_object; drop function stop_walk()")
        # The same package again imports what is missing, and never runs the script twice
        job = deploy(third, script=trial)
        assert job["status"] == "COMPLETED" and job["summary"]["databaseScripts"][0]["status"] == "SKIPPED", job
        same(app, final, third)
        assert sql("drop table appdata.walk_probe")
