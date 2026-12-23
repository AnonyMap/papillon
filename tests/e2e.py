#!/usr/bin/env python3
"""End-to-end checks: two real nodes, a second environment, and a throwaway PostgreSQL in Podman or Docker.

Usage: tests/e2e.py [path to papillon binary]     Set KEEP=1 to leave everything running afterwards.
Needs only Python's standard library. It touches nothing outside its own temporary folder and container.
"""
import csv, io, itertools, json, os, re, shutil, signal, socket, subprocess as sp, sys, tempfile, time, urllib.error, urllib.request, zipfile
from concurrent.futures import ThreadPoolExecutor
from threading import Barrier
from urllib.parse import quote
enc = lambda x: quote(x, safe="")
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BIN = os.path.abspath(sys.argv[1] if len(sys.argv) > 1 else ROOT / "target/debug/papillon")
TMP = Path(tempfile.mkdtemp(prefix="papillon-e2e-"))
ENGINE = os.environ.get("CONTAINER_ENGINE") or shutil.which("podman") or shutil.which("docker")
IMAGE = "docker.io/library/postgres:17"
passed, failed = 0, []

def check(name, ok, detail=""):
    global passed
    if ok: passed += 1; print(f"  ok    {name}")
    else: failed.append(name); print(f"  FAIL  {name}   {str(detail)[:600]}")
    return ok
def eq(name, got, want): return check(name, got == want, f"got {got!r}, expected {want!r}")
def section(t): print(f"\n{t}")
def until(f, secs=20):
    end = time.time() + secs
    while time.time() < end:
        try:
            r = f()
            if r: return r
        except OSError: pass
        time.sleep(.25)
    return None
def port():
    with socket.socket() as s: s.bind(("127.0.0.1", 0)); return s.getsockname()[1]

class Node:
    def __init__(s, name, db, **settings):
        s.home, s.port, s.url = TMP / name, port(), ""
        s.url = f"http://127.0.0.1:{s.port}"
        s.env = {**{k: v for k, v in os.environ.items() if not k.startswith("PAPILLON_")}, "PAPILLON_HOME": str(s.home), "TMPDIR": str(TMP), "PATH": f"{TMP}/bin:{os.environ['PATH']}"}
        s.set = {"server.port": s.port, "db.host": "127.0.0.1", "db.port": DBPORT, "db.name": db, "db.user": "papillon", "db.password": "test", "node.name": name, "log.stdout": "false", "server.drain-seconds": 0, **settings}
    def cli(s, *a, stdin=None, **env): return sp.run([BIN, *map(str, a)], env={**s.env, **env}, input=stdin, capture_output=True, text=True, timeout=120)
    def configure(s): return s.cli("configure", "--unattended", *[x for k, v in s.set.items() for x in ("--set", f"{k}={v}")])
    def pid(s): return int(next(s.home.rglob("*.pid")).read_text())

class Client:
    def __init__(s, node, user=None, password=None, key=None):
        s.node, s.h = node, {"content-type": "application/json"}
        if key: s.h["appian-api-key"] = key
        if user: s.login(user, password)
    def login(s, u, p):
        c, b, h = s.raw("POST", "/suite/api/login", {"username": u, "password": p})
        s.status = c
        if c == 200: s.h["cookie"], s.h["x-csrf"] = h["set-cookie"].split(";")[0], json.loads(b)["csrf"]
    def raw(s, m, path, body=None, node=None, **headers):
        data = body if isinstance(body, bytes) or body is None else json.dumps(body).encode()
        r = urllib.request.Request((node or s.node).url + path, method=m, data=data, headers={k: v for k, v in {**s.h, **{k.replace("_", "-"): v for k, v in headers.items()}}.items() if v is not None})
        try:
            with urllib.request.urlopen(r, timeout=30) as x: return x.status, x.read(), x.headers
        except urllib.error.HTTPError as e: return e.code, e.read(), e.headers
    def __call__(s, m, path, body=None, **k):
        c, b, _ = s.raw(m, path, body, **k)
        try: return c, json.loads(b)
        except ValueError: return c, b.decode("utf-8", "replace")
    def upload(s, name, data):
        c, r = s("POST", "/suite/api/documents", b'--up\r\nContent-Disposition: form-data; name="file"; filename="' + name.encode() + b'"\r\n\r\n' + data + b'\r\n--up--\r\n', content_type="multipart/form-data; boundary=up")
        assert c == 200, r; return r[0]["id"]
    def form(s, path, meta, files=(), action="import", **k):
        b = "e2eboundary"; out = f'--{b}\r\nContent-Disposition: form-data; name="json"\r\n\r\n{json.dumps(meta)}\r\n'.encode()
        for n, d in files: out += f'--{b}\r\nContent-Disposition: form-data; name="f"; filename="{n}"\r\n\r\n'.encode() + d + b"\r\n"
        return s("POST", path, out + f"--{b}--\r\n".encode(), content_type=f"multipart/form-data; boundary={b}", action_type=action, **k)

def find(v, f):
    """First component in a screen that matches."""
    if isinstance(v, dict):
        if f(v): return v
        v = list(v.values())
    if isinstance(v, list):
        for x in v:
            r = find(x, f)
            if r: return r
def labelled(l): return lambda v: v.get("label") == l and "#id" in v

def race(a, b, run):
    start = Barrier(2)
    def worker(node):
        start.wait(timeout=5)
        return run(node)
    with ThreadPoolExecutor(2) as pool:
        return list(pool.map(worker, (a, b)))

def contend(a, b, actions):
    """Each action gets a client slot and starts at the same barrier."""
    gate = Barrier(len(actions))
    def worker(pair):
        i, action = pair
        gate.wait(timeout=5)
        return action((a,b)[i%2])
    with ThreadPoolExecutor(len(actions)) as pool:
        replies = list(pool.map(worker, enumerate(actions)))
    for code, body in replies:
        assert code in (200,400,403,409,503) and not re.search(r"database error|db error|deadlock detected|SQLSTATE",str(body),re.I), (code,body)
    return [code for code, _ in replies]

def exercise_form_changes(adm, ben, app, model, started, step, sql, sql_one):
    section("Inheriting process priority")
    form = dict(expression='a!formLayout(label:pp!priority & "/" & tp!priority,buttons:a!buttonLayout(primaryButtons:a!buttonWidget(label:"Done",submit:true)))',inputs=[])
    uid = model("Priority choices",[],[step(0,"core.0","Start",[1,2]),
        step(1,"internal.17","Use process",[3],assignees=[dict(kind="user",value="ben")],form=form),
        step(2,"internal.17","Keep normal",[3],priority=1,assignees=[dict(kind="user",value="ben")],form=form),
        step(3,"core.1","End",[])])
    path = "/suite/api/studio/objects/" + uid
    obj = adm("GET",path)[1]
    obj["model"]["priority"] = 0
    eq("publish High",adm("PUT",path,dict(version=obj["version"],model=obj["model"]))[0],200)
    started(uid,{})
    tasks = {t["name"]:t for t in ben("GET","/suite/api/tasks")[1]}
    for name, priority, label in [("Use process",0,"High/High"),("Keep normal",1,"High/Normal")]:
        eq(name,tasks[name]["priority"],priority)
        screen = Screen(ben,kind="task",id=tasks[name]["id"])
        check(name+" on form",label in screen.text(),screen.r)
        eq(name+" submitted",screen.send("Done")[0],200)

    section("Editing an upload before submission")
    expr = """a!localVariables(local!doc:null,local!note:null,{
        a!fileUploadField(label:"Proof",value:local!doc,saveInto:local!doc,
            documentActions:{"DOWNLOAD","PREVIEW","EDIT_NAME","EDIT_DESCRIPTION"},
            fileNames:"Proof: " & fv!file.name,fileDescriptions:"Original " & fv!file.name),
        a!fileUploadField(label:"Note",value:local!note,saveInto:local!note,documentActions:"EDIT_DESCRIPTION"),
        a!buttonWidget(label:"Submit",submit:true)})"""
    form = Screen(adm,kind="preview",expression=expr)
    def upload(label, name):
        field = find(form.ui,labelled(label))["#id"]
        path = "/suite/api/documents?screen=" + enc(form.r["screen"]) + "&field=" + enc(field)
        code, files = adm.form(path,{},[(name,b"small")])
        assert code == 200,files
        return files[-1]["id"]
    def edit(screen,label,doc,action,text):
        code, r = adm("POST","/suite/api/event",dict(screen=screen.r["screen"],revision=screen.r["revision"],
            id=find(screen.ui,labelled(label))["#id"],editUpload=dict(document=doc,action=action,text=text)))
        if code == 200: screen.ui,screen.r["revision"] = r["ui"],r["revision"]
        return code
    proof = lambda: find(form.ui,labelled("Proof"))["value"]
    doc = upload("Proof","ticket.txt")
    stored = lambda: sql_one(f"select name,ext,description from pp_document where id='{doc}'")
    eq("attach scoped upload",form.send("Proof",[doc])[0],200)
    eq("generated name and description",proof()["upload"],dict(name="Proof_ ticket",description="Original ticket"))
    eq("no paths",edit(form,"Proof",doc,"EDIT_NAME","../test"),400)
    eq("no empty names",edit(form,"Proof",doc,"EDIT_NAME","   "),400)
    eq("rename",edit(form,"Proof",doc,"EDIT_NAME","Checked"),200)
    eq("describe",edit(form,"Proof",doc,"EDIT_DESCRIPTION","For review"),200)
    eq("edits stay on the form",(proof()["label"],proof()["upload"]["description"],stored()),("Checked","For review","Proof_ ticket|txt|"))
    other = Screen(adm,kind="preview",expression=expr)
    eq("same uploader attaches to another form",other.send("Note",[doc])[0],200)
    eq("no edits from another form",edit(other,"Note",doc,"EDIT_DESCRIPTION","wrong"),400)
    note = upload("Note","note.txt")
    eq("attach to second field",form.send("Note",[note])[0],200)
    eq("only offered actions",edit(form,"Note",note,"EDIT_NAME","wrong"),400)
    eq("only files on this field",edit(form,"Proof",note,"EDIT_NAME","wrong"),400)
    eq("second draft",edit(form,"Note",note,"EDIT_DESCRIPTION","Discard me"),200)
    eq("remove draft",form.send("Note",[])[0],200)
    eq("removed upload cannot be edited",edit(form,"Note",note,"EDIT_DESCRIPTION","wrong"),400)
    eq("reattach without old draft",form.send("Note",[note])[0],200)
    eq("no editing after removal",edit(form,"Note",note,"EDIT_DESCRIPTION","wrong"),400)
    eq("submit edits",form.send("Submit")[0],200)
    eq("removed edits discarded",sql_one(f"select length(description) from pp_document where id='{note}'"),"0")
    eq("edited metadata and original extension",stored(),"Checked|txt|For review")
    eq("submission retires editing rights",edit(form,"Proof",doc,"EDIT_NAME","wrong"),400)

    # A button that files the uploads without submitting takes the edits with it, and the form can still be submitted
    folder = "papillon-edited-upload"
    assert sql(f"insert into pp_folder(id,name,created_by) values ('{folder}','Edited uploads','admin') on conflict do nothing")
    for last in ("Submit","Leave"):
        form = Screen(adm,kind="preview",expression=f"""a!localVariables(local!doc:null,{{
            a!fileUploadField(label:"Proof",target:tofolder("{folder}"),value:local!doc,saveInto:local!doc,documentActions:{{"EDIT_NAME","EDIT_DESCRIPTION"}}),
            a!buttonWidget(label:"Keep",saveInto:a!submitUploadedFiles()),
            a!buttonWidget(label:"Leave",submit:true,validate:false),
            a!buttonWidget(label:"Submit",submit:true)}})""")
        doc = upload("Proof","kept.txt")
        eq("attach",form.send("Proof",[doc])[0],200)
        eq("rename before keeping",edit(form,"Proof",doc,"EDIT_NAME","Kept "+last),200)
        eq("keep without submitting",form.send("Keep")[0],200)
        eq("the new name is filed",sql_one(f"select name,folder from pp_document where id='{doc}'"),f"Kept {last}|{folder}")
        eq(last+" still works afterwards",form.send(last)[0],200)
    assert sql(f"delete from pp_document where folder='{folder}'; delete from pp_folder where id='{folder}'")

    section("Record action completion belongs to one screen")
    api = "/suite/api/studio/objects"
    target = model("CFX Start",[("cancel","Boolean")],[step(0,"core.0","Start",[1]),step(1,"core.1","End",[])])
    obj = adm("GET",api+"/"+target)[1]
    obj["model"]["startForm"] = dict(expression="""a!localVariables(local!name:null,a!formLayout(
        contents:a!textField(label:"Name",value:local!name,saveInto:local!name,required:true),
        buttons:a!buttonLayout(primaryButtons:{
            a!buttonWidget(label:"Finish",submit:true),
            a!buttonWidget(label:"Cancel",submit:true,validate:false,value:true,saveInto:pv!cancel)})))""",inputs=[])
    code, r = adm("PUT",api+"/"+target,dict(version=obj["version"],model=obj["model"]))
    assert code == 200,r
    code, rt = adm("POST",api,dict(kind="recordType",name="CFX Card",app=app,table="cfx_card",
        fields=[dict(name="id",type="Integer",key=True),dict(name="title",type="Text")]))
    assert code == 200,rt
    code, r = adm("PUT",api+"/"+rt["uuid"],dict(version=1,lists=dict(actions=[dict(key="addCard",title="Add card",target=target,list=True)])))
    assert code == 200,r
    expr = """a!localVariables(local!n:1,
        local!copy:a!refreshVariable(value:local!n,refreshOnReferencedVarChange:false,refreshAfter:"RECORD_ACTION"),
        {a!integerField(label:"Edit",value:local!n,saveInto:local!n),
         a!textField(label:"Copy",value:local!copy),
         a!recordActionField(actions:a!recordActionItem(action:'recordType!CFX Card.actions.addCard'))})"""
    parent, other = [Screen(adm,kind="preview",expression=expr) for _ in range(2)]
    for screen in (parent,other): assert screen.send("Edit",7)[0] == 200
    def launch():
        code,r = parent.send(lambda v:v.get("#t")=="recordActionItem")
        assert code == 200,r
        return r["start"]
    def refresh(screen,action):
        code,r = adm("POST","/suite/api/event",dict(screen=screen.r["screen"],revision=screen.r["revision"],refresh=True,recordAction=action))
        assert code == 200,r
        screen.r["revision"] = r["revision"]
        return str(find(r["ui"],labelled("Copy"))["value"])
    def press(child,label,value=None):
        control = find(child["ui"],labelled(label))
        code,r = adm("POST","/suite/api/event",dict(screen=child["screen"],revision=child["revision"],id=control["#id"],value=value,key=label))
        assert code == 200,r
        if "ui" in r: child.update(r)
        return r
    abandoned, cancelled, sent = launch(), launch(), launch()
    eq("opening actions grants no refresh",refresh(parent,True),"1")
    eq("knowing the child screen is not enough",refresh(parent,sent["screen"]),"1")
    check("incomplete form stays open",press(sent,"Finish").get("problems"))
    eq("failed validation grants no refresh",refresh(parent,sent["screen"]),"1")
    assert press(cancelled,"Cancel")["done"]
    eq("cancel grants no refresh",refresh(parent,cancelled["screen"]),"1")
    press(sent,"Name","Ada")
    assert press(sent,"Finish")["done"]
    eq("another screen cannot use it",refresh(other,sent["screen"]),"1")
    eq("abandoned action cannot use it",refresh(parent,abandoned["screen"]),"1")
    eq("one completion refreshes the originating screen",refresh(parent,sent["screen"]),"7")
    assert parent.send("Edit",9)[0] == 200
    assert press(sent,"Finish")["done"]
    eq("replayed submit and refresh do not refresh twice",refresh(parent,sent["screen"]),"7")
    forged = {"#recordActionParent":parent.r["screen"],"#recordActionsDone":[sent["screen"]]}
    eq("a client cannot seed completion state",Screen(adm,kind="preview",expression=expr,**forged).status,400)

def exercise_activity_options(adm, ben, model, started, step, sql, sql_one, app):
    section("Recurring activities")
    tick = model("Scheduled activity", [("runs","Integer")], [
        step(0,"core.0","Start",[1]), step(1,"internal.16","Tick",[2],
            timers=[dict(amounts=[["hours","1"]])],
            repeat=dict(amounts=[["minutes","30"]],end="count",value="2"),
            outputs=[dict(target="runs",expr="pv!runs+1")]),step(2,"core.1","End",[])])
    started(tick,{"runs":{"expr":"0"}})
    pid = int(sql_one(f"select id from pp_process where model='{tick}'"))
    jobs = f"kind='delay' and payload->>'process'='{pid}'"
    state = f"select status,pvs->>'runs' from pp_process where id={pid}"
    eq("wait before first run",sql_one(state),"active|0")
    assert sql(f"insert into pp_job(kind,payload,run_at) select kind,payload,run_at from pp_job where {jobs}")
    assert sql(f"update pp_job set run_at=now() where {jobs}")
    check("duplicate delivery advances once",until(lambda: sql_one(state)=="active|1" and sql_one(f"select count(*) from pp_job where {jobs}")=="1"))
    assert sql(f"update pp_job set run_at=now() where {jobs}")
    check("last run completes",until(lambda: sql_one(state)=="completed|2"))
    history = adm("GET", f"/suite/api/studio/process/{pid}")[1]["steps"]
    eq("timer runs have distinct rounds", [s["round"] for s in history if s["name"]=="Tick"], [1,2])
    eq("both viewers agree", adm("GET", f"/suite/api/admin/processes/{pid}")[1]["steps"], history)
    check("all finished steps have times", all(s["finished"] >= s["started"] for s in history))

    started(tick,{"runs":{"expr":"0"}})
    pid = int(sql_one(f"select max(id) from pp_process where model='{tick}'"))
    jobs = f"kind='delay' and payload->>'process'='{pid}'"
    assert sql(f"update pp_job set run_at=now() where {jobs}")
    check("second process schedules another run",until(lambda: sql_one(f"select pvs->>'runs' from pp_process where id={pid}")=="1"))
    eq("cancel repeating process",adm("POST",f"/suite/api/admin/processes/{pid}/cancel")[0],200)
    check("no remaining repeat jobs",until(lambda: sql_one(f"select count(*) from pp_job where {jobs}")=="0"))

    section("Escalation messages")
    target = model("Escalation destination", [], [
        step(0,"core.0","Start",[1]),step(1,"papillon.receive-message","Wait",[2],
            params=[dict(name="Correlation",type="Text",expr='"late"')],messageFilter='ac!Body="A & B"'),
        step(2,"core.1","End",[]),
        step(3,"core.0","On message",[2],messageStart=True,messageFilter='ac!Correlation="late"')])
    started(target,{})
    sender = model("Escalation sender", [], [
        step(0,"core.0","Start",[1]),step(1,"internal.17","Review late item",[2],
            assignees=[dict(kind="user",value="ben")],
            escalations=[dict(amounts=[["days","1"]],priority="high",
                send=dict(processModel=json.dumps(target),correlation='"late"',body='"A & B"'))]),
        step(2,"core.1","End",[])])
    started(sender,{})
    pid = int(sql_one(f"select id from pp_process where model='{sender}'"))
    jobs = f"kind='escalation' and payload->>'process'='{pid}'"
    assert sql(f"insert into pp_job(kind,payload,run_at) select kind,payload,run_at from pp_job where {jobs}")
    assert sql(f"update pp_job set run_at=now() where {jobs}")
    check("one listener and one message start",until(lambda: sql_one(f"select count(*) from pp_process where model='{target}' and status='completed'")=="2" and sql_one(f"select count(*) from pp_job where {jobs}")=="0"))
    eq("task stays open with changed priority",sql_one(f"select status,priority from pp_task where process={pid}"),"assigned|0")
    eq("cancel sending process",adm("POST",f"/suite/api/admin/processes/{pid}/cancel")[0],200)

    section("Process step history")
    review = model("Step history", [], [
        step(0,"core.0","Start",[1]),step(1,"internal.17","Review: now",[2],runAsDesigner=True,
            assignees=[dict(kind="user",value="admin")],
            form=dict(expression='a!formLayout(buttons:a!buttonLayout(primaryButtons:a!buttonWidget(label:"Finish",submit:true)))',inputs=[])),
        step(2,"core.1","End",[])])
    running = started(review,{})
    pid = int(sql_one(f"select id from pp_process where model='{review}'"))
    task = int(sql_one(f"select id from pp_task where process={pid}"))
    eq("open step has no end", running["steps"][-1]["finished"], None)
    eq("pass review to Ben",adm("POST",f"/suite/api/tasks/{task}/reassign",dict(username="ben"))[0],200)
    check("assignment alone does not reveal process data",ben("GET",f"/suite/api/studio/process/{pid}")[0] in (403,404))
    eq("Ben finishes review",Screen(ben,kind="task",id=task).send("Finish")[0],200)
    done = adm("GET",f"/suite/api/studio/process/{pid}")[1]["steps"][1]
    eq("history uses submitter and handoff actor",(done["actor"],done["handoffs"][0]["by"],done["handoffs"][0]["to"]),("ben","admin","ben"))
    assert sql(f"delete from pp_process_steps where process={pid}")
    old = adm("GET",f"/suite/api/studio/process/{pid}")[1]
    eq("legacy task and log still readable",(old["steps"][0]["actor"],old["state"]["log"][-1]),("ben",[2,"completed","End"]))
    assert sql(f"""insert into pp_process_steps(process,events) select {pid},jsonb_build_array(jsonb_build_object(
        'node',9,'token',-g,'name','Loop','result','completed','started',g,'finished',g)) from generate_series(1,2600) g""")
    long = adm("GET",f"/suite/api/studio/process/{pid}")[1]
    loops = [s["finished"] for s in long["steps"] if s["node"]==9]
    eq("a long history shows its newest steps and says so",(loops,long["stepsTrimmed"],long["steps"][-1]["actor"]),(list(range(601,2601)),True,"ben"))

    section("Process variable display")
    doc = adm.upload("minutes.txt", b"notes")
    values = model("Variable display", [("who","User"),("file","Document"),("at","DateTime"),("amounts","Decimal?list")],
        [step(0,"core.0","Start",[1]),step(1,"core.1","End",[])])
    shown = started(values,dict(who=dict(expr='touser("ben")'),file=dict(expr=f'todocument("{doc}")'),
        at=dict(expr="datetime(2025,1,2,3,4,5)"),amounts=dict(expr="{1,2,3,4,5,6}")))
    pid = sql_one(f"select id from pp_process where model='{values}'")
    rows = {v["name"]:v for v in shown["variableRows"]}
    eq("shows a document name while keeping its ID", (rows["file"]["value"]["label"],shown["variables"]["file"]["id"]), ("minutes",doc))
    eq("uses the directory",rows["who"]["value"]["label"],sql_one("select coalesce(nullif(trim(first_name||' '||last_name),''),username) from pp_user where username='ben'"))
    eq("date retains zone marker",rows["at"]["value"]["$dt"][-1],"Z")
    eq("list type and length",(rows["amounts"]["type"],len(rows["amounts"]["value"])),("List of Decimal",6))
    eq("same table in Admin",adm("GET",f"/suite/api/admin/processes/{pid}")[1]["variableRows"],shown["variableRows"])

    # An older snapshot with nested typed data, including a sealed field.
    rt = adm("POST","/suite/api/studio/objects",dict(kind="recordType",name="Step item",app=app,
        table="step_items",fields=[dict(name="id",type="Integer",key=True),dict(name="label",type="Text")]))[1]["uuid"]
    assert sql("insert into appdata.step_items(id,label) values(1,'Box')")
    extra = {"item":{"$type":rt,"$v":{"id":1,"pin":{"$encryptedText":"fake-seal"}}}}
    assert sql(f"update pp_process set pvs=pvs || '{json.dumps(extra)}'::jsonb where id={pid}")
    shown = adm("GET",f"/suite/api/studio/process/{pid}")[1]
    eq("title from the readable record",next(v["value"]["$title"] for v in shown["variableRows"] if v["name"]=="item"),"Box")
    check("neither view exposes nested ciphertext","fake-seal" not in json.dumps(shown))

    section("Quick tasks")
    form = dict(expression='a!formLayout(buttons:a!buttonLayout(primaryButtons:a!buttonWidget(label:"Done",submit:true)))',inputs=[])
    quick = model("Optional updates",[("answer","Text")],[
        step(0,"core.0","Start",[1]),step(1,"internal.17","Add update",[2],quickTask=True,
            assignees=[dict(kind="expression",value='if(pv!answer="updated","admin","ben")')],form=form,
            outputs=[dict(target="answer",expr='"updated"')]),
        step(2,"internal.17","Main review",[3],assignees=[dict(kind="user",value="admin")],form=form),
        step(3,"core.1","End",[])])
    started(quick,{})
    pid = int(sql_one(f"select id from pp_process where model='{quick}'"))
    tasks = f"from pp_task where process={pid}"
    eq("only the main task opens",sql_one(f"select name {tasks}"),"Main review")
    get = f"/suite/api/quick-tasks?process={pid}"
    post = f"/suite/api/processes/{pid}/quick/1"
    eq("eligible user sees the action",ben("GET",get),(200,[dict(process=pid,node=1,name="Add update",processName="Optional updates")]))
    eq("other people see no actions",adm("GET",get),(200,[]))
    eq("even an administrator cannot start for another user",adm("POST",post,{})[0],404)
    eq("cannot launch a regular task",ben("POST",post[:-1]+"2",{})[0],404)
    c,r = ben("POST",post,{})
    assert c==200,r
    discarded = r["task"]
    cancel = f"/suite/api/tasks/{discarded}/cancel"
    copy = Screen(ben,kind="task",id=discarded)
    eq("starter can discard a copy",copy.r["task"]["cancel"],True)
    eq("no administrator override",Screen(adm,kind="task",id=discarded).r["task"]["cancel"],False)
    eq("administrator cannot discard Ben's copy",adm("POST",cancel,{})[0],403)
    assert sql(f"update pp_task_assignee set id='admin' where task={discarded}")
    eq("a copy passed to somebody else is theirs",ben("POST",cancel,{})[0] in (400,403,404),True)
    assert sql(f"update pp_task_assignee set id='ben' where task={discarded}")
    main = int(sql_one(f"select id {tasks} and node=2"))
    eq("ordinary task cannot be discarded",adm("POST",f"/suite/api/tasks/{main}/cancel",{})[0],403)
    before = sql_one(f"select pvs from pp_process where id={pid}")
    eq("cancel quick task",ben("POST",cancel,{})[0],200)
    eq("cancel once",ben("POST",cancel,{})[0],409)
    eq("cannot submit discarded copy",copy.send("Done")[0],409)
    eq("one cancellation audit",sql_one(f"select username from pp_audit where action='task-cancel' and target='{discarded}'"),"ben")
    eq("no outputs on cancel",sql_one(f"select pvs from pp_process where id={pid}"),before)
    eq("only main wait remains",sql_one(f"select state->'tokens'->0->>'node' from pp_process where id={pid} and jsonb_array_length(state->'tokens')=1 and status='active'"),"2")
    c,r = ben("POST",post,{})
    assert c==200,r
    first = Screen(ben,kind="task",id=r["task"])
    c,r = ben("POST",post,{})
    assert c==200,r
    stale = Screen(ben,kind="task",id=r["task"])
    eq("submit quick task",first.send("Done")[0],200)
    eq("outputs saved",sql_one(f"select pvs->>'answer' from pp_process where id={pid}"),"updated")
    eq("no second outgoing flow",sql_one(f"select count(*) {tasks} and node=2"),"1")
    eq("lost launch rights also prevent cancellation",ben("POST",f"/suite/api/tasks/{r['task']}/cancel",{})[0],403)
    eq("assignment rechecked after a variable changes",ben("POST",post,{})[0],404)
    eq("eligible administrator cannot cancel another starter's copy",adm("POST",f"/suite/api/tasks/{r['task']}/cancel",{})[0],403)
    eq("new assignee sees the action",adm("GET",get),(200,[dict(process=pid,node=1,name="Add update",processName="Optional updates")]))
    main = int(sql_one(f"select id {tasks} and node=2"))
    eq("main task finishes",Screen(adm,kind="task",id=main).send("Done")[0],200)
    eq("open quick work closes",sql_one(f"select status {tasks} and id={r['task']}"),"cancelled")
    check("closed form cannot submit",stale.send("Done")[0]!=200)
    eq("Home says whether there are quick tasks",ben("GET","/suite/api/home")[1]["quickTasks"],False)
    eq("finished process cannot offer more work",adm("POST",post,{})[0],404)

    started(quick,{})
    race_pid = int(sql_one(f"select id from pp_process where model='{quick}' and status='active'"))
    tid = ben("POST",f"/suite/api/processes/{race_pid}/quick/1",{})[1]["task"]
    # An administrator can finish the copy while its starter tries to discard it.
    screen = Screen(adm,kind="task",id=tid)
    gate = Barrier(2)
    def finish(discard):
        gate.wait(timeout=10)
        return (ben("POST",f"/suite/api/tasks/{tid}/cancel",{}) if discard else screen.send("Done"))[0]
    with ThreadPoolExecutor(2) as pool:
        done, cancelled = pool.map(finish,[False,True])
    eq("only one of Done and Cancel wins",sorted([done,cancelled]),[200,409])
    eq("winning status",sql_one(f"select status from pp_task where id={tid}"),"completed" if done==200 else "cancelled")
    eq("only Done writes outputs",sql_one(f"select pvs->>'answer' from pp_process where id={race_pid}"),"updated" if done==200 else "")
    eq("only Cancel writes its audit",sql_one(f"select count(*) from pp_audit where action='task-cancel' and target='{tid}'"),"1" if cancelled==200 else "0")
    main = int(sql_one(f"select id from pp_task where process={race_pid} and node=2"))
    eq("main flow still finishes after race",Screen(adm,kind="task",id=main).send("Done")[0],200)

def exercise_process_races(adm, ben, b, model, started, step, param):
    section("Two engines advancing the same process")
    a = adm.node
    start = step(0,"core.0","Begin",[1])
    end = step(3,"core.1","End",[])
    who = [dict(kind="user",value="ben")]
    first = step(1,"internal.17","Check",[2],assignees=who,allowsBack=True,notify=True)
    first["to"][0]["chained"] = True
    second = step(2,"internal.17","Decide",[3],assignees=who,
        escalations=[dict(amounts=[["days","1"]],reassign=[dict(kind="user",value="ana")],email=[],message="")],
        exceptions=[dict(amounts=[["days","2"]],to=3,absolute="")])
    child = model("RCX Decision",[],[start,first,second,end])
    parent = model("RCX Request",[("answer","Text")],[start,
        step(1,"internal.38","Decision",[2],sub=dict(model=child,asynchronous=False,inputs=[],outputs=[])),
        step(2,"papillon.receive-message","Listen",[3],params=[param("Correlation",'"ticket"')],
             outputs=[dict(target="answer",expr="ac!Body")]),end])
    def begin():
        started(parent,{})
        pid = sql_one(f"select max(id) from pp_process where model='{parent}'")
        return pid, sql_one(f"select id from pp_process where parent={pid}")
    def control(pid,action):
        return lambda n: adm("POST",f"/suite/api/admin/processes/{pid}/{action}",{},node=n)
    def decide(cid):
        tid = int(sql_one(f"select id from pp_task where process={cid} and status='assigned'"))
        c,r = Screen(ben,kind="task",id=tid).send("Done")
        assert c==200 and r.get("nextTask"),r
        return r["nextTask"]
    def submit(tid):
        screen = Screen(ben,kind="task",id=tid)
        return lambda n: screen.send("Done",node=n)
    def due(cid):
        return sql_one(f"""with due as (update pp_job set run_at=now()
            where kind in ('timer','escalation') and payload->>'process'='{cid}' returning kind)
            select string_agg(kind,',' order by kind) from due""")=="escalation,timer"
    pid, cid = begin()
    task = sql_one(f"select id from pp_task where process={cid}")
    before_mail = sql_one("select coalesce(max(id),0) from pp_outbox")
    def assign(n):
        return adm("POST",f"/suite/api/tasks/{task}/reassign",dict(username="ana"),node=n)
    eq("repeating an administrator handoff changes the owner once",sorted(contend(a,b,[assign]*8)),[200]+[409]*7)
    eq("the handoff names the new owner",sql_one(f"select status,owner from pp_task where id={task}"),"accepted|ana")
    # Node b has assignment email turned off.
    mail = sql_one(f"select count(*) from pp_outbox where id>{before_mail} and subject like 'New task: %' and recipients like '%ana@example.com%'")
    check("the new owner gets at most one notification",mail in ("0","1"),mail)
    assert control(cid,"cancel")(a)[0]==200
    codes = contend(a,b,[control(pid,"retry")]*8)
    eq("only one retry takes the failed step",sorted(codes),[200]+[409]*7)
    cid = sql_one(f"select id from pp_process where parent={pid} and status='active'")
    tid = decide(cid)
    codes = contend(a,b,[submit(tid) for _ in range(8)])
    eq("one submission advances the child",sorted(codes),[200]+[409]*7)
    assert due(cid)
    def send():
        screen = Screen(adm,kind="preview",expression=f'a!buttonWidget(label:"Send",saveInto:a!sendMessage(processModel:"{parent}",correlation:"ticket",body:"received"))')
        return lambda n: screen.send("Send",node=n)
    eq("competing messages are handled",contend(a,b,[send() for _ in range(6)]),[200]*6)
    check("late jobs leave the completed task alone and the parent gets its answer",until(lambda:
        sql_one(f"""select p.status,p.pvs->>'answer',t.status,t.owner from pp_process p,pp_task t
            where p.id={pid} and t.id={tid} and not exists(select from pp_job where payload->>'process' in ('{cid}','{pid}'))""")=="completed|received|completed|ben",10))
    eq("subprocess, listener and end each finish once",sql_one(f"""select state->'done'->>'1',
        state->'done'->>'2',state->'done'->>'3' from pp_process where id={pid}"""),"1|1|1")

    pid,cid = begin()
    tid = decide(cid)
    path = f"/suite/api/tasks/{tid}/"
    back = lambda n: ben("POST",path+"back",node=n)
    handoff = lambda n: ben("POST",path+"reassign",dict(username="ana"),node=n)
    actions = [fn for _ in range(2) for fn in (submit(tid),back,handoff,control(pid,"cancel"),control(pid,"retry"))]
    # Keep the tree locked briefly so the workers and both sets of clients queue together.
    with ThreadPoolExecutor(1) as pool:
        hold = pool.submit(sql,f"begin; select id from pp_process where id={pid} for update; select pg_sleep(2); rollback")
        assert until(lambda: sql_one(f"select pid from pg_stat_activity where query like 'begin; select id from pp_process where id={pid} %' and wait_event='PgSleep'"),3)
        assert due(cid)
        codes = contend(a,b,actions)
        assert hold.result()
    submitted, restored, reassigned, cancelled, retried = [codes[i::5].count(200) for i in range(5)]
    eq("one cancellation wins",cancelled,1)
    check("at most one submit, back or handoff",submitted+restored+reassigned<=1,codes)
    eq("no retry without an error",retried,0)
    result = sql_one(f"""select p.status,c.status,count(t.id) filter(where t.status in ('assigned','accepted')),
        count(t.id) filter(where t.node=2 and t.status='completed'), count(t.id) filter(where t.restored)
        from pp_process p join pp_process c on c.parent=p.id join pp_task t on t.process=c.id
        where p.id={pid} group by p.status,c.status""")
    # The exception can finish the child even without a successful submission.
    outcomes = ["completed"] if submitted else ["cancelled"] if restored else ["completed","cancelled"]
    check("no open tasks or duplicate transitions",result in [
        f"cancelled|{state}|0|{submitted}|{restored}" for state in outcomes],(result,codes))

def exercise_record_races(adm, b, model, step, param):
    section("Record conflicts on two nodes")
    a = adm.node
    studio = "/suite/api/studio/objects"
    for name, field, kind in [("Room","title","Text"),("Booking","room","Integer")]:
        fields = [dict(name="id",type="Integer",key=True),dict(name=field,type=kind)]
        c,r = adm("POST",studio,dict(kind="recordType",name="RCX "+name,table="rcx_"+name.lower(),fields=fields))
        assert c==200,r
    assert sql("""alter table appdata.rcx_room add constraint private_choice unique(title);
        alter table appdata.rcx_booking add constraint private_link foreign key(room) references appdata.rcx_room(id);
        insert into appdata.rcx_room values (1,'One'),(2,'Two'),(3,'Three')""")
    def save(record, action="write"):
        screen = Screen(adm,kind="preview",expression=f'a!buttonWidget(label:"Save",saveInto:a!{action}Records(records:{record}))')
        assert screen.status==200,screen.r
        return lambda n: screen.send("Save",node=n)
    def room(i,title):
        return save(f"""'recordType!RCX Room'(id:{i},title:"{title}")""")
    def remove(i):
        return save(f"""'recordType!RCX Room'(id:{i})""","delete")
    def conflict(label,actions,why):
        replies = race(a,b,lambda node: actions[0 if node is a else 1](node))
        check(label,sorted(c for c,_ in replies)==[200,400] and
            any(c!=200 and why in r.get("error","") and "private_" not in str(r) for c,r in replies),replies)
    conflict("only one person gets the title",[room(1,"Shared"),room(2,"Shared")],"already")
    eq("one shared title",sql_one("select count(*) from appdata.rcx_room where title='Shared'"),"1")
    conflict("deleting a room while booking it",[remove(3),save("'recordType!RCX Booking'(room:3)")],"related")
    check("the log names the constraint, not the value",any("private_link" in l or "rcx_booking" in l for n in (a,b) for l in (n.home/"logs/server.log").read_text().splitlines() if "WARN" in l))
    check("no orphan booking",sql_one("select (select count(*) from appdata.rcx_room where id=3),count(*) from appdata.rcx_booking") in ("0|0","1|1"))
    # A constraint checked by COMMIT bypasses the individual write's error handler.
    assert sql("""alter table appdata.rcx_room drop constraint private_choice,
        add constraint private_late unique(title) deferrable initially deferred""")
    conflict("a conflict at commit is also readable",[room(1,"Late"),room(2,"Late")],"already")
    eq("one commit survives",sql_one("select count(*) from appdata.rcx_room where title='Late'"),"1")
    assert sql("alter table appdata.rcx_room drop constraint private_late")
    # Two batches update the same pair in reverse order. Give both time to lock their first row.
    assert sql("""create function appdata.rcx_delay() returns trigger language plpgsql as $$
        begin perform pg_sleep(0.3); return new; end $$;
        create trigger rcx_delay after update on appdata.rcx_room for each row execute function appdata.rcx_delay()""")
    try:
        def batch(ids,title):
            return save("{"+",".join(f"""'recordType!RCX Room'(id:{i},title:"{title}")""" for i in ids)+"}")
        left, right = batch([1,2],"Left"), batch([2,1],"Right")
        replies = race(a,b,lambda n: (left if n is a else right)(n))
        check("opposing writers finish or get a readable retry",any(c==200 for c,_ in replies) and
            all(c==200 or (c in (400,409) and "try again" in r["error"]) for c,r in replies),replies)
        check("no partial batch",sql_one("select string_agg(title,',' order by id) from appdata.rcx_room where id in (1,2)") in ("Left,Left","Right,Right"))
    finally:
        assert sql("drop trigger rcx_delay on appdata.rcx_room; drop function appdata.rcx_delay()")
    doc = adm.upload("rooms.csv",b"id,title\n4,Imported\n5,Extra\n")
    load = model("RCX Import",[],[step(0,"core.0","Begin",[1]),
        step(1,"Import CSV to DB","Load",[2],params=[param("Document",f'todocument("{doc}")'),param("TableName",'"rcx_room"')]),
        step(2,"core.1","End",[])])
    def upload(n):
        return adm("POST",studio+"/"+load+"/start",{"inputs":{}},node=n)
    eq("simultaneous imports start",contend(a,b,[upload]*4),[200]*4)
    codes = contend(a,b,[fn for _ in range(4) for fn in (upload,room(4,"Edited"),remove(4))])
    eq("concurrent saves, deletes and imports return normally",codes,[200]*12)
    eq("one whole import, seven readable conflicts",sql_one(f"""select count(*) filter(where status='completed'),
        count(*) filter(where status='paused' and state->'tokens'->0->>'message' like '%already%' and state::text not like '%rcx_room_pkey%')
        from pp_process where model='{load}'"""),"1|7")
    check("a failed import never restores its first row",sql_one("select coalesce(max(title),'deleted') from appdata.rcx_room where id=4") in ("Edited","deleted"))
    eq("import committed its second row once",sql_one("select title from appdata.rcx_room where id=5"),"Extra")

class Screen:
    """Drives a screen the way the browser does."""
    def __init__(s, c, **k):
        s.c = c; s.status, s.r = c("POST", "/suite/api/screen", k); s.ui = s.r.get("ui") if s.status == 200 else None
    def send(s, label, value=None, node=None, who=None):
        n = find(s.ui, labelled(label) if isinstance(label, str) else label); assert n, f"no component {label}: {json.dumps(s.ui)[:400]}"
        return s.event(n["#id"], value, node, who)
    def event(s, id_, value=None, node=None, who=None):
        code, r = (who or s.c)("POST", "/suite/api/event", {"screen": s.r["screen"], "revision": s.r.get("revision", 0), "id": id_, "value": value}, node=node)
        if code == 200 and r.get("ui"): s.ui = r["ui"]; s.r["revision"] = r.get("revision", 0)
        return code, r
    def text(s): return json.dumps(s.ui)
DEP = "/suite/deployment-management/v2"

def wait_for(c, kind, id_, v=DEP): return until(lambda: (lambda r: r if r[1]["status"] != "IN_PROGRESS" else None)(c("GET", f"{v}/{kind}/{id_}")))[1]
def objects(z): return {n: z.read(n) for n in z.namelist() if n.endswith(".xml") or n.endswith(".xsd")}

AI_SEEN = []
def fake_ai():
    """An OpenAI-compatible AI service, as vLLM or Ollama serve, for the AI skill tests."""
    import http.server, threading
    class H(http.server.BaseHTTPRequestHandler):
        def log_message(self, *a): pass
        def do_POST(self):
            body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
            AI_SEEN.append(body)
            user = body["messages"][-1]["content"]
            if isinstance(user, list): user = [p["text"] for p in user if p["type"] == "text"][-1]
            if "Draft a Papillon application plan" in body["messages"][0]["content"]:
                text = "{}" if user == "Invalid plan" else (ROOT / "tests/plan.json").read_text()
                if user == "Build the repair brief":
                    plan = json.loads(text)
                    plan.update(name="Workshop Desk", prefix="WDX", personas=[], questions=[], assumptions=[])
                    plan["processes"][0]["steps"] = [step for step in plan["processes"][0]["steps"] if step["type"] in ("start", "write")]
                    text = json.dumps(plan)
                if "Add a maintenance log" in user:
                    text = json.dumps(dict(name="Wrong", prefix="XX", personas=[], pages=[], processes=[],
                        records=[dict(name="Log", fields=[dict(name="title", type="Text"),
                            dict(name="areaId", type="Integer", references="WDX Area" if "WDX Job" in user else "RDX Area")])], questions=[], assumptions=[]))
                if "Track a shipment" in user:
                    text = json.dumps(dict(name="Shipping",prefix="SHP",personas=[],questions=[],assumptions=[],
                        records=[dict(name="Shipment",fields=[
                            dict(name="bay",type="Text",references="SHP Bay"),
                            dict(name="item",type="Text",references="SHP Item"),
                            dict(name="dock",type="Integer",references="SHP Dock")])],
                        processes=[dict(name="Dispatch",record="Shipment",steps=[
                            dict(name="Start",type="start"),dict(name="Store",type="write")])],
                        pages=[dict(name="Dispatch",type="form",target="Dispatch")]))
                if "Route part orders" in user:
                    text = json.dumps(dict(name="Wrong", prefix="XX", personas=[], pages=[], questions=[], assumptions=[],
                        records=[dict(name="Order", fields=[dict(name="partId", type="Integer", references="DP Catalog")])],
                        processes=[dict(name="Order Part", record="Order", steps=[
                            dict(name="Submit", type="start"), dict(name="Inspect", type="task", persona="DP Users"),
                            dict(name="Save", type="write")])]))
                if "Review the brief" in user:
                    plan = json.loads(user.split("Current plan:\n")[1].split("\nRevision request:")[0])
                    plan["records"][1]["fields"][0]["name"] = "summary"
                    plan["records"][1]["fields"].pop()
                    plan["records"][0]["fields"].append(dict(name="owner",type="Text"))
                    plan["pages"].pop()
                    plan["questions"] = ["Who signs?"]
                    text = json.dumps(plan)
                if "Revise it" in user:
                    text = text.replace("RDX","invalid prefix").replace("Repair Desk","Wrong name").replace('"persona":"Reviewers"', '"persona":"Unknown"')
            elif "You write expressions for Papillon" in body["messages"][0]["content"]:
                text = "```sail\na!textField(\n  label: \"Name\"\n)\n```"
            elif "Extract the invoice details" in user:
                text = json.dumps({"supplier": "Juniper Paper", "reference": "JP-042", "total": "645.00"})
            else: text = json.dumps({"category": "Roof", "summary": "about " + user[-11:], "ignored": "rule!DEE_Twice(1)"}) if body.get("response_format") else "Plain answer to: " + user
            data = json.dumps({"model": body["model"], "choices": [{"message": {"content": text}, "finish_reason": "length" if user == "Truncate plan" else "stop"}], "usage": {"prompt_tokens": 40, "completion_tokens": 9}}).encode()
            self.send_response(200); self.send_header("Content-Type", "application/json"); self.send_header("Content-Length", str(len(data))); self.end_headers(); self.wfile.write(data)
    srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), H)
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    return f"http://127.0.0.1:{srv.server_port}/v1"

def exercise_imported_definitions(adm, dev):
    import xml.etree.ElementTree as ET
    section("Imported settings survive Workbench edits and export")
    studio = "/suite/api/studio/"
    def ship(path, xml):
        buf = io.BytesIO()
        with zipfile.ZipFile(buf, "w") as z: z.writestr(path, xml)
        code, r = dev.form(DEP+"/deployments", {"name":"Settings", "packageFileName":"defs.zip"}, [("defs.zip", buf.getvalue())])
        assert code == 200, r
        result = wait_for(dev, "deployments", r["uuid"])
        assert result["status"] == "COMPLETED", result
    def save(uid, folder, **changes):
        path = studio+"objects/"+enc(uid)
        code, obj = adm("GET", path)
        assert code == 200, obj
        code, r = adm("PUT", path, dict(version=obj["version"], **changes))
        assert code == 200, r
        code, data, _ = adm.raw("GET", studio+"export?ids="+enc(uid))
        assert code == 200, data[:300]
        with zipfile.ZipFile(io.BytesIO(data)) as z:
            return ET.fromstring(next(data for path, data in objects(z).items() if path.startswith(folder+"/")))
    ty = "{urn:settings}Bin"
    ship("datatype/bin.xsd", """<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema" targetNamespace="urn:settings">
      <xs:complexType name="Bin"><xs:sequence>
        <xs:element name="id" type="xs:int"><xs:annotation><xs:appinfo source="appian.jpa">@Id</xs:appinfo></xs:annotation></xs:element>
        <xs:element name="qty" type="xs:int" unit="kg"/>
      </xs:sequence></xs:complexType></xs:schema>""")
    xml = save(ty, "datatype", lists=dict(fields=[dict(name="id", type="Integer", key=True),
        dict(name="weight", originalName="qty", type="Decimal")]))
    field = xml.find(".//{*}element[@name='weight']")
    eq("renamed field keeps units", (field.get("type"), field.get("unit")), ("xs:double", "kg"))

    store = "97b6a09b-b1b9-457f-a09f-d0432ac6b612"
    entity = "dca45601-850e-4fb9-8881-5079349494cc"
    ship(f"dataStore/{store}.xml", f"""<dataStoreHaul><dataStore><uuid>{store}</uuid><name>Bins</name>
      <dataSourceKey>jdbc/Papillon</dataSourceKey><entities flag="keep">
        <entity><uuid>{entity}</uuid><name>Bins<hint/></name><type>{ty}</type><mapping/></entity>
      </entities></dataStore></dataStoreHaul>""")
    xml = save(store, "dataStore", lists=dict(entities=[dict(uuid=entity, name="Boxes", type=ty)]))
    entities = xml.find("dataStore/entities")
    check("entity keeps mappings", entities.get("flag") == "keep" and entities.findtext("entity/name") == "Boxes"
          and entities.find("entity/name/hint") is not None and entities.find("entity/mapping") is not None, ET.tostring(xml))

    portal = "ce740a62-19ac-45ec-ac95-858acfd4855b"
    code, face = adm("POST", studio+"objects", dict(kind="interface", name="SET_Bins"))
    assert code == 200, face
    target = face["uuid"]
    ship(f"portal/{portal}.xml", f"""<portalHaul xmlns:a="http://www.appian.com/ae/types/2009">
      <portal a:uuid="{portal}" name="Bins" mode="keep"><a:urlStub>settings-bins</a:urlStub><theme/>
        <a:pages><a:page flag="p"><a:name>Bins</a:name><a:url>bins</a:url><a:interface a:uuid="{target}"/><badge/></a:page></a:pages>
      </portal><history/></portalHaul>""")
    xml = save(portal, "portal", portal=dict(pages=[dict(name="Boxes", url="boxes", originalUrl="bins", target=target),
        dict(name="More", url="more", target=target)]))
    page = xml.find("portal/{*}pages/{*}page[@flag='p']")
    check("portal and renamed page keep settings", xml.find("portal").get("mode") == "keep" and xml.find("portal/theme") is not None
          and xml.find("history") is not None and page is not None and page.findtext("{*}url") == "boxes" and page.find("badge") is not None, ET.tostring(xml))

    for uid, invalid in [(ty, dict(lists=dict(fields=[dict(name="bad name", type="Text")]))),
                         (store, dict(lists=dict(entities=[dict(name="bad name", type=ty)]))),
                         (portal, dict(portal=dict(urlStub="BAD!")))]:
        path = studio+"objects/"+enc(uid)
        before = adm.raw("GET", path+"/xml")[1]
        version = adm("GET", path)[1]["version"]
        status, _ = adm("PUT", path, dict(version=version, **invalid))
        check("rejected edit leaves "+uid+" unchanged", status == 400 and adm.raw("GET", path+"/xml")[1] == before
              and adm("GET", path)[1]["version"] == version)

def exercise_merges(b, admin):
    import merge_walk
    section("Two Workbench editors on different nodes")
    result = b.cli("user", "add", "other", "--role", "admin", "--password-stdin", stdin="second console pw 2\n")
    assert result.returncode == 0, result.stderr
    key = b.cli("key", "add", "merge-walk", "--user", "other")
    other = Client(b, key=re.search(r"\S{30,}", key.stdout)[0])
    kinds, pairs, merged, conflicts = merge_walk.exercise(admin, other, race)
    eq(f"{kinds} kinds, {merged} merged and {conflicts} conflicts", merged + conflicts, pairs)

def exercise_insights(adm, viewer, user, ai, sql, sql_one):
    section("Process insights")
    studio = "/suite/api/studio/"
    def create(name):
        return adm("POST", studio+"objects", dict(kind="processModel",name=name))[1]["uuid"]
    m, hidden = create("Process report sample"), create("Other activity")
    path = studio+"objects/"+m
    args = {"from":"2031-02-01","to":"2031-02-02","models":[m]}
    def report(client=adm,node=None,**changes):
        return client("POST",studio+"insights",{**args,**changes},node=node)
    eq("ordinary accounts cannot report",report(user)[0],403)
    eq("private model excluded",report(viewer)[0],404)
    before = len(AI_SEEN)
    eq("an explanation cannot bypass model security",report(viewer,node=ai,explain=True)[0],404)
    eq("denied explanation never sent",len(AI_SEEN),before)
    eq("grant Viewer only",adm("PUT",path,dict(version=1,roles={"VIEWER":{"users":["dee"]}}))[0],200)
    eq("a hidden model cannot be mixed into a selection",report(viewer,models=[m,hidden])[0],404)
    eq("reject excessive range",report(to="2031-05-04")[0],400)
    eq("reject reversed dates",report(to="2031-01-31")[0],400)
    eq("AI is off",report(explain=True)[0],409)
    # Completion durations 10, 20, 30, 40 seconds. One began before the window.
    # Step 1 samples 2, 4, 6 s with waits 1, 2, 3 s. No times in the legacy archive.
    assert sql(f"""
        insert into pp_process(id,model,model_version,status,name,pvs,initiator,state,started_at,ended_at)
        select id,'{m}',1,status,'private-title','{{"note":"private-variable"}}','admin',data::jsonb,
            ts::timestamptz,ts::timestamptz+secs*interval '1 second' from (values
        (-321,'completed','{{"done":{{"1":2}},"visits":[[1,2000,1000],[1,4000,2000]],"paths":{{"0":{{"1":2}}}}}}','2031-02-01 00:00Z',10),
        (-322,'completed','{{"done":{{"1":1}},"visits":[[1,6000,3000]],"paths":{{"0":{{"1":1}}}}}}','2031-02-02 00:00Z',20),
        (-323,'completed','{{}}','2031-01-31 23:59:40Z',30),
        (-324,'active','{{"tokens":[{{"node":2,"id":5,"state":"task","waiting":1,"message":"private-token"}}]}}','2031-02-02 23:59Z',null),
        (-325,'completed','{{}}','2031-02-03 00:00Z',90)) v(id,status,data,ts,secs);
        insert into pp_process_archive(id,model,model_version,initiator,ended_at,summary) values
        (-326,'{m}',1,'admin','2031-02-02 00:00:40Z',
         '{{"status":"completed","startedAt":"2031-02-01T19:00:00-05:00","history":[[1,"completed","private-label"],[1,"completed","private-label"],[1,"error","private-error"]],"variables":{{"pin":"private-pin"}}}}');
        insert into pp_task(id,process,token,node,name,inputs,deadline) values
        (-321,-324,1,1,'private-task','{{}}',now()-interval '1 hour'),(-322,-324,2,1,'private-task','{{}}',null);
        insert into pp_task_assignee values (-321,'user','ana'),(-321,'group','inspectors'),(-322,'user','ana')""")
    eq("Monitor opens even with a nameless archive",adm("GET",studio+"monitor")[0],200)
    c, p = report()
    assert c == 200, p
    eq("independent daily starts and completions",[(len(d["started"]),len(d["completed"])) for d in p["days"]],[(1,2),(3,2)])
    check("no titles, task inputs, variables or log text","private-" not in json.dumps(p),p)
    eq("continuous median and p90", (p["cycle"]["median"],p["cycle"]["p90"]),(25,37))
    step = p["steps"][0]
    eq("archive counts and live timing samples",(step["count"],step["duration"]["n"],step["duration"]["mean"],round(step["duration"]["p90"],6)),(5,3,4,5.6))
    eq("wait figures",(step["wait"]["mean"],round(step["wait"]["p90"],6)),(2,2.8))
    eq("drill to repeated processes",sorted(p["runs"][i]["id"] for i in step["loops"]),["-321","-326"])
    eq("pending tokens have a separate age sample",(p["steps"][1]["open"]["count"],p["steps"][1]["age"]["n"],p["steps"][1]["duration"]),(1,1,None))
    eq("gateway traversals",p["paths"][0]["taken"]["count"],3)
    eq("task counts by user and group",[(x["id"],x["all"]["count"],x["overdue"]["count"]) for x in p["people"]],[("inspectors",1,1),("ana",2,1)])
    eq("shared tasks counted once in totals",(p["taskCount"],p["lateCount"]),(2,1))
    def ids(page, refs):
        return sorted(page["runs"][i]["id"] for i in refs)
    eq("manager sees path contributors",ids(p,p["paths"][0]["taken"]["runs"]),["-321","-322"])
    eq("manager sees overdue assignee process",ids(p,p["people"][1]["overdue"]["runs"]),["-324"])
    # An archive ending in range but started earlier uses a separate scan.
    assert sql(f"""insert into pp_process_archive(id,model,model_version,initiator,ended_at,summary)
        values (-327,'{m}',1,'admin','2031-02-01 00:00:01Z',
        '{{"status":"completed","startedAt":"2031-01-31T23:59:00Z"}}')""")
    c,v = report(viewer)
    assert c == 200, v
    eq("viewer gets no foreign run identifiers",v["runs"],[])
    eq("both foreign archives excluded from totals",v["cycle"]["n"],3)
    eq("viewer sees path totals only",v["paths"][0]["taken"],{"count":3,"runs":[]})
    eq("viewer sees only group totals",[(x["id"],x["overdue"]) for x in v["people"]],[("inspectors",{"count":1,"runs":[]})])
    eq("viewer gets no task references",(v["taskRuns"],v["lateRuns"]),([],[]))
    eq("viewer sees no step references",[(x["runs"],x["loops"],x["timed"],x["aged"],x["open"]["runs"]) for x in v["steps"]],[([],[],[],[],[])]*2)
    eq("viewer retains rework totals",(v["steps"][0]["loopCount"],v["steps"][0]["extra"]),(1,1))
    eq("live volume remains aggregate",(v["startedCount"],v["completedCount"],v["started"],v["completed"],v["measured"]),(3,3,[],[],[]))
    eq("daily figures also aggregate",[(d["startedCount"],d["completedCount"],d["started"],d["completed"]) for d in v["days"]],[(1,2,[],[]),(2,1,[],[])])
    assert sql("""update pp_process set initiator='DeE' where id in (-321,-324);
        update pp_process_archive set initiator='DeE' where id in (-326,-327)""")
    v = report(viewer)[1]
    eq("initiator sees both archive branches",ids(v,v["completed"]),["-321","-326","-327"])
    eq("mixed path retains total and own runs only", (v["paths"][0]["taken"]["count"],ids(v,v["paths"][0]["taken"]["runs"])),(3,["-321"]))
    eq("initiator sees own repeats",ids(v,v["steps"][0]["loops"]),["-321","-326"])
    eq("initiator sees own group drill but no individual workload",[(x["id"],ids(v,x["overdue"]["runs"])) for x in v["people"]],[("inspectors",["-324"])])
    eq("initiator sees own overdue process",ids(v,v["lateRuns"]),["-324"])
    assert sql("""insert into pp_archive_assignment values
        (-326,-321,'user','private-worker'),(-326,-321,'group','inspectors')""")
    v = report(viewer)[1]
    eq("archived shared task adds one to totals",(v["taskCount"],v["lateCount"]),(3,1))
    eq("initiator sees combined group counts only",[(a["id"],a["all"]["count"],a["open"]["count"]) for a in v["people"]],
       [("inspectors",2,1)])
    eq("group drill includes own archive",ids(v,v["people"][0]["all"]["runs"]),["-324","-326"])
    check("archived names stay private","private-worker" not in json.dumps(v))
    eq("repairer sees archived individual",report()[1]["people"][-1]["id"],"private-worker")
    assert sql("delete from pp_process_archive where id=-327")
    eq("grant model repair",adm("PUT",path,dict(version=2,roles={"ADMIN_OWNER":{"users":["admin","dee"]}}))[0],200)
    v = report(viewer)[1]
    eq("model manager sees all path contributors", ids(v,v["paths"][0]["taken"]["runs"]),["-321","-322"])
    eq("model manager sees individual workload",v["people"][1]["id"],"ana")
    eq("restore Viewer",adm("PUT",path,dict(version=3,roles={"VIEWER":{"users":["dee"]}}))[0],200)
    c,r = report(node=ai,explain=True,prompt="private-injection")
    check("metered explanation", c==200 and r.get("summary","").startswith("Plain answer"),r)
    prompt = json.loads(AI_SEEN[-1]["messages"][-1]["content"])
    def numeric(x):
        return x is None or isinstance(x,(float,int)) or isinstance(x,list) and all(map(numeric,x)) or isinstance(x,dict) and all(map(numeric,x.values()))
    check("AI receives only aggregates", numeric(prompt) and prompt["cycle"]["median"]==25 and "runs" not in str(prompt) and "private-" not in str(AI_SEEN[-1]),prompt)
    eq("AI audit reservation",sql_one("select count(*) from pp_audit where action='ai skill' and target='Process insights' and detail='asking'"),"1")
    eq("viewer can explain the visible totals",report(viewer,node=ai,explain=True)[0],200)
    prompt = json.loads(AI_SEEN[-1]["messages"][-1]["content"])
    eq("AI counts all visible starts and completions, including aggregate-only runs",(prompt["started"],prompt["completed"]),(4,4))
    for _ in range(2):
        eq("explanation within quota",report(node=ai,explain=True)[0],200)
    before = len(AI_SEEN)
    eq("AI quota checked before report validation",report(node=ai,explain=True,models=[])[0],429)
    eq("over quota explanation not sent",len(AI_SEEN),before)
    assert sql("""insert into pp_task(id,process,token,node,name,status,owner,inputs,created_at,completed_at)
        values (-323,-322,4,4,'private-task','completed','ana','{}','2031-02-02 00:00:00Z','2031-02-02 00:00:03Z')""")
    legacy = next(s for s in report(viewer)[1]["steps"] if s["node"]==4)
    eq("legacy task timestamps supply a wait sample",(legacy["count"],legacy["wait"]["mean"]),(1,3))
    assert sql(f"""delete from pp_process_archive where id=-326; delete from pp_process where id between -325 and -321;
        insert into pp_process(id,model,model_version,name,status,initiator,pvs,state,started_at)
        select -40000-i,'{m}',1,'','active','admin','{{}}','{{}}','2031-02-01 00:00Z' from generate_series(1,5001) i""")
    big_ = report()[1]
    eq("a big report counts every run and says its details are limited",(big_["startedCount"],len(big_["runs"]),big_["detailsLimited"]),(5001,5000,True))
    assert sql("delete from pp_process where id between -45001 and -40001")
    eq("empty range",report()[1]["runs"],[])


def exercise_windows_csv(adm, plugin_step, sql, sql_one):
    section("Windows CSV files")
    assert sql("create table appdata.csv_costs(id integer primary key, label text, cost numeric)")
    def load(doc, **extra):
        return plugin_step("ImportCSVToDatabase",dict(Document=f'todocument("{doc}")',TableName='"csv_costs"',**extra))
    def view(doc):
        return adm("GET",f"/suite/api/documents/{doc}?preview=sheet")[1]
    def read(expr):
        return adm("POST","/suite/api/studio/test",dict(expression=expr))
    def costs():
        return sql_one("select id,label,cost::float8 from appdata.csv_costs order by id")
    ambiguous = adm.upload("grouping.csv",b"id;label;cost\n1;First;5\n2;Second;1,234\n")
    bad = load(ambiguous)
    check("ambiguous amount stops the batch at the right cell",bad["status"]=="paused" and "Row 3, column 3" in str(bad) and "decimal" in str(bad),bad["status"])
    eq("no partial rows",costs(),"")
    legacy = adm.upload("old.csv","id;label;cost\r\n3;Café €;12,50\r\n".encode("cp1252"))
    eq("raw preview never declares legacy bytes to be UTF-8",adm.raw("GET",f"/suite/api/documents/{legacy}?preview=1")[0],400)
    eq("CSV downloads preserve bytes",adm.raw("GET",f"/suite/api/documents/{legacy}")[1],"id;label;cost\r\n3;Café €;12,50\r\n".encode("cp1252"))
    check("legacy preview gives save instructions","CSV UTF-8" in view(legacy).get("note",""))
    for call in ["readtextfromfile","readexcelsheet"]:
        c,r = read(f'{call}(todocument("{legacy}"))')
        check(call+" explains how to save",c==400 and "CSV UTF-8" in str(r),r)
    check("no guessed encoding on import","CSV UTF-8" in str(load(legacy)))
    eq("explicit Windows code page",load(legacy,Encoding='"Windows-1252"')["status"],"completed")
    doc = adm.upload("costs.csv",'sep=;\r\nid;label;cost\r\n4;"Café; ""A, B""";-1.234,50\r\n'.encode("utf-8-sig"))
    row = ["4",'Café; "A, B"',"-1.234,50"]
    eq("preview preserves the quoted text and the comma",view(doc).get("rows"),[["id","label","cost"],row])
    eq("sheet reads text",read(f'readexcelsheet(todocument("{doc}"),0,1).result[1].values')[1].get("value"),row)
    eq("paged sheet reads text",read(f'readexcelsheetpaging(todocument("{doc}"),0,a!pagingInfo(2,1)).data[1].values')[1].get("value"),row)
    eq("decimal commas on import",load(doc)["status"],"completed")
    eq("stored values",costs(),'3|Café €|12.5\n4|Café; "A, B"|-1234.5')


def exercise_excel_formats(client):
    book = io.BytesIO()
    with zipfile.ZipFile(book,"w",zipfile.ZIP_DEFLATED) as z:
        z.writestr("xl/workbook.xml", '<workbook xmlns:r="urn:rels"><sheets><sheet name="Log" r:id="r1"/></sheets><definedNames><definedName name="due">Log!$A$2</definedName></definedNames></workbook>')
        z.writestr("xl/_rels/workbook.xml.rels", '<Relationships><Relationship Id="r1" Target="worksheets/log.xml"/></Relationships>')
        z.writestr("xl/styles.xml", """<styleSheet><numFmts>
          <numFmt numFmtId="164" formatCode="yyyy-mm-dd hh:mm"/>
          <numFmt numFmtId="165" formatCode="0.0%"/></numFmts>
          <cellStyleXfs><xf numFmtId="9"/></cellStyleXfs>
          <cellXfs><xf/><xf numFmtId="164"/><xf numFmtId="165"/><xf numFmtId="4"/><xf numFmtId="14"/></cellXfs></styleSheet>""")
        z.writestr("xl/worksheets/log.xml", """<worksheet><sheetData>
          <row><c s="4"><v>61</v></c></row>
          <row><c s="1"><v>45292.5</v></c><c s="2" t="n"><f>1/8</f><v>0.125</v></c>
          <c s="3"><v>1234.5</v></c><c/><c s="1" t="str"><v>45292</v></c><c s="99"><v>12</v></c></row>
          </sheetData></worksheet>""")
    doc = 'todocument("'+client.upload("log.xlsx",book.getvalue())+'")'
    def read(expr):
        c,r = client("POST","/suite/api/studio/test",dict(expression=expr))
        assert c==200,r
        return r["value"]
    shown = ["2024-01-01 12:00","12.5%","1,234.50",None,"45292","12"]
    raw = ["45292.5","0.125","1234.5",None,"45292","12"]
    eq("display dates and numeric styles",read(f'readexcelsheet(excelDocument:{doc},sheetNumber:0).result'),
       [dict(values=["3/1/1900"]+[None]*5),dict(values=shown)])
    eq("styles survive paging",read(f'readexcelsheetpaging({doc},0,a!pagingInfo(2,1)).data[1].values'),shown)
    eq("named date",read(f'readexcelcellbyname({doc},"due")'),shown[0])
    eq("raw sheet",read(f'readexcelsheet({doc},0,1,0,"",false,true).result[1].values'),raw)
    eq("raw page",read(f'readexcelsheetpaging({doc},0,a!pagingInfo(2,1),0,"",false,true).data[1].values'),raw)
    eq("raw named date",read(f'readexcelcellbyname({doc},"due",0,true)'),raw[0])


def exercise_online_indexes(a, b, sql, sql_one):
    section("Concurrent process and task indexes")
    # Both nodes are stopped. Leave the schema fingerprint in place.
    indexes = ("pp_monitor_order","pp_task_open_newest","pp_task_open_priority","pp_task_open_deadline","pp_assignee_user","pp_assignee_group",
               "pp_quick_tasks","pp_job_due","pp_job_process","pp_task_handoffs",
               "pp_session_expires","pp_auth_state_expires","pp_api_key_expires","pp_bulk_expires","pp_ui_expires","pp_ui_done_expires")
    assert sql("drop index pp_monitor_order,pp_assignee_user,pp_assignee_group")
    oid = sql_one("select 'pp_task_open_newest'::regclass::oid")
    with ThreadPoolExecutor(2) as workers:
        # Keep a writer active so the build pauses before its first scan.
        workers.submit(sql, "begin; lock pp_process in row exclusive mode; select pg_sleep(45) /* index test writer */; rollback")
        writer = until(lambda: sql_one("select pid from pg_stat_activity where datname=current_database() and query like 'begin; lock pp_process%index test writer%' and wait_event='PgSleep'"))
        assert writer
        try:
            startup = workers.submit(a.cli, "start")
            builder = until(lambda: sql_one("select pid from pg_stat_progress_create_index where datname=current_database() and relid='pp_process'::regclass and command='CREATE INDEX CONCURRENTLY'"))
            assert builder
            def reported():
                return any("pp_monitor_order" in line and "waiting for writers" in line and f"blocking PIDs {{{writer}}}" in line
                           for line in (a.home/"logs/server.log").read_text().splitlines())
            check("the log names the index, wait phase and blocking writer",until(reported,10))
            check("another writer can continue",sql("begin; set local lock_timeout='1s'; insert into pp_process(id,model,model_version,name,status,pvs,state,initiator) values (-121,'test',1,'test','completed','{}','{}','admin'); rollback"))
            check("an older node is not held up by the build",sql("begin; set local statement_timeout='2s'; select pg_advisory_xact_lock(7271001); rollback"))
            assert sql_one(f"select pg_cancel_backend({builder})::text")=="true"
            check("interrupted build fails startup",startup.result().returncode!=0)
            eq("cancelled index is invalid",sql_one("select indisvalid::text from pg_index where indexrelid='pp_monitor_order'::regclass"),"false")
        finally:
            sql_one(f"select pg_cancel_backend({writer})")
    eq("two nodes recover together",race(a,b,lambda n: n.cli("start").returncode),[0,0])
    eq("valid index retained",sql_one("select 'pp_task_open_newest'::regclass::oid"),oid)
    eq("all online indexes valid",sql_one(f"select count(*) from pg_index where indisvalid and indexrelid::regclass::text in {indexes}"),str(len(indexes)))

def exercise_presets(adm, ben, b):
    section("Saved grid filters")
    path = "/suite/api/grids/filters"
    scope = dict(username="ben", grid='[true,[["region",null,false]]]')
    preset = dict(name="East", search="alpha", filters={"region":["e"]}, default=True)
    save = dict(scope, previous=[], presets=[preset])
    eq("new grid", ben("POST",path,scope), (200,[]))
    many = dict(scope,grid=json.dumps([True,[[f"{i:036}","list",False] for i in range(60)]]))
    eq("a grid with many filters",ben("POST",path,many),(200,[]))
    eq("import browser filters", ben("POST",path,save), (200,[preset]))
    eq("another node reads the default", ben("POST",path,scope,node=b), (200,[preset]))
    eq("other account cannot read", adm("POST",path,scope)[0], 403)
    eq("other account cannot write", adm("POST",path,save)[0], 403)
    eq("same grid separate account", adm("POST",path,dict(scope,username="admin")), (200,[]))
    eq("stale edits rejected", ben("POST",path,save,node=b)[0], 409)
    for label,rows in [("too many",[dict(preset,name=str(i),default=False) for i in range(11)]),
                       ("too large",[dict(preset,search="x"*32769)]),
                       ("duplicate name",[preset,dict(preset,default=False)]),
                       ("two defaults",[preset,dict(preset,name="West")]),
                       ("invalid choices",[dict(preset,filters={"region":[1]})])]:
        eq(label,ben("POST",path,dict(save,previous=[preset],presets=rows))[0],400)
    eq("delete from second device",ben("POST",path,dict(scope,previous=[preset],presets=[]),node=b),(200,[]))
    eq("deleted across nodes",ben("POST",path,scope),(200,[]))
    results = race(ben.node,b,lambda n: ben("POST",path,save,node=n)[0])
    eq("two first saves cannot overwrite each other",sorted(results),[200,409])
    eq("clear raced grid",ben("POST",path,dict(scope,previous=[preset],presets=[])),(200,[]))

def exercise_grid_guidance(client, app):
    studio = "/suite/api/studio/"
    def create(kind, name, expression):
        c,o = client("POST",studio+"objects",dict(app=app,kind=kind,name=name,expression=expression))
        assert c==200,o
        return o["uuid"]
    lookup = create("rule","GS_Lookup","a!queryRecordType(recordType: 1)")
    create("rule","GS_Indirect","rule!GS_Lookup()")
    grid = """a!gridField(data: a!queryRecordType(), columns: {
      a!gridColumn(value: a!forEach(items: {1,2}, expression:
        a!queryEntity().data)),
      a!gridColumn(label: "é", value: rule!GS_Indirect()),
      a!gridColumn(value: rule!GS_Indirect())
    })"""
    uid = create("interface","GS_Grid",grid)
    def warnings():
        result = client("GET",studio+"health?object="+uid)[1]
        return [f for f in result["findings"] if f["group"]=="Performance"]
    rows = warnings()
    eq("guidance identifies the caller and each grid line",[(f["name"],f["uuid"],f["text"].split(" (line ")[-1]) for f in rows],
       [("GS_Grid",uid,str(n)+")") for n in (3,4,5)])
    check("one warning for a query in both loop and column",len(rows)==3 and "loop" in rows[0]["text"] and all("grid row" in f["text"] for f in rows),rows)
    c,r = client("PUT",studio+"objects/"+lookup,dict(version=1,change=dict(expression="1")))
    assert c==200,r
    eq("changing a dependency clears both indirect warnings",len(warnings()),1)


def exercise_model_functions(adm, dee, sql, sql_one):
    section("Expression functions on records, groups and process models")
    studio = "/suite/api/studio/"
    def create(kind, name, **inputs):
        c, obj = adm("POST", studio+"objects", dict(kind=kind, name=name, **inputs))
        assert c == 200, obj
        return obj["uuid"]
    def test(expression, who=adm):
        return who("POST", studio+"test", dict(expression=expression))
    def value(expression, who=adm):
        c, r = test(expression, who)
        assert c == 200, r
        return r["value"]
    create("datatype", "BFR_Crate", fields=[dict(name="id", type="Integer", key=True), dict(name="label", type="Text")])
    eq("read typed XML", value('torecord("<Crate><id>7</id></Crate>",type!BFR_Crate()).id'), 7)
    eq("XML type reference", value('torecord(type:type!BFR_Crate,xml:"<Crate><label>A&amp;B</label></Crate>").label'), "A&B")
    eq("reject repeated XML scalar", test('torecord("<Crate><id>3</id><id>4</id></Crate>",type!BFR_Crate())')[0], 400)
    eq("reject malformed XML", test('torecord("<Crate>",type!BFR_Crate())')[0], 400)
    eq("reject partially numeric XML", test('torecord("<Crate><id>7x</id></Crate>",type!BFR_Crate())')[0], 400)
    eq("current locale", value("userlocale()"), value("userlocale(loggedInUser())"))
    eq("other user's locale", value('userlocale("dee")'), (sql_one("select locale from pp_user where username='dee'") or "en_US").replace("-", "_"))
    kind = create("groupType", "BFR Districts")
    west = create("group", "BFR West", groupType=kind)
    create("group", "BFR East", groupType=kind)
    eq("descending group page", value(f'group(a!groupsByType("{kind}",a!pagingInfo(1,1,a!sortInfo("groupName",false))).data[1],"name")'), "BFR West")
    eq("empty group page still counts groups", value(f'a!groupsByType("{kind}",a!pagingInfo(1,0)).totalCount'), 2)
    eq("groups page in name order", value(f'group(a!groupsByType("{kind}",a!pagingInfo(2,1)).data[1],"name")'), "BFR West")
    eq("group page bound", test(f'a!groupsByType("{kind}",a!pagingInfo(1,10001))')[0], 400)
    assert sql("""create table appdata.bfr_boxes(id integer primary key, units integer);
        insert into appdata.bfr_boxes values(1,4);
        insert into appdata.bfr_boxes select i, i from generate_series(1001,2300) i""")
    fields = adm("GET",studio+"tables/bfr_boxes")[1]
    rt = create("recordType","BFR Boxes",table="bfr_boxes",importTable=True,fields=fields)
    path = studio+"objects/"+rt
    source = adm("GET",path)[1]
    ref = "'recordType!BFR Boxes.fields.units'"
    custom = [dict(name="twice",type="Integer",custom=True,expr=f"a!customFieldMultiply(value:{{{ref},2}})"),
              dict(name="plusYear",type="Integer",custom=True,expr=f"a!customFieldSum({{{ref},year(today())}})")]
    # Four units times three, less two, divided by two, plus one day.
    def label(day):
        return f"""a!customFieldMatch(value:{ref},
            whenTrue:a!customFieldLogicalExpression("AND",{{
                a!customFieldCondition(fv!value,">",0),a!customFieldCondition({ref},"not null")}}),
            then:a!customFieldConcat({{"Box ",a!customFieldSum({{
                a!customFieldDivide(a!customFieldSubtract(a!customFieldMultiply({{a!customFieldDefaultValue({ref},0),3}}),2),2),
                a!customFieldDateDiff({day},{day}+1,"DAY")}})}}),default:"empty")"""
    custom.extend([dict(name="savedLabel",type="Text",custom=True,expr=label("date(2028,2,28)")),
                   dict(name="liveLabel",type="Text",custom=True,expr=label("today()"))])
    c, r = adm("PUT",path,dict(version=source["version"],lists=dict(fields=source["data"]["fields"]+custom)))
    assert c == 200, r
    check("saved calculation", until(lambda: sql_one("select cf_twice from appdata.bfr_boxes where id=1") == "8"))
    check("saved for every row, over several batches", until(lambda: sql_one("select count(*) from appdata.bfr_boxes where cf_twice=units*2") == "1301", 60), (sql_one("select count(*) from appdata.bfr_boxes where cf_twice=units*2"), sql_one("select string_agg(kind||' '||coalesce(error,''),'; ') from pp_job where kind='recalc'")))
    assert sql("delete from appdata.bfr_boxes where id>1")
    eq("nested saved calculation",sql_one("select cf_savedlabel from appdata.bfr_boxes"),"Box 6")
    assert sql("update appdata.bfr_boxes set units=5")
    x = Screen(adm, kind="preview", expression="""a!localVariables(local!out,{a!textField(label:"Out",value:local!out,readOnly:true),a!buttonWidget(label:"Sync",
        saveInto:a!syncRecords(recordType:'recordType!BFR Boxes',identifiers:{1,77},onSuccess:a!save(local!out,fv!recordsUpdated[1].twice)))})""")
    assert x.send("Sync")[0] == 200
    eq("syncing works out saved fields again", (str(find(x.ui, labelled("Out"))["value"]), sql_one("select cf_twice from appdata.bfr_boxes")), ("10", "10"))
    assert sql("update appdata.bfr_boxes set units=4,cf_twice=8")
    assert sql("update appdata.bfr_boxes set cf_plusyear=0,cf_livelabel='old'")
    eq("nested live calculation",value("a!queryRecordByIdentifier(recordType:'recordType!BFR Boxes',identifier:1).liveLabel"),"Box 6")
    eq("live calculation",value("a!queryRecordByIdentifier(recordType:'recordType!BFR Boxes',identifier:1).plusYear"), time.gmtime().tm_year+4)
    now = time.gmtime().tm_year
    assert sql("insert into appdata.bfr_boxes(id,units,cf_plusyear) values(2,9,0),(3,1,99999)")
    boxes = lambda more: value(f"a!queryRecordType(recordType:'recordType!BFR Boxes',{more}).data.id")
    year = "'recordType!BFR Boxes.fields.plusYear'"
    eq("filter on a live field", boxes(f'filters:a!queryFilter({year},">",{now+3}),pagingInfo:a!pagingInfo(1,10,a!sortInfo({year},false))'), [2,1])
    eq("sort and page by a live field", [value(f"a!queryRecordType(recordType:'recordType!BFR Boxes',pagingInfo:a!pagingInfo({i},1,a!sortInfo({year},true))).data[1].id") for i in (1,2,3)], [3,1,2])
    eq("group by a live field", value(f"""a!queryRecordType(recordType:'recordType!BFR Boxes',fields:a!aggregationFields(
        groupings:a!grouping({year},"y"),measures:a!measure(function:"COUNT",field:'recordType!BFR Boxes.fields.id',alias:"n")),
        pagingInfo:a!pagingInfo(1,10,a!sortInfo("y",true))).data.y"""), [now+1,now+4,now+9])
    assert sql("delete from appdata.bfr_boxes where id>1")
    eq("reader preserves snapshot",sql_one("select cf_plusyear from appdata.bfr_boxes"),"0")
    eq("readable record field",value(f"a!doesUserHaveAccess({ref})"),True)
    eq("record field sorts break ties before paging", value(f"""todatasubset(
        {{a!map(units:2,id:1),a!map(units:1,id:2),a!map(units:1,id:3)}},
        a!pagingInfo(1,1,{{a!sortInfo({ref},true),a!sortInfo('recordType!BFR Boxes.fields.id',false)}})
    ).data[1].id"""),3)
    obj = adm("GET",path)[1]
    units = next(f["uuid"] for f in obj["data"]["fields"] if f["name"]=="units")
    c,r = adm("PUT",path,dict(version=obj["version"],roles={"record_type_viewer":{"users":["dee"]}},lists=dict(fieldSecurity={units:[west]})))
    assert c == 200, r
    eq("visible key",value("a!doesUserHaveAccess('recordType!BFR Boxes.fields.id')",dee),True)
    eq("one hidden field denies the set",value(f"a!doesUserHaveAccess({{'recordType!BFR Boxes.fields.id',{ref}}})",dee),False)
    assert sql("insert into appdata.bfr_boxes(id,units) values (45,1),(6,45)")
    def found(fields, words):
        x = Screen(dee, kind="preview", expression=f"""a!gridField(data:'recordType!BFR Boxes',showSearchBox:true,searchFields:{{{fields}}},
            columns:a!gridColumn(label:"ID",value:fv!row['recordType!BFR Boxes.fields.id']))""")
        assert x.status == 200, x.r
        c, r = dee("POST", "/suite/api/event", dict(screen=x.r["screen"],revision=0,id=x.ui["#id"],grid=dict(search=words)))
        assert c == 200, r
        return r["ui"]["totalCount"]
    ident = "'recordType!BFR Boxes.fields.id'"
    eq("a grid search leaves out fields this person can't see", (found(f"{ident},{ref}", "45"), found(ref, "45")), (1, 0))
    assert sql("delete from appdata.bfr_boxes where id in (45,6)")
    model = create("processModel", "BFR Review")
    child = create("processModel", "BFR Subreview")
    path = studio+"objects/"+model
    assert adm("PUT",path,dict(version=1,roles={"VIEWER":{"users":["dee"]}}))[0]==200
    assert sql(f"""insert into pp_process(id,model,model_version,name,status,pvs,state,initiator)
        values(-778,'{model}',1,'Review','completed','{{}}','{{}}','admin');
        insert into pp_process(id,model,model_version,name,status,pvs,state,initiator,parent)
        values(-779,'{child}',1,'Child','completed','{{}}','{{}}','admin',-778);
        insert into pp_task(process,token,node,name,status,inputs,created_at,completed_at,deadline)
        values(-778,1,1,'Check','completed','{{}}','2024-01-01','2024-01-03','2024-01-02'),
              (-778,2,2,'Sign','completed','{{}}','2024-01-01','2024-01-02',null)""")
    try:
        for call, expected in [
            (f'numprocessesforprocessmodelforstatus(status:"completed",processModelId:"{model}")',1),
            (f'numtasksforprocessmodelforstatus("{model}","completed")',2),
            (f'numontimetasksforprocessmodel("{model}")',1),
            (f'numoverduetasksforprocessmodel("{model}")',1),
            (f'averagetaskcompletiontimeforprocessmodel("{model}")',1.5)]:
            eq(call+" as model administrator",value(call),expected)
            eq(call+" denied without instance access",test(call,dee)[0],400)
        count = f'numprocessesforprocessmodelforstatus("{model}","completed",true)'
        eq("include visible child",value(count),2)
        assert adm("PUT",path,dict(version=2,roles={"ADMIN_OWNER":{"users":["admin","dee"]}}))[0]==200
        eq("exclude child without instance access",value(count,dee),1)
    finally:
        assert sql("delete from pp_process where id in (-778,-779)")

def exercise_record_designer(dee, ben, sql, sql_one):
    import hashlib
    section("Record designer, lookup choices, preview writes and related columns")
    studio = "/suite/api/studio/"
    c, app = dee("POST", studio+"apps", {"name":"Service desk", "prefix":"SDX", "generate":True})
    assert c == 200, app
    fields = [dict(name="id", type="Integer", key=True)] + [
        dict(name=n, type=t) for n,t in [("title","Text"),("cost","Decimal"),("due","Date"),
            ("scheduled","DateTime"),("opens","Time"),("active","Boolean"),("owner","User")]]
    c, obj = dee("POST", studio+"objects", dict(app=app["uuid"], kind="recordType", name="SDX Ticket", table="sdx_ticket", fields=fields))
    assert c == 200, obj
    rt = obj["uuid"]
    path = studio+"objects/"+rt
    def current(): return dee("GET",path)[1]
    def save(**kw):
        c,r = dee("PUT",path,dict(version=current()["version"], **kw))
        assert c == 200, r
    def generate(values, **kw):
        spec = dict(name="priority",label="Priority",recordType="SDX Priority",values=values)
        spec.update(kw)
        return dee("POST",path+"/generate",dict(version=current()["version"],lookup=spec))
    def preview(action, who=dee, **kw):
        return who("POST",path+"/preview",dict(action=action,version=current()["version"],**kw))
    def count(): return sql_one("select count(*) from appdata.sdx_ticket")
    eq("ordinary users cannot generate sample data",preview("sample",ben,count=2)[0],403)
    eq("ordinary users cannot add preview rows",preview("add",ben,row={"title":"X"})[0],403)
    eq("duplicate choices refused",generate(["High"," high "])[0],400)
    eq("no partial lookup",sql_one("select count(*) from pp_object where name='SDX Priority'"),"0")
    # A collision in the last step must roll back the new object, DDL and data.
    save(lists=dict(filters=[dict(name="priority",field=current()["data"]["fields"][1]["uuid"],label="Existing")]))
    before = current()
    eq("conflicting filter aborts lookup",generate(["High","Low"])[0],400)
    eq("no leftover lookup table",sql_one("select to_regclass('appdata.sdx_ticket_priority') is null"),"t")
    eq("no partial revision",current()["version"],before["version"])
    save(lists=dict(filters=[]))
    c,r = generate(["High","Low"])
    assert c == 200, r
    related = studio+"objects/"+r["lookup"]
    data = current()["data"]
    rel = data["relationships"][0]
    eq("lookup mapped by key",(rel["type"],rel["from"],rel["target"]),("MANY_TO_ONE",data["fields"][-1]["uuid"],r["lookup"]))
    eq("lookup seeded",sql_one("select string_agg(title,',' order by id) from appdata.sdx_ticket_priority"),"High,Low")
    check("filter follows relationship",data["filters"][0]["field"].startswith(rel["uuid"]+"/"))
    eq("existing table cannot become a new lookup",generate(["Replace"],recordType="SDX Other")[0],400)
    assert sql("alter table appdata.sdx_ticket alter column title set not null")
    calculated = dict(name="doubleCost", type="Decimal", custom=True, expr="rv!record['recordType!SDX Ticket.fields.cost'] * 2")
    save(lists=dict(events=True,fields=data["fields"]+[calculated]))
    eq("stale model cannot generate",dee("POST",path+"/preview",dict(action="sample",version=1,count=1))[0],409)
    eq("required field",preview("form")[1]["required"],["title"])
    for row in [{"title":"wrong","doubleCost":99},{"cost":7},{"title":"wrong","id":9},{"title":"wrong","cost":"8x"},{"title":"wrong","active":"nope"},
                {"title":"wrong","due":"2026-02-29"},{"title":"wrong","priorityId":999}]:
        eq("invalid preview row refused",preview("add",row=row)[0],400)
    for n in [0,101,1.5]: eq("invalid sample count refused",preview("sample",count=n)[0],400)
    eq("rejections leave table empty",count(),"0")
    c,r = preview("sample",count=2)
    check("generate on empty table",c==200 and r.get("inserted")==2,r)
    eq("typed samples with real keys",sql_one("""select count(distinct p.title) from appdata.sdx_ticket t
        join appdata.sdx_ticket_priority p on t.priorityid=p.id
        where t.owner='dee' and cost>0 and due is not null and scheduled is not null and opens is not null and active is not null"""),"2")
    eq("nonempty requires confirmation",preview("sample",count=2)[1],{"confirmationRequired":True})
    eq("cancel leaves both rows",count(),"2")
    eq("confirmed append",preview("sample",count=1,confirmed=True)[1],{"inserted":1})
    row = dict(title="Pump",priorityId=2,cost="18.50",active="false",due="2028-02-29",opens="09:15",scheduled="2028-02-29T13:25")
    c,r = preview("add",row=row)
    check("manual preview insert",c==200 and r.get("inserted")==1,r)
    eq("actual typed values",sql_one("select priorityid,cost,active,due,opens,scheduled from appdata.sdx_ticket where title='Pump'"),"2|18.5|f|2028-02-29|09:15:00|2028-02-29 13:25:00")
    eq("calculated on write",sql_one("select cf_doublecost from appdata.sdx_ticket where title='Pump'"),"37")
    events = "pp_events_"+hashlib.sha256(rt.encode()).hexdigest()[:40]
    eq("preview creation history",sql_one(f"select count(*) from {events} where actor='dee' and operation='Created'"),"4")
    col = "'recordType!SDX Ticket.relationships.priority.fields.title'"
    expr = f"""a!gridField(data: 'recordType!SDX Ticket', columns: {{
        a!gridColumn(label: "Urgency", value: fv!row[{col}], sortField: {col}, width: "NARROW", align: "END"),
        a!gridColumn(label: "Ticket", value: a!richTextDisplayField(value: a!richTextItem(
          text: fv!row['recordType!SDX Ticket.fields.title'], link: a!recordLink(recordType: 'recordType!SDX Ticket', identifier: fv!identifier))))
    }})"""
    save(change={"fields":{"listViewTemplateExpr":expr}})
    check("related expression round trip",col in current()["data"]["listExpr"])
    x = Screen(dee,kind="recordList",type=rt)
    grid = find(x.ui,lambda v:"filterChoices" in v)
    assert grid,x.r
    f = grid["filterChoices"][0]
    eq("lookup labels in filter",[v["label"] for v in f["options"]],["High","Low"])
    check("list shows relationship values and links","Pump" in x.text() and "recordLink" in x.text() and "NARROW" in x.text(),grid)
    c,r = dee("POST","/suite/api/event",dict(screen=x.r["screen"],revision=x.r.get("revision",0),id=grid["#id"],grid={"filters":{f["id"]:["High"]}}))
    assert c==200,r
    g = find(r["ui"],lambda v:"filterChoices" in v)
    eq("filter selects matching parents",g["totalCount"],2)
    check("low priority excluded","Pump" not in json.dumps(g))
    eq("lookup label is plain text",f["label"],"Priority")
    save(roles={"record_type_viewer":{"users":["ben"]}})
    limited = Screen(ben,kind="recordList",type=rt)
    check("parent viewer sees tickets",limited.status==200 and "Pump" in limited.text(),limited.r)
    check("no related values without target access", "Low" not in limited.text() and "High" not in limited.text(),limited.ui)
    reverse = dict(name="tickets",type="ONE_TO_MANY",target=rt,**{"from":rel["to"],"to":rel["from"]})
    titles = "'recordType!SDX Priority.relationships.tickets.fields.title'"
    reverse_grid = f'a!gridField(columns: {{a!gridColumn(label: "Tickets", value: fv!row[{titles}], sortField: {titles})}})'
    c,r = dee("PUT",related,dict(version=1,lists=dict(relationships=[reverse]),change={"fields":{"listViewTemplateExpr":reverse_grid}}))
    assert c==200,r
    children = Screen(dee,kind="recordList",type=rel["target"])
    check("to-many column includes child values","Pump" in children.text(),children.r)
    nested = "'recordType!SDX Priority.relationships.tickets.relationships.priority.fields.title'"
    grid = f"""a!gridField(columns: {{
        a!gridColumn(label: "Nested", value: fv!row[{nested}], sortField: {nested}),
        a!gridColumn(label: "Computed", value: "Band data: " & upper(fv!row['recordType!SDX Priority.fields.title']))
    }})"""
    c,r = dee("PUT",related,dict(version=2,change={"fields":{"listViewTemplateExpr":grid}}))
    assert c==200,r
    reopened = dee("GET",related)[1]["data"]
    check("nested and computed list round trip",nested in reopened["listExpr"] and "upper(" in reopened["listExpr"])
    urn = "urn:appian:record-field:v1:" + "/".join([rel["target"],reopened["relationships"][0]["uuid"],rel["uuid"],reopened["fields"][1]["uuid"]])
    check("nested column stored as a field URN",urn in sql_one(f"select xml from pp_object where uuid='{rel['target']}'"))
    rows = Screen(dee,kind="recordList",type=rel["target"])
    check("nested and computed values render","Band data: LOW" in rows.text() and "Low" in rows.text(),rows.r)
    c,r = dee("PUT",related,dict(version=3,change={"fields":{"listViewTemplateExpr":reverse_grid}}))
    assert c==200,r
    c,r = dee("PUT",related,dict(version=4,lists=dict(rowSecurity=[dict(everyone=True,expr="""a!queryFilter(field: 'recordType!SDX Priority.fields.title', operator: "=", value: "High")""")])))
    assert c==200,r
    eq("picker hides inaccessible choices",preview("form")[1]["choices"]["priorityId"],[dict(value=1,label="High")])
    eq("hidden choice refused",preview("add",row=row)[0],400)
    save(lists=dict(rowSecurity=[dict(everyone=True,expr="""a!queryFilter(field: 'recordType!SDX Ticket.fields.title', operator: "=", value: "Visible")""")]))
    eq("hidden rows still require confirmation",preview("sample",count=1)[1],{"confirmationRequired":True})
    eq("invisible insert rolled back",preview("add",row=dict(title="Private"))[0],403)
    eq("invisible batch rolled back",preview("sample",count=3,confirmed=True)[0],403)
    eq("rejected writes leave history unchanged",sql_one(f"select count(*) from {events}"),"4")
    eq("audit excludes failures and cancellation",sql_one(f"select count(*) from pp_audit where username='dee' and target='{rt}' and action in ('record.add','record.sample')"),"3")
    eq("row rule permits matching insert",preview("add",row=dict(title="Visible"))[0],200)
    eq("exactly five stored",count(),"5")
    check("to-many column hides restricted children","Pump" not in Screen(dee,kind="recordList",type=rel["target"]).text())


def exercise_starter(a, b, sql, sql_one, designer):
    section("Kestrel course starter")
    # A collision on the final CREATE must leave even the first object and table absent.
    assert sql("create table appdata.kc_visit (keep text); insert into appdata.kc_visit values ('mine')")
    bad = a.cli("starter", "install")
    check("refuse an existing visit table without issuing credentials", bad.returncode and not bad.stdout, bad.stderr)
    eq("keep the original table", sql_one("select keep from appdata.kc_visit"), "mine")
    eq("roll back the design, accounts and fleet", sql_one("""select
        (select count(*) from pp_object where name='Kestrel Cycleworks'),
        (select count(*) from pp_user where username='kc_iona'), to_regclass('appdata.kc_cycle')"""), "0|0|")
    assert sql("drop table appdata.kc_visit")
    runs = race(a, b, lambda node: node.cli("starter", "install"))
    assert check("exactly one node installs the starter", sum(r.returncode == 0 for r in runs) == 1,
                 [r.stderr for r in runs])
    r, other = sorted(runs, key=lambda x: x.returncode != 0)
    check("the other node issues no passwords", "already exists" in other.stderr and not other.stdout)
    report = a.cli("starter", "check")
    eq("check the fresh starter", report.returncode, 0)
    eq("all ten labs still missing", re.findall(r"^Lab (\d+) · Missing", report.stdout, re.M), list(map(str, range(1, 11))))
    eq("default checks all labs", b.cli("starter", "check", "--all").stdout, report.stdout)
    single = a.cli("starter", "check", "--lab", "4", PAPILLON_UI_TERMINOLOGY="industry")
    check("single lab in industry mode", single.stdout.startswith(designer["industry"] + " · Wheel Desk") and
          re.findall(r"^Lab (\d+)", single.stdout, re.M) == ["4"] and "WD Visit.cycle_id" in single.stdout, single)
    for args in [("--lab", "0"), ("--lab", "11"), ("--lab", "1", "--all")]:
        eq("invalid lab selection " + " ".join(args), a.cli("starter", "check", *args).returncode, 2)
    eq("fleet and lookup keys cover two calendar years", sql_one("""select count(*), count(distinct state_id),
        count(distinct style_id), count(distinct hub_id), count(distinct date_trunc('month',acquired))
        from appdata.kc_cycle"""), "200|4|5|3|24")
    eq("the chart agrees with the lab", sql_one("""select extract(year from acquired), count(*)
        from appdata.kc_cycle group by 1 order by 1"""), "2024|102\n2025|98")
    eq("all visits follow acquisition", sql_one("""select count(*), count(distinct cycle_id),
        bool_and(v.serviced>c.acquired) from appdata.kc_visit v join appdata.kc_cycle c on c.id=v.cycle_id"""),
        "400|160|t")
    eq("each persona has one crew", sql_one("""select member,name from pp_group_member join pp_object on grp=uuid
        where name like 'KC %' order by member"""), "kc_iona|KC Dispatchers\nkc_teo|KC Mechanics\nkc_val|KC Supervisors")
    passwords = dict(re.findall(r"^(kc_\w+) .*one-time password: (.+)$", r.stdout, re.M))
    for user in ("kc_iona", "kc_teo", "kc_val"):
        client = Client(b, user, passwords[user])
        eq(user + " must change the password", client("GET", "/suite/api/home")[0], 403)
        eq(user + " sets a password", client("POST", "/suite/api/password", {
            "old": passwords[user], "new": "Pond rainbow 592!"})[0], 200)
        quote = Screen(Client(b, user, "Pond rainbow 592!"), kind="page", site="kc-workshop", page="estimate")
        assert check(user + " sees the reference site", "Bench approval" in quote.text(), quote.r)
        quote.send("Repair estimate in credits", 150, node=a)
        check(user + " hits the supervisor boundary", "Supervisor review" in quote.text(), quote.r)
    assert sql("update appdata.kc_cycle set notes='Student edit' where id=1")
    again = b.cli("starter", "install")
    check("repeat install refused", again.returncode and "already exists" in again.stderr and not again.stdout)
    eq("do not reset learner data", sql_one("select notes from appdata.kc_cycle where id=1"), "Student edit")

def exercise_grid_parameters(adm, sql):
    section("Grid selections, tabs and record measures")
    def preview(expression):
        x = Screen(adm, kind="preview", expression=expression)
        assert x.status == 200, x.r
        return x
    x = preview("""a!localVariables(local!rows:{},local!tab:1,{
      a!gridLayout(label:"Edit",selectable:true,selectionRequired:true,selectionValue:local!rows,
        selectionSaveInto:local!rows,rows:{a!gridRowLayout(id:3,selectionDisabled:true),a!gridRowLayout(id:5)}),
      a!gridField(label:"List",data:{1},columns:a!gridColumn(value:fv!row),selectable:true,
        selectionRequired:true,selectionRequiredMessage:"Pick a batch",selectionValue:local!rows),
      a!tabLayout(tabs:{a!tabItem(label:"A"),a!tabItem(label:"B"),a!tabItem(label:"C",showWhen:false)},
        selectedTab:local!tab,selectedTabSaveInto:a!save(local!tab,save!value)),
      a!buttonWidget(label:"Check",validate:true)})""")
    eq("both grids require a selection", [p["message"] for p in x.send("Check")[1]["problems"]],
       ["Select at least one row", "Pick a batch"])
    eq("forged disabled row", x.send("Edit", [3])[0], 400)
    eq("forged unknown row", x.send("Edit", [7])[0], 400)
    eq("save a permitted row", x.send("Edit", [5])[0], 200)
    eq("selection clears both errors", x.send("Check")[1].get("problems"), None)
    tab = lambda v: v.get("#t") == "tabLayout"
    eq("hidden tab cannot be saved", x.send(tab, 3)[0], 400)
    eq("save visible tab index", x.send(tab, 2)[0], 200)
    eq("tab and selection persist", (find(x.ui, tab)["selectedTab"], find(x.ui, labelled("Edit"))["selectionValue"]), (2, [5]))

    studio = "/suite/api/studio/objects"
    fields = [dict(name="id",type="Integer",key=True),dict(name="memo",type="Text"),dict(name="other",type="Text"),dict(name="day",type="Date")]
    c, o = adm("POST", studio, dict(kind="recordType",name="XPA Batch",table="xpa_batch",fields=fields))
    assert c == 200, o
    assert sql("""insert into appdata.xpa_batch values
        (1,'red','green','2025-12-31'),(2,'blue','red','2026-02-01'),(3,'Red','blue','2026-02-28')""")
    x = preview("""a!gridField(data:'recordType!XPA Batch',showSearchBox:true,searchFields:{'recordType!XPA Batch.fields.memo'},
      initialSorts:a!sortInfo('recordType!XPA Batch.fields.id',true),showExportButton:true,pageSize:1,
      columns:{a!gridColumn(label:"Memo",value:fv!row['recordType!XPA Batch.fields.memo'],exportWhen:false),
               a!gridColumn(label:"ID",showWhen:false,exportWhen:true,value:fv!row['recordType!XPA Batch.fields.id'])})""")
    c, r = adm("POST", "/suite/api/event", dict(screen=x.r["screen"],revision=0,id=x.ui["#id"],grid=dict(search="REd")))
    assert c == 200, r
    eq("search one field before paging", (r["ui"]["totalCount"], [col["label"] for col in r["ui"]["columns"]]), (2, ["Memo"]))
    url = "/suite/api/grids/export?screen="+enc(x.r["screen"])+"&id="+enc(x.ui["#id"])
    eq("export only the requested column for matching rows", adm.raw("GET",url)[1].decode("utf-8-sig"), '"ID"\r\n"1"\r\n"3"\r\n')
    chart = preview("""a!lineChartField(data:'recordType!XPA Batch',config:a!lineChartConfig(
      primaryGrouping:a!grouping(field:'recordType!XPA Batch.fields.day',interval:"MONTH_SHORT_TEXT",alias:"period"),
      link:a!dynamicLink(value:fv!selection.period),showIntervalsWithNoData:true))""").ui
    eq("empty month stays aligned with measures", (chart["categories"], chart["series"][0]["data"]),
       (["Dec 2025","Jan 2026","Feb 2026"], [1,None,2]))
    eq("no link on a missing point", [v and v["value"] for v in chart["series"][0]["links"]], ["2025-12",None,"2026-02"])
    kpi = preview("""a!kpiField(data:'recordType!XPA Batch',
      primaryMeasure:a!measure("SUM",'recordType!XPA Batch.fields.id',formatValue:fv!value & " units"),
      secondaryMeasure:a!measure("COUNT",'recordType!XPA Batch.fields.id'),trend:"DIFFERENCE",
      secondaryText:fv!secondaryMeasure & " before")""").ui
    eq("trend uses unformatted measures", (kpi["primaryDisplay"], kpi["secondaryText"], kpi["trendValue"]), ("6 units","3 before",{"$dec":3}))
    link = preview("""a!recordLink(recordType:'recordType!XPA Batch',identifier:2,targetLocation:"TEMPO")""").ui
    eq("record link uses the records area", link["targetPath"], "/suite/records/"+o["uuid"]+"/2")

def exercise_rule_fields(adm, dee, sql):
    studio = "/suite/api/studio/objects"
    def make(client, **obj):
        code, body = client("POST", studio, obj)
        assert code == 200, body
        return body["uuid"]
    group = make(adm, kind="group", name="Catalog readers")
    source = make(dee, kind="rule", name="RFS_Items",
        params=[dict(name=n,type="Variant") for n in ["filters","identifier","pagingInfo","searchText"]],
        expression='''todatasubset(if(and(a!isNullOrEmpty(ri!filters),a!isNullOrEmpty(ri!searchText)),
        {a!map(id:1,title:"Lamp",memo:"Zebra"),a!map(id:2,title:"Desk",memo:"Ant")},
        {a!map(id:2,title:"Desk",memo:"Ant")}),ri!pagingInfo)''')
    rt = make(dee, kind="recordType", name="RFS Items", sourceRule=source, fields=[
        dict(name="id",type="Integer",key=True),dict(name="title",type="Text"),dict(name="memo",type="Text")])
    path = studio+"/"+rt
    obj = adm("GET",path)[1]
    field = obj["data"]["fields"][2]["uuid"]
    code, body = adm("PUT",path,dict(version=obj["version"],lists=dict(fieldSecurity={field:[group]})))
    assert code == 200, body
    def query(client, options="", sort=""):
        code, body = client("POST","/suite/api/studio/test",dict(expression=f"""a!queryRecordType(
            recordType:'recordType!RFS Items',{options}pagingInfo:a!pagingInfo(1,10{sort})).data"""))
        assert code == 200, body
        return body["value"]
    rows = query(dee)
    eq("only visible source fields",rows,[dict(id=1,title="Lamp"),dict(id=2,title="Desk")])
    eq("administrator sees the source field",query(adm)[0]["memo"],"Zebra")
    for key in ["'recordType!RFS Items.fields.memo'", '"MEMO"']:
        f = f'a!queryFilter(field:{key},operator:"=",value:"Ant")'
        eq("hidden source filter ignored",query(dee,"filters:"+f+","),rows)
        eq("nested hidden source filter ignored",query(dee,'filters:a!queryLogicalExpression(operator:"OR",filters:'+f+'),'),rows)
        eq("hidden source sort ignored",query(dee,sort=f",a!sortInfo({key},true)"),rows)
    # The same outcomes as on a table
    memo, two = 'a!queryFilter(field:"memo",operator:"=",value:"Ant"%s)', 'a!queryFilter(field:"id",operator:"=",value:2)'
    both = lambda op, *f: 'filters:a!queryLogicalExpression(operator:"%s",filters:{%s}),' % (op, ",".join(f))
    eq("a hidden condition that is switched off doesn't decide an OR",query(dee,both("OR",memo % ",applyWhen:false",two)),rows[1:])
    eq("a hidden condition holds in an OR",query(dee,both("OR",memo % "",two)),rows)
    eq("a hidden condition holds in an AND",query(dee,both("AND",memo % "",two)),rows[1:])
    eq("not a hidden condition finds nothing",query(dee,both("NAND",memo % "")),[])
    code, body = dee("POST","/suite/api/studio/test",dict(expression="a!queryRecordType(recordType:'recordType!RFS Items',filters:a!queryFilter(field:\"mem\",operator:\"=\",value:1),pagingInfo:a!pagingInfo(1,10))"))
    check("a field that isn't there is an error, not every row",code==400 and "no field named mem" in body["error"],body)
    eq("visible source sort remains",query(dee,sort=',a!sortInfo("title",true)'),rows[::-1])
    eq("hidden sort leaves the visible tie breaker",query(dee,sort=',{a!sortInfo("memo",false),a!sortInfo("title",true)}'),rows[::-1])
    eq("visible source filter reaches the rule",query(dee,'filters:a!queryFilter(field:"id",operator:"=",value:2),'),rows[1:])
    eq("unscoped search cannot probe source values",query(dee,'searchText:"Zebra",'),rows)
    for args in [dict(kind="recordList"),dict(kind="record",id=2)]:
        page = Screen(dee,type=rt,**args)
        check("visible source record opens without memo",page.status==200 and "Desk" in page.text() and "Ant" not in page.text(),page.r)
    code, data, _ = dee.raw("GET",f"/suite/api/records/{rt}/export?format=csv")
    check("source export excludes hidden values",code==200 and b"Lamp" in data and b"Zebra" not in data and b"Ant" not in data,data)
    code, data, _ = dee.raw("GET",f"/suite/api/records/{rt}/export?format=xlsx")
    assert code == 200, data
    with zipfile.ZipFile(io.BytesIO(data)) as z:
        cells = b"".join(z.read(n) for n in z.namelist() if n.endswith(".xml"))
        check("Excel export excludes hidden values",b"Lamp" in cells and b"Zebra" not in cells and b"Ant" not in cells)
    grid = Screen(dee,kind="preview",expression="""a!gridField(showExportButton:true(),pageSize:1,
        data:'recordType!RFS Items',columns:a!gridColumn(label:"Memo",value:fv!row['recordType!RFS Items.fields.memo']))""")
    code, data, _ = dee.raw("GET","/suite/api/grids/export?screen="+enc(grid.r["screen"])+"&id="+enc(grid.ui["#id"]))
    eq("custom grid export omits every hidden cell",(code,list(csv.reader(io.StringIO(data.decode("utf-8-sig"))))),(200,[["Memo"],[""],[""]]))
    outer = make(dee,kind="recordType",name="RFS Outer",table="rfs_outer",fields=[dict(name="id",type="Integer",key=True)])
    assert sql("insert into appdata.rfs_outer(id) values (1),(2)")
    parent = dee("GET",studio+"/"+outer)[1]
    rel = {"name":"item","type":"MANY_TO_ONE","target":rt,"from":parent["data"]["fields"][0]["uuid"],"to":obj["data"]["fields"][0]["uuid"]}
    code, body = dee("PUT",studio+"/"+outer,dict(version=parent["version"],lists=dict(relationships=[rel])))
    assert code == 200, body
    code, body = dee("POST","/suite/api/studio/test",dict(expression="""a!queryRecordType(recordType:'recordType!RFS Outer',
        fields:'recordType!RFS Outer.relationships.item.fields.memo',pagingInfo:a!pagingInfo(1,10))"""))
    check("unsupported source relationship cannot return hidden data", code == 400 and "read-only expression rule" in body.get("error",""),body)

def exercise_grid_permissions(adm, designer, sql):
    section("Permissions change after a manual grid opens")
    studio="/suite/api/studio/objects"
    group=adm("POST",studio,dict(kind="group",name="Restricted viewers"))[1]["uuid"]
    fields=[dict(name="id",type="Integer",key=True),dict(name="memo",type="Text")]
    c,o=designer("POST",studio,dict(kind="recordType",name="XGP Parts",table="xgp_parts",fields=fields))
    assert c==200,o
    path=studio+"/"+o["uuid"]
    assert sql("insert into appdata.xgp_parts values(1,'Private'),(2,'Second'),(3,'Third')")
    def open_grid(source):
        x=Screen(designer,kind="preview",expression=f"""a!localVariables(
            local!p:a!pagingInfo(1,1),{source},
            a!gridField(showExportButton:true(),pageSize:1,pagingSaveInto:local!p,data:local!page,
              columns:{{a!gridColumn(label:"ID",value:fv!row['recordType!XGP Parts.fields.id']),
                        a!gridColumn(label:"Memo",value:fv!row['recordType!XGP Parts.fields.memo'])}}))""")
        assert "Private" in x.text(),x.r
        return "/suite/api/grids/export?screen="+enc(x.r["screen"])+"&id="+enc(x.ui["#id"])
    query="a!queryRecordType(recordType:'recordType!XGP Parts',fetchTotalCount:true(),pagingInfo:"
    pages=open_grid("local!page:"+query+"local!p)")
    cached=open_grid("local!all:"+query+"a!pagingInfo(1,10)).data,local!page:todatasubset(local!all,local!p)")
    c,r=designer("POST",studio,dict(kind="rule",name="XGP_All",expression=query+"a!pagingInfo(1,10)).data"))
    assert c==200,r
    nested=open_grid("local!all:rule!XGP_All(),local!page:todatasubset(local!all,local!p)")
    o=adm("GET",path)[1]
    restricted=dict(fieldSecurity={o["data"]["fields"][1]["uuid"]:[group]},
        rowSecurity=[dict(everyone=True,expr="""a!queryFilter(field:'recordType!XGP Parts.fields.id',operator:">",value:1)""")])
    c,r=adm("PUT",path,dict(version=o["version"],lists=restricted))
    assert c==200,r
    for url in (pages,cached,nested):
        code,body,_=designer.raw("GET",url)
        eq("recheck row and cell access on every page",(code,list(csv.reader(io.StringIO(body.decode("utf-8-sig"))))),
           (200,[["ID","Memo"],["2",""],["3",""]]))

def exercise_grid_downloads(adm, ben, sql_one):
    section("Manual and task grid downloads")
    expr = """a!localVariables(
        local!page: a!pagingInfo(2,1,a!sortInfo("item",false())),
        local!subset: todatasubset({a!map(item:"B"),a!map(item:"A"),a!map(item:"C")},local!page),
        a!gridField(label:"Parts",showExportButton:true(),pageSize:1,data:local!subset,pagingSaveInto:local!page,
          columns:{a!gridColumn(label:"Item",value:fv!row.item),
                   a!gridColumn(label:"Hidden",showWhen:false(),value:"private")}))"""
    def url(x):
        assert x.status==200,x.r
        return "/suite/api/grids/export?screen="+enc(x.r["screen"])+"&id="+enc(find(x.ui,labelled("Parts"))["#id"])
    def check_grid(client,screen):
        path=url(screen)
        def state(): return sql_one("select state from pp_ui where id='"+screen.r["screen"]+"'")
        before=state()
        code,body,_=client.raw("GET",path)
        eq("download sorted pages and visible cells",(code,body.decode("utf-8-sig")), (200,'"Item"\r\n"C"\r\n"B"\r\n"A"\r\n'))
        c,data,_=client.raw("GET",path+"&format=xlsx")
        if check("download Excel",c==200,data[:150]):
            import xml.etree.ElementTree as ET
            with zipfile.ZipFile(io.BytesIO(data)) as z:
                eq("Excel matches CSV",[t.text for t in ET.fromstring(z.read("xl/worksheets/sheet1.xml")).findall(".//{*}t")],["Item","C","B","A"])
        eq("download leaves screen state intact",state(),before)
        c,r=client("POST","/suite/api/event",dict(screen=screen.r["screen"],refresh=True))
        screen.r["revision"]=r["revision"]
        eq("live page unchanged",(c,find(r["ui"],labelled("Parts"))["startIndex"]),(200,2))
        return path
    check_grid(adm,Screen(adm,kind="preview",expression=expr))
    frozen=Screen(adm,kind="preview",expression=expr.replace("pagingSaveInto:local!page","pagingSaveInto:a!save(local!page,42)"))
    code,error=adm("GET",url(frozen))
    check("never run arbitrary paging saves",code==400 and "pagingSaveInto" in str(error),error)
    automatic=Screen(adm,kind="preview",expression="""a!gridField(label:"Parts",showExportButton:true(),
        pageSize:1,data:{1,2},columns:a!gridColumn(label:"ID",value:fv!row),pagingSaveInto:a!save(local!unused,42))""")
    eq("automatic paging ignores callbacks",adm.raw("GET",url(automatic))[1].decode("utf-8-sig"),'"ID"\r\n"1"\r\n"2"\r\n')
    studio="/suite/api/studio/objects"
    # Query the entity directly from the grid, starting on the middle page.
    fields=[dict(name="id",type="Integer",key=True),dict(name="item",type="Text")]
    part=adm("POST",studio,dict(kind="datatype",name="XGD_Part",fields=fields))[1]["uuid"]
    store=adm("POST",studio,dict(kind="dataStore",name="XGD Parts"))[1]["uuid"]
    path=studio+"/"+store
    version=adm("GET",path)[1]["version"]
    c,r=adm("PUT",path,dict(version=version,lists=dict(entities=[dict(name="parts",type=part)])))
    assert c==200,r
    entity=adm("GET",path)[1]["data"]["entities"][0]["uuid"]
    c,r=adm("POST",studio,dict(kind="constant",name="XGD_PARTS",type="DataStoreEntity",value=[entity+"@"+store]))
    assert c==200,r
    sql_one("insert into appdata.xgd_part(id,item) values (1,'B'),(2,'A'),(3,'C')")
    query="""a!localVariables(local!paging:a!pagingInfo(2,1,a!sortInfo("item",false())),
        a!gridField(label:"Parts",showExportButton:true(),pageSize:1,pagingSaveInto:local!paging,
          data:a!queryEntity(cons!XGD_PARTS,a!query(pagingInfo:local!paging),fetchTotalCount:true()),
          columns:a!gridColumn(label:"Item",value:fv!row.item)))"""
    check_grid(adm,Screen(adm,kind="preview",expression=query))
    uncounted=Screen(adm,kind="preview",expression=query.replace("fetchTotalCount:true","fetchTotalCount:false"))
    code,error=adm("GET",url(uncounted)+"&format=xlsx")
    check("explain how to enable the query count",code==400 and "fetchTotalCount" in str(error),error)

    def step(i, kind, name, to, **k): return {"id": i, "uuid": "", "kind": kind, "name": name, "x": 100 * i + 60, "y": 100, "params": [], "outputs": [], "to": [{"to": t, "label": "", "chained": False} for t in to], "rules": [], "defaultTo": None, "assignees": [], "form": None, "sub": None, "multi": None, "timers": [], "conditions": [], "exceptions": [], "terminate": False, **k}
    model=adm("POST",studio,dict(kind="processModel",name="Export parts"))[1]["uuid"]
    path=studio+"/"+model
    obj=adm("GET",path)[1]
    form='a!formLayout(contents:{'+expr+'},buttons:a!buttonLayout(primaryButtons:a!buttonWidget(label:"Done",submit:true())))'
    obj["model"]["nodes"]=[step(0,"core.0","Start",[1]),step(1,"internal.17","Part list",[2],
        assignees=[dict(kind="user",value="ben")],form=dict(expression=form,interface=None,inputs=[])),step(2,"core.1","End",[])]
    c,r=adm("PUT",path,dict(version=obj["version"],model=obj["model"]))
    assert c==200,r
    assert Screen(adm,kind="start",model=model).send("Start")[0]==200
    task=next(t for t in ben("GET","/suite/api/tasks")[1] if t["name"]=="Part list")
    screen=Screen(ben,kind="task",id=task["id"])
    path=check_grid(ben,screen)
    eq("task advertises downloads",screen.r["gridDownloads"],True)
    check("screen ownership enforced",adm("GET",path)[0]>=400)
    # The answer to a submit can get lost on the way: sending the same press again gives it, and submits nothing twice
    press=dict(screen=screen.r["screen"],revision=screen.r["revision"],id=find(screen.ui,labelled("Done"))["#id"],value=None,key="lost-submit")
    first=ben("POST","/suite/api/event",press)
    eq("a submit whose answer was lost is answered again",(first[0],first[1].get("done"),ben("POST","/suite/api/event",press)),(200,True,first))
    check("to the same person and press only",adm("POST","/suite/api/event",press)[0]>=400 and ben("POST","/suite/api/event",{**press,"key":"another"})[0]>=400)
    check("closed task refuses download",ben("GET",path)[0]>=400)

def exercise_archive_pages(adm, viewer, sql):
    section("Monitor archive search")
    studio = "/suite/api/studio/"
    app = adm("POST",studio+"apps",dict(name="Archive paging",prefix="XAR"))[1]["uuid"]
    m = adm("POST",studio+"objects",dict(kind="processModel",app=app,name="XAR Audit"))[1]["uuid"]
    path = studio+"monitor?app="+app
    assert sql(f"""insert into pp_process_archive(id,model,model_version,initiator,ended_at,summary)
        select -80000-i,'{m}',1,'admin',now(),jsonb_build_object('name','Entry '||i)
        from generate_series(1,301) i""")
    try:
        first = adm("GET",path)[1]
        eq("full archive page with ties",(len(first["archives"]),first["archives"][-1]["id"],first["archiveMore"]),(300,-80300,True))
        def ids(q):
            data=adm("GET",path+"&"+q)[1]
            return [r["id"] for r in data["archives"]],data["archiveMore"]
        eq("next archive page",ids("archivePage=1"),([-80301],False))
        eq("model search pages",ids("archiveSearch=audit&archivePage=1"),([-80301],False))
        eq("search older summary",ids("archiveSearch=entry%20301"),([-80301],False))
        eq("exact archived process ID",ids("archiveSearch=-80301"),([-80301],False))
        eq("literal search",ids("archiveSearch=%25"),([],False))
        eq("negative archive page refused",adm("GET",path+"&archivePage=-1")[0],400)
        assert adm("PUT",studio+"objects/"+m,dict(version=1,roles={"VIEWER":{"users":["dee"]}}))[0]==200
        visible=studio+"monitor?archiveSearch="+enc("XAR Audit")
        eq("matching model grants no summary access",viewer("GET",visible)[1]["archives"],[])
        assert sql("update pp_process_archive set initiator='DeE' where id=-80301")
        eq("viewer finds only their own summary",[x["id"] for x in viewer("GET",visible)[1]["archives"]],[-80301])
    finally:
        assert sql(f"delete from pp_process_archive where model='{m}'")

def exercise_embedded_preview(a, sql, sql_one):
    section("Read-only schema 6 preview")
    assert sql("""insert into appdata.flt_depot(id,garage) values
        (16,'[tags=Red; Blue]'), (17,'[site=[bays=7]]'), (18,'[tags=Red, Blue]'), (19,'plain')""")
    snapshot = """select (select value from pp_setting where key='schema'),count(*),
        md5(string_agg(garage, '|' order by id)), (select count(*) from migration_updates)
        from appdata.flt_depot"""
    before = sql_one(snapshot)
    r = a.cli("check-embedded","--json")
    assert r.returncode == 0, r.stderr
    report = json.loads(r.stdout)
    col = next(c for c in report["columns"] if c["table"]=="flt_depot" and c["column"]=="garage")
    eq("preview uses the old schema and entity key",(report["schema"],col["key"]),(5,"id"))
    eq("candidate totals across batches",(col["convert"]["count"],col["skip"]["count"],col["ambiguous"]["count"]),(253,2,254))
    eq("samples include both rejected rows",sorted(col["skip"]["keys"]),["15","18"])
    eq("bounded conversion samples",len(col["convert"]["keys"]),3)
    r = a.cli("check-embedded")
    check("plain report omits stored text",r.returncode == 0 and "appdata.flt_depot.garage" in r.stdout
          and "would convert 253" in r.stdout and "Unreadable" not in r.stdout and "Red" not in r.stdout, r)
    eq("preview leaves schema, rows and update trigger alone",sql_one(snapshot),before)
    assert sql("delete from appdata.flt_depot where id between 16 and 19")

def exercise_imported_tables(adm, deployer):
    section("Workbench edits to imported decisions and gateways")
    studio = "/suite/api/studio/"
    def create(kind, name):
        c,r = adm("POST", studio+"objects", dict(kind=kind,name=name))
        assert c == 200,r
        return r["uuid"]
    decision = create("decision", "XIT_Routing")
    process = create("processModel", "XIT Routing")
    def read(id_):
        return adm("GET", studio+"objects/"+id_)[1]
    def save(id_, **changes):
        c,r = adm("PUT", studio+"objects/"+id_, dict(version=read(id_)["version"], **changes))
        assert c == 200,r
    def export():
        c,z,_ = adm.raw("GET", studio+"export?ids="+decision+","+process)
        assert c == 200,z
        with zipfile.ZipFile(io.BytesIO(z)) as package:
            return {p:package.read(p) for p in package.namelist()}
    table = read(decision)["table"]
    table["rules"] = [dict(inputs=[],outputs=[dict(output=1,expression='"yes"')])]
    save(decision,table=table)
    model = read(process)["model"]
    model["nodes"][0]["to"][0]["to"] = 2
    model["nodes"].append(dict(id=2,kind="core.4",name="Route",x=400,y=200,to=[dict(to=1)],
                               rules=[dict(expr="true()",to=1)],defaultTo=1))
    save(process,model=model)
    d,p = "content/"+decision+".xml", "processModel/"+process+".xml"
    files = export()
    files[d] = files[d].replace(b"<outputMetadata>", b'<outputMetadata note="keep"><extra/>').replace(b"'isUnique':", b"'privateFlag': 8, 'isUnique':")
    files[p] = files[p].replace(b'<acp name="rule">', b'<acp name="rule" note="keep"><extra/>')
    buf = io.BytesIO()
    with zipfile.ZipFile(buf,"w") as z:
        for path,data in files.items(): z.writestr(path,data)
    c,r = deployer.form(DEP+"/deployments",dict(name="Imported settings",packageFileName="route.zip"),[("route.zip",buf.getvalue())])
    assert c == 200,r
    job = wait_for(deployer,"deployments",r["uuid"])
    assert job["status"] == "COMPLETED",job
    table = read(decision)["table"]
    table["outputs"].append(dict(id=2,name="reason",type="Text",list=False))
    table["rules"].insert(0,dict(inputs=[],outputs=[]))
    save(decision,table=table)
    model = read(process)["model"]
    gate = next(n for n in model["nodes"] if n["id"] == 2)
    gate["rules"].insert(0,dict(expr="false()",to=1))
    gate["ruleSources"] = [None,0]
    save(process,model=model)
    files = export()
    eq("output metadata survives adding a column", files[d].count(b'note="keep"><extra/>'), 1)
    eq("decision settings survive adding a row", files[d].count(b"'privateFlag': 8"), 1)
    eq("the original result follows the second row", read(decision)["table"]["rules"][1]["outputs"][0]["expression"], '"yes"')
    eq("only the original condition has its imported settings", files[p].count(b'note="keep"><extra/>'), 1)
    check("the new condition precedes the original", files[p].index(b"false()") < files[p].index(b'note="keep"') < files[p].index(b"true()"))
    return decision,process

def exercise_console_package():
    section("Admin console settings in a deployment package")
    assert sql("create database console_test")
    node = Node("console-test", "console_test", **{"marking.text": "local file only"})
    assert node.configure().returncode == 0
    start = node.cli("start")
    assert start.returncode == 0, start.stderr
    try:
        def account(name, role):
            result = node.cli("user", "add", name, "--role", role, "--password-stdin", stdin="console test pw 1\n")
            assert result.returncode == 0, result.stderr
            return Client(node, name, "console test pw 1")
        admin, designer, reviewer = account("admin", "admin"), account("dee", "designer"), account("lee", "admin")
        check_console_package(admin, designer, reviewer)
    finally:
        assert node.cli("stop").returncode == 0

def check_console_package(admin, designer, reviewer):
    import xml.etree.ElementTree as ET
    base, studio = "/suite/api/admin/", "/suite/api/studio/"
    def query(q):
        r = psql(q, "console_test")
        assert r.returncode == 0, r.stderr
        return r.stdout
    def put(path, data):
        code, result = admin("PUT", base+path, data)
        assert code == 200, result
    def get(path):
        code, result = admin("GET", base+path)
        assert code == 200, result
        return result
    def setting(name):
        return next(r for r in get("settings") if r["name"] == name)
    def submit(package, kind="deployments"):
        code, result = admin.form(DEP+"/"+kind, {"name":"Console", "packageFileName":"c.zip"}, [("c.zip",package)])
        assert code == 200, result
        return result["uuid"]
    def deploy(package, kind="deployments"):
        return wait_for(admin, kind, submit(package, kind))
    path = "content/papillon-admin-console-settings.xml"
    logo = "data:image/png;base64,iVBORw0KGgo="
    put("branding", dict(name="A & B", accentColor="#123456", logo=logo))
    put("css-profiles", dict(default="Paper", profiles=[dict(name="Paper",font="Georgia")], revision=0))
    cal = dict(days=[2,3], start="08:00:00", end="14:00:00", holidays=["2030-05-01"])
    put("calendar?name=Early", cal)
    put("settings/export.max-rows", {"value":"112"})
    put("settings/marking.text", {"value":"shadowed"})
    query("""insert into pp_setting values ('config.smtp.password','"never copy"'), ('two-step','["user"]')""")
    app = designer("POST", studio+"apps", dict(name="Package test",prefix="PKT"))[1]["uuid"]
    selections = ["branding","calendars","css-profiles","settings"]
    pack = dict(name="Preferences", app=app, adminConsoleSettings=selections)
    eq("designer cannot add settings", designer("POST",studio+"packages",pack)[0],403)
    code, result = admin("POST",studio+"packages",pack)
    assert code == 200, result
    url = studio+"packages/"+result["id"]
    eq("designer cannot remove selections", designer("PUT",url,{"adminConsoleSettings":[]})[0],403)
    eq("designer cannot download them", designer("GET",url+"/export")[0],403)
    eq("package retains selections", admin("GET",studio+"packages?app="+app)[1][0]["adminConsoleSettings"],selections)
    code, package, _ = admin.raw("GET",url+"/export")
    assert code == 200, package[:300]
    with zipfile.ZipFile(io.BytesIO(package)) as z:
        data = {n:z.read(n) for n in z.namelist()}
    root = ET.fromstring(data[path])
    items = {n.attrib["name"]:json.loads(n.text) for n in root}
    eq("only saved portable settings", sorted(items), sorted(["branding","calendar","calendar.early","css-profiles","export.max-rows"]))
    eq("logo is embedded", items["branding"]["logo"],logo)
    check("no config, credentials, roles or revision", all(b not in b"".join(data.values()) for b in
          [b"never copy",b"local file only",b"shadowed",b"two-step",b"revision",b"logoHash"]))
    eq("designer cannot deploy",designer.form(DEP+"/deployments",dict(name="Denied",packageFileName="c.zip"),[("c.zip",package)])[0],403)
    put("branding", {"name":"Here"})
    put("css-profiles", dict(default="", profiles=[], revision=1))
    admin("DELETE",base+"calendar?name=Early")
    put("settings/export.max-rows", {"value":"33"})
    key = admin.node.cli("key","add","console-test","--user","admin")
    assert key.returncode == 0, key.stderr
    def cli(*args):
        r = admin.node.cli("deploy",*args,PAPILLON_URL=admin.node.url,PAPILLON_API_KEY=key.stdout.strip())
        assert r.returncode == 0, r.stderr
        return r.stdout
    local = TMP / "settings.zip"
    cli("export","--admin-console-setting","export.max-rows","--out",local)
    with zipfile.ZipFile(local) as z:
        eq("CLI exports selected setting",json.loads(ET.fromstring(z.read(path))[0].text),"33")
    local.write_bytes(package)
    for action, args in [("inspect",[local]),("compare",["--package",local])]:
        check("CLI "+action+" shows both values",'"export.max-rows" "33" -> "112"' in cli(action,*args))
    def workbench(who, apply):
        body = b'--pkg\r\nContent-Disposition: form-data; name="package"; filename="console.zip"\r\n\r\n'+package+b'\r\n--pkg--\r\n'
        return who("POST",studio+"import"+("?go=1" if apply else ""),body,content_type="multipart/form-data; boundary=pkg")
    def workbench_result(apply):
        code, job = workbench(admin,apply)
        assert code == 200, job
        return wait_for(admin,"deployment",job["id"],studio.rstrip("/"))["summary"]
    eq("Workbench also refuses designer imports",workbench(designer,True)[0],403)
    inspected = workbench_result(False)
    result = deploy(package,"inspections")
    rows = {x["name"]:x for x in result["summary"]["settingChanges"]}
    eq("Workbench inspection agrees with API",inspected["settingChanges"],list(rows.values()))
    eq("review shows both values", (rows["export.max-rows"]["old"],rows["export.max-rows"]["new"]),("33","112"))
    eq("inspection never applies", (setting("export.max-rows")["value"], get("css-profiles")["revision"], get("calendars")), ("33",2,["Default"]))
    code, diff = admin.form(DEP+"/comparisons",dict(packageFileName="c.zip"),[("c.zip",package)])
    eq("compare agrees with inspection",diff["settingChanges"],list(rows.values()))
    put("settings/deploy.review", {"value":"true"})
    held = submit(package)
    preview = reviewer("GET",studio+"deployment/"+held)[1]
    eq("asking for the status doesn't unpack the package",reviewer("GET",DEP+"/deployments/"+held)[1]["status"],"PENDING_REVIEW")
    eq("approval sees current values before import",preview["summary"]["settingChanges"],list(rows.values()))
    eq("sender cannot approve",admin("POST",base+"deployments/"+held+"/approve",{})[0],403)
    put("settings/export.max-rows", {"value":"50"})
    seen = {"settings":preview["summary"]["settingsSeen"]}
    eq("approval needs the settings that were seen",reviewer("POST",base+"deployments/"+held+"/approve",{})[0],409)
    eq("approval refuses values the reviewer didn't see",reviewer("POST",base+"deployments/"+held+"/approve",seen)[0],409)
    eq("which stay as they are",setting("export.max-rows")["value"],"50")
    seen = {"settings":reviewer("GET",studio+"deployment/"+held)[1]["summary"]["settingsSeen"]}
    eq("another admin approves",reviewer("POST",base+"deployments/"+held+"/approve",seen)[0],200)
    result = wait_for(admin,"deployments",held)
    check("the list leaves the values to the details",all("settingChanges" not in d["summary"] for d in get("deployments")))
    eq("settings import",result["summary"]["adminConsoleSettings"],dict(total=5,imported=4,skipped=1,failed=0))
    assert admin("DELETE",base+"settings/deploy.review")[0] == 200
    brand = admin("GET","/suite/api/branding")[1]
    eq("logo bytes restored",admin.raw("GET","/suite/api/branding/logo/"+brand["logoHash"])[1],bytes.fromhex("89504e470d0a1a0a"))
    eq("calendar restored",get("calendar?name=Early"),cal)
    eq("profile restored",get("css-profiles")["profiles"],items["css-profiles"]["profiles"])
    eq("ordinary setting restored",setting("export.max-rows")["value"],"112")
    check("change is audited", "Package import "+held in query("select detail from pp_audit where action='setting.change' and target='export.max-rows'"))
    def snapshot():
        # Check physical rows as well as the visible outcome. Deployment history still grows.
        return query("""select key,xmin,value from pp_setting where key in
            ('branding','css-profiles','calendar','calendar.early','config.export.max-rows') order by key;
            select xmin,hash from pp_logo;
            select count(*) from pp_audit where action in ('setting.change','css-profiles','branding-change','calendar')""")
    before = snapshot()
    code, again, _ = admin.raw("GET",url+"/export")
    assert code == 200
    with zipfile.ZipFile(io.BytesIO(again)) as z:
        eq("re-export keeps portable bytes",z.read(path),data[path])
    eq("Workbench skips all unchanged settings",workbench_result(True)["adminConsoleSettings"]["skipped"],5)
    second = deploy(again)
    eq("all settings skip on repeat",second["summary"]["adminConsoleSettings"],dict(total=5,imported=0,skipped=5,failed=0))
    eq("no updates, new revisions or change audits",snapshot(),before)
    def api_export(choices):
        meta = dict(name="Mixed",exportType="package",uuids=[app],adminConsoleSettings=choices)
        code, job = admin.form(DEP+"/deployments",meta,action="export")
        assert code == 200, job
        result = wait_for(admin,"deployments",job["uuid"])
        assert result["status"] == "COMPLETED", result
        return admin.raw("GET",DEP+"/deployments/"+job["uuid"]+"/package-zip")[1]
    mixed = api_export(["export.max-rows"])
    with zipfile.ZipFile(io.BytesIO(mixed)) as z:
        eq("mixed API export selects one setting",[x.attrib["name"] for x in ET.fromstring(z.read(path))],["export.max-rows"])
    mixed_result = deploy(mixed)["summary"]
    check("mixed package keeps separate counts",mixed_result["objects"]["total"] > 0 and mixed_result["adminConsoleSettings"]["skipped"]==1)
    ordinary = api_export([])
    with zipfile.ZipFile(io.BytesIO(ordinary)) as z:
        check("ordinary export has no settings entry",path not in z.namelist())
    ordinary_result = deploy(ordinary)["summary"]
    check("ordinary import has no settings review","settingChanges" not in ordinary_result and ordinary_result["adminConsoleSettings"]["total"] == 0)

    def altered(values, script=False):
        tree = ET.Element(root.tag)
        for name,value in values.items():
            ET.SubElement(tree,"setting",name=name).text = json.dumps(value)
        buf = io.BytesIO()
        with zipfile.ZipFile(buf,"w") as z:
            z.writestr(path,ET.tostring(tree))
            if script: z.writestr("databaseScripts/probe.sql","create table appdata.console_probe(id integer)")
        return buf.getvalue()
    same_default = altered({"query.max-kb":setting("query.max-kb")["default"]})
    eq("explicit defaults remain exportable",deploy(same_default)["summary"]["adminConsoleSettings"]["imported"],1)
    eq("saved default skips on repeat",deploy(same_default)["summary"]["adminConsoleSettings"]["skipped"],1)
    eq("stored default matches",setting("query.max-kb")["saved"],setting("query.max-kb")["default"])
    scripted = submit(altered({"export.max-rows":"invalid","query.max-kb":"32"},script=True))
    eq("invalid settings block scripts",wait_for(admin,"deployments",scripted)["status"],"FAILED")
    check("script refusal names setting","export.max-rows" in admin("GET",DEP+"/deployments/"+scripted+"/log")[1])
    check("database script never ran","console_probe" not in query("select to_regclass('appdata.console_probe') as probe"))
    eq("script refusal also leaves valid setting alone",setting("query.max-kb")["saved"],setting("query.max-kb")["default"])
    invalid = {"login.notice-title":"a\x00b", "export.max-rows":"0", "process.alerts":"absent-user",
               "branding":{"logo":"data:image/png;base64,ZmFrZQ=="},
               "css-profiles":{"default":"missing","profiles":[]},
               "calendar.early":dict(cal,name="Early",days=[9])}
    before = snapshot()
    errors = deploy(altered(invalid))
    eq("per-setting errors fail import", errors["status"],"COMPLETED_WITH_IMPORT_ERRORS")
    eq("errors identify each invalid setting",sorted(x["objectName"] for x in errors["summary"]["problems"]["errors"]),sorted(invalid))
    eq("invalid imports leave current rows intact",snapshot(),before)
    mixed_values = deploy(altered({"export.max-rows":"0","query.max-kb":"512"}))
    eq("valid settings import independently",mixed_values["summary"]["adminConsoleSettings"],dict(total=2,imported=1,failed=1,skipped=0))
    eq("bad value does not replace its previous value",setting("export.max-rows")["value"],"112")
    eq("valid sibling retained",setting("query.max-kb")["value"],"512")
    buf = io.BytesIO()
    with zipfile.ZipFile(buf,"w") as z:
        z.writestr(path,b'<papillonAdminConsoleSettings><setting name="query.max-kb">"8"</setting><setting name="query.max-kb">"9"</setting></papillonAdminConsoleSettings>')
    duplicate = submit(buf.getvalue())
    eq("ambiguous package fails before applying",wait_for(admin,"deployments",duplicate)["status"],"FAILED")
    check("structural error names duplicate", "query.max-kb" in admin("GET",DEP+"/deployments/"+duplicate+"/log")[1])
    eq("neither duplicate wins",setting("query.max-kb")["value"],"512")
    # Fail after the branding writer has cleared the logo. The savepoint must restore it.
    query("""create function stop_brand() returns trigger language plpgsql as $$
        begin raise exception 'injected failure'; end $$;
        create trigger stop_brand before update on pp_setting for each row
        when (new.key='branding') execute function stop_brand()""")
    try:
        failed = deploy(altered({"branding":{"name":"Oops"},"export.max-rows":"72"}))
        eq("failed write leaves a valid sibling intact",failed["summary"]["adminConsoleSettings"],dict(total=2,imported=1,failed=1,skipped=0))
        eq("rolled back logo deletion",admin.raw("GET","/suite/api/branding/logo/"+brand["logoHash"])[0],200)
        eq("failed branding leaves old name",admin("GET","/suite/api/branding")[1]["name"],"A & B")
        eq("other setting committed",setting("export.max-rows")["value"],"72")
    finally:
        query("drop trigger stop_brand on pp_setting; drop function stop_brand()")
    # The group that gets the alerts comes in the same package
    code, team = admin("POST",studio+"objects",dict(kind="group",name="PKT Helpers",app=app))
    assert code == 200, team
    put("settings/process.alerts", {"value":"group:"+team["uuid"]})
    code, job = admin.form(DEP+"/deployments",dict(name="Team",exportType="package",uuids=[team["uuid"]],adminConsoleSettings=["process.alerts","export.max-rows"]),action="export")
    assert wait_for(admin,"deployments",job["uuid"])["status"] == "COMPLETED"
    with_group = admin.raw("GET",DEP+"/deployments/"+job["uuid"]+"/package-zip")[1]
    put("settings/process.alerts", {"value":""})
    put("settings/export.max-rows", {"value":"60"})
    eq("the group is deleted",admin("DELETE",studio+"objects/"+team["uuid"])[0],200)
    query("""create function busy_admin() returns trigger language plpgsql as $$
        begin update pp_setting set value='"61"' where key='config.export.max-rows'; return new; end $$;
        create trigger busy_admin after insert or update on pp_object for each row execute function busy_admin()""")
    try: result = deploy(with_group)["summary"]
    finally: query("drop trigger busy_admin on pp_object; drop function busy_admin()")
    eq("an alert group arrives with its setting",setting("process.alerts")["value"],"group:"+team["uuid"])
    check("a setting saved during the import is kept and reported",setting("export.max-rows")["value"]=="61"
          and [x["objectName"] for x in result["problems"]["errors"]]==["export.max-rows"],result)
    fixed = deploy(altered({"marking.text":"remote"}))["summary"]
    check("fixed setting skipped with warning",fixed["adminConsoleSettings"]["skipped"]==1 and "server configuration" in str(fixed["problems"]["warnings"]) and "local file only" not in str(fixed))
    eq("hidden database value stays intact",setting("marking.text")["saved"],"shadowed")
    blocked = ["smtp.password","secret.key","sso.oidc.client-id","two-step","users","api-keys","role","papillon_secrets"]
    bad = deploy(altered(dict.fromkeys(blocked,"denied")))
    eq("unknown or private settings refused",bad["summary"]["adminConsoleSettings"]["failed"],len(blocked))
    check("private row was not modified","never copy" in query("select value from pp_setting where key='config.smtp.password'"))

def exercise_packages():
    import package_walk
    section("Generated package round trips, upgrades and failures")
    # Keep both catalogs separate from the cluster scenarios and their counts.
    for database in ("walk_source", "walk_target"):
        assert sql("create database " + database)
        node = Node(database.replace("_", "-"), database)
        result = node.configure()
        assert result.returncode == 0, result.stderr
        result = node.cli("start")
        assert result.returncode == 0, result.stderr
        try:
            result = node.cli("user", "add", "admin", "--role", "admin", "--password-stdin", stdin="walk console pw 1\n")
            assert result.returncode == 0, result.stderr
            key = node.cli("key", "add", "walk", "--user", "admin")
            assert key.returncode == 0, key.stderr
            client = Client(node, key=key.stdout.strip())
            if database == "walk_source":
                packages = list(package_walk.generate(client, wait_for))
            else:
                package_walk.verify(client, packages, wait_for, lambda q: psql(q, database).returncode == 0)
                check("three generated apps survive upgrades, retries and failed imports", len(packages) == 3)
                import save_errors
                section("Workbench New and Save responses")
                save_errors.exercise(client)
                check("save errors identify the field and leave saved versions intact", True)
        finally:
            result = node.cli("stop")
            assert result.returncode == 0, result.stderr

def exercise_packaged_groups(adm, designer, target, sql_one):
    section("Removing a packaged subgroup")
    objects = "/suite/api/studio/objects"
    def group(name, **options):
        c,r = adm("POST",objects,dict(kind="group",name=name,**options))
        assert c==200,r
        return r["uuid"]
    desk = group("Parcel desk")
    past, keep = group("Morning sort"), group("Late sort")
    local = group("Parcel counter",parent=desk)
    path = objects+"/"+desk
    def change(who=adm, **config):
        return who("PUT",path,dict(version=adm("GET",path)[1]["version"],config=config))[0]
    def members(who):
        g = next(g for g in who("GET","/suite/api/admin/groups")[1] if g["uuid"]==desk)
        return sorted(m["id"] for m in g["members"])
    def export_shifts():
        code, package, _ = adm.raw("GET","/suite/api/studio/export?ids="+",".join([desk,past,keep]))
        assert code==200
        return package
    def import_shifts(package):
        c,r = target.form(DEP+"/deployments",{"name":"Shifts","packageFileName":"shifts.zip"},[("shifts.zip",package)])
        assert c==200,r
        return wait_for(target,"deployments",r["uuid"])["status"]
    eq("package the morning shift",change(addSubgroup=past),200)
    eq("include the late shift",change(addSubgroup=keep),200)
    original = export_shifts()
    eq("a designer without admin rights cannot detach a shift",change(designer,removeSubgroup=past),403)
    eq("cannot remove a local-only membership",change(removeSubgroup=local),400)
    eq("rejected edits leave all memberships",members(adm),sorted([local,past,keep]))
    eq("remove one packaged shift",change(removeSubgroup=past),200)
    eq("only the selected membership ends",members(adm),sorted([local,keep]))
    eq("cannot remove twice",change(removeSubgroup=past),400)
    eq("one audit entry identifies the removal",sql_one(f"""
        select count(*) from pp_audit where username='admin' and action='group-change'
        and target='{desk}' and detail='remove group {past}'"""),"1")
    eq("also package a child with a parent link",change(addSubgroup=local),200)
    eq("remove only the explicit grant",change(removeSubgroup=local),200)
    eq("the parent link remains",members(adm),sorted([local,keep]))
    package = export_shifts()
    with zipfile.ZipFile(io.BytesIO(package)) as z:
        xml = z.read("group/"+desk+".xml").decode()
        check("only the retained shift is exported",keep in xml and past not in xml and local not in xml)
    eq("import the revised groups",import_shifts(package),"COMPLETED")
    eq("the destination definition keeps only the late shift",target("GET",path)[1]["data"]["groups"],[keep])
    eq("the destination grants only the late shift",members(target),[keep])
    eq("deploy the earlier definition",import_shifts(original),"COMPLETED")
    eq("both shifts are now members",members(target),sorted([keep,past]))
    eq("reimport the removal",import_shifts(package),"COMPLETED")
    eq("reimport updates the packaged list",target("GET",path)[1]["data"]["groups"],[keep])
    eq("imports preserve existing local grants",members(target),sorted([keep,past]))

def exercise_saved_tests(adm, target, node, key):
    section("Saved cases travel with a rule")
    studio = "/suite/api/studio/"
    app = adm("POST",studio+"apps",dict(name="Case transport",prefix="XTC"))[1]["uuid"]
    rule = adm("POST",studio+"objects",dict(kind="rule",app=app,name="XTC_Seven",expression="7"))[1]["uuid"]
    path = studio+"objects/"+rule+"/tests"
    def run(client): return client("POST",studio+"apps/"+app+"/tests",{})[1]
    empty = run(adm)
    eq("empty is distinct from passing",(empty["status"],empty["ok"]),("empty",False))
    cli = node.cli("test",app,PAPILLON_URL=node.url,PAPILLON_API_KEY=key)
    check("empty pipeline does not pass",cli.returncode!=0 and "No test cases" in cli.stderr and json.loads(cli.stdout)["status"]=="empty")
    def package(name):
        cases = {"cases":[{"name":name,"assert":{"kind":"output","value":"7"}}]}
        assert adm("PUT",path,cases)[0]==200
        c,z,_ = adm.raw("GET",studio+"export/"+app)
        assert c==200,z
        with zipfile.ZipFile(io.BytesIO(z)) as archive:
            eq("only included tests",json.loads(archive.read("META-INF/papillon-tests.json")),{rule:cases})
        return z
    def deploy(z):
        c,job = target.form(DEP+"/deployments",{"name":"Cases","packageFileName":"cases.zip"},[("cases.zip",z)])
        assert c==200,job
        result = wait_for(target,"deployments",job["uuid"])
        assert result["status"]=="COMPLETED",result
    first,second = package("First"),package("Second")
    deploy(first)
    result=run(target)
    eq("imported cases run",(result["status"],result["rules"][0]["cases"][0]["name"]),("passed","First"))
    c,diff=target.form(DEP+"/comparisons",{"packageFileName":"tests.zip"},[("tests.zip",second)])
    assert c==200,diff
    eq("comparison notices test-only edits",next(x["status"] for x in diff["objects"] if x["uuid"]==rule),"CHANGED")
    deploy(second)
    eq("tests update independently of rule XML",target("GET",path)[1]["cases"][0]["name"],"Second")
    assert target("PUT",path,{"cases":[]})[0]==200
    deploy(first)
    eq("local removal survives reimport",target("GET",path)[1],{"cases":[]})
    c,diff=target.form(DEP+"/comparisons",{"packageFileName":"tests.zip"},[("tests.zip",second)])
    eq("comparison ignores cases that import would keep",next(x["status"] for x in diff["objects"] if x["uuid"]==rule),"UNCHANGED")


def assignment_history(adm, sql, sql_one, pid):
    # One shared task and one older task with only an owner.
    assert sql(f"""insert into pp_task(id,process,token,node,name,status,inputs,owner,deadline) values
        (-901,{pid},1,1,'private-task','completed','{{}}',null,now()-interval '1 day'),
        (-902,{pid},2,1,'private-task','completed','{{}}','ana',null);
        insert into pp_task_assignee values (-901,'user','ana'),(-901,'group','inspectors')""")
    model = sql_one(f"select model from pp_process where id={pid}")
    day = sql_one(f"select (started_at at time zone 'UTC')::date from pp_process where id={pid}")
    def verify(archived):
        c,p = adm("POST","/suite/api/studio/insights",{"from":day,"to":day,"models":[model]})
        assert c == 200, p
        eq("shared tasks count once, even after cleanup",(p["taskCount"],p["lateCount"]),(2,0))
        eq("final assignments survive cleanup",[(a["id"],a["all"]["count"],a["open"]["count"]) for a in p["people"]],
           [("inspectors",1,0),("ana",2,0)])
        eq("task drill lists one process",[(p["runs"][i]["id"],p["runs"][i]["archive"]) for i in p["taskRuns"]],[(str(pid),archived)])
    verify(False)
    return verify


def exercise_insight_versions(adm, sql):
    studio = "/suite/api/studio/"
    m = adm("POST",studio+"objects",dict(kind="processModel",name="Version labels"))[1]["uuid"]
    path = studio+"objects/"+m
    graph = adm("GET",path)[1]["model"]
    graph["nodes"][0].update(to=[dict(to=2)])
    graph["nodes"].append(dict(id=2,kind="core.4",name="First route",x=300,y=200,
                               rules=[dict(expr="true()",to=1)],to=[dict(to=1)]))
    def save():
        c,r = adm("PUT",path,dict(version=adm("GET",path)[1]["version"],model=graph))
        assert c == 200, r
    def report():
        c,r = adm("POST",studio+"insights",{"from":"2031-02-01","to":"2031-02-01","models":[m]})
        assert c == 200, r
        return r
    save()
    graph["nodes"][-1]["name"] = "Second route"
    save()
    graph["nodes"].pop()
    graph["nodes"][0].update(to=[dict(to=1)])
    save()
    assert sql(f"""insert into pp_process_archive(id,model,model_version,initiator,ended_at,summary)
        values (-340,'{m}',2,'admin','2031-02-01 00:01Z',
        '{{"startedAt":"2031-02-01T00:00:00Z","done":{{"2":2}},"paths":{{"2":{{"1":2}}}}}}');
        insert into pp_process(id,model,model_version,initiator,started_at,name,status,pvs,state)
        values (-341,'{m}',3,'admin','2031-02-01 00:00Z','','active','{{}}',
        '{{"done":{{"2":1}},"paths":{{"2":{{"1":1}}}}}}')""")
    p = report()
    eq("removed step split by version",[(s["version"],s["name"],s["count"]) for s in p["steps"]],
       [(2,"First route",2),(3,"Second route",1)])
    eq("gateway drills stay with their version",[(a["from"],[p["runs"][i]["id"] for i in a["taken"]["runs"]]) for a in p["paths"]],
       [("First route",["-340"]),("Second route",["-341"])])
    assert sql(f"delete from pp_object_version where uuid='{m}' and version=2")
    eq("pruned history has a neutral label",report()["paths"][0]["from"],"Step 2")
    assert sql("delete from pp_process_archive where id=-340; delete from pp_process where id=-341")


def exercise_archived_timings(adm, sql):
    studio="/suite/api/studio/"
    model=adm("POST",studio+"objects",dict(kind="processModel",name="Archived timing lab"))[1]["uuid"]
    def trimmed():
        c,r=adm("POST",studio+"insights",{"from":"2031-02-01","to":"2031-02-01","models":[model]})
        assert c==200,r
        return r["trimmedHistories"]
    assert sql(f"""insert into pp_process_archive(id,model,model_version,initiator,ended_at,summary)
        select -339,'{model}',1,'admin','2031-02-01 00:01Z',
        jsonb_build_object('status','completed','startedAt','2031-02-01T00:00:00Z',
          'done',jsonb_build_object('1',501),'visits',jsonb_agg(jsonb_build_array(1,10,1)))
        from generate_series(1,500)""")
    eq("older archive with a full window and extra completions",trimmed(),1)
    assert sql("update pp_process_archive set summary=jsonb_set(summary,'{visits_trimmed}','false') where id=-339")
    eq("untimed completion alone does not imply rollover",trimmed(),0)
    assert sql("update pp_process_archive set summary=jsonb_set(summary,'{visits_trimmed}','true') where id=-339")
    eq("archived rollover reported",trimmed(),1)
    assert sql("delete from pp_process_archive where id=-339")

def exercise_special_repair(adm, ben, sql, sql_one):
    section("Repair typed references")
    studio="/suite/api/studio/"
    app=adm("POST",studio+"apps",dict(name="Repair lab",prefix="RFX",generate=True))[1]
    group=next(o["uuid"] for o in app["made"] if o["name"]=="Users")
    mid=adm("POST",studio+"objects",dict(kind="processModel",name="RFX File review",app=app["uuid"]))[1]["uuid"]
    path=studio+"objects/"+mid
    obj=adm("GET",path)[1]
    m=obj["model"]
    m["pvs"]=[dict(name=k,type=t) for k,t in [("file","Document"),("files","Document?list"),("person","User"),("team","Group"),("destination","Folder")]]
    m["nodes"]=[dict(id=0,kind="core.0",name="Start",to=[dict(to=1)]),
        dict(id=1,kind="internal.17",name="Check",assignees=[dict(kind="user",value="ben")],to=[dict(to=2)]),
        dict(id=2,kind="core.1",name="End")]
    c,r=adm("PUT",path,dict(version=obj["version"],model=m))
    assert c==200,r
    pid=adm("POST",path+"/start",dict(inputs={}))[1]["id"]
    url=f"/suite/api/processes/{pid}/repair"
    doc=adm.upload("first.txt",b"first")
    other=adm.upload("second.txt",b"second")
    assert sql("insert into pp_folder(id,name,created_by) values ('repair-box','Box','admin')")
    revision=adm("GET",url)[1]["revision"]
    def edit(who=adm,**changes):
        return who("POST",url,dict(revision=revision,action="edit",variables=changes))
    eq("ordinary assignee cannot edit",edit(ben,file=doc)[0],403)
    version=adm("GET",path)[1]["version"]
    c,r=adm("PUT",path,dict(version=version,roles={"ADMIN_OWNER":{"users":["admin","ben"]}}))
    assert c==200,r
    eq("model administrator can repair",ben("GET",url)[0],200)
    eq("cannot grant access to another user's file",edit(ben,files=[doc])[0],400)
    eq("private runtime folder refused",edit(ben,destination="repair-box")[0],400)
    for k,v in [("file","missing"),("files",[doc,group]),("person","unknown-user"),("team",doc),("destination",group),("file",{"$obj":"document","id":doc})]:
        eq("refuse invalid "+k,edit(**{k:v})[0],400)
    changes=dict(file=doc,files=[other,doc],person="ben",team=group,destination="repair-box")
    c,r=edit(**changes)
    assert c==200,r
    eq("stale repair rejected",edit(file=None)[0],409)
    eq("repair values reopen as plain IDs",{v["name"]:v["value"] for v in adm("GET",url)[1]["variables"]},changes)
    saved=json.loads(sql_one(f"select pvs from pp_process where id={pid}"))
    eq("stored references are typed",[saved[k]["$obj"] for k in ("file","person","team","destination")],["document","user","group","folder"])
    eq("document list keeps order and types",saved["files"],[{"$obj":"document","id":i} for i in (other,doc)])
    eq("repair keeps wait",sql_one(f"select status from pp_task where process={pid}"),"assigned")
    audit=json.loads(sql_one(f"select detail from pp_audit where target='{pid}' and action='process-edit' order by id desc limit 1"))
    eq("the audit names the references set",audit["references"],dict(file=["document "+doc],files=["document "+other,"document "+doc],person=["user ben"],team=["group "+group],destination=["folder repair-box"]))
    eq("cancel repair fixture",adm("POST",f"/suite/api/admin/processes/{pid}/cancel",{})[0],200)

def exercise_generated(adm, ben, sql, sql_one, dee):
    section("Generate record actions and summary")
    studio = "/suite/api/studio/"
    path = studio+"objects/"
    c, app = adm("POST",studio+"apps",{"name":"Fleet lab","prefix":"FLX","generate":True})
    assert c==200,app
    kit = {x["name"]:x["uuid"] for x in app["made"]}
    def make(name, extra):
        fields = [{"name":"id","type":"Integer","key":True},{"name":"title","type":"Text","label":"Title"}]+extra
        c,r=adm("POST",studio+"objects",{"app":app["uuid"],"kind":"recordType","name":"FLX "+name,"table":"flx_"+name.lower(),"fields":fields})
        assert c==200,r
        return r["uuid"]
    def obj(rt): return adm("GET",path+rt)[1]
    def generate(rt, **request):
        return adm("POST",path+rt+"/generate",{"version":obj(rt)["version"],**request})
    area=make("Zone",[])
    car=make("Car",[{"name":"zone","label":"Zone","type":"Integer"}])
    def link(rt,kind,i,target,k):
        o=obj(rt)
        rel={"name":"related","type":kind,"from":o["data"]["fields"][i]["uuid"],"target":target,"to":obj(target)["data"]["fields"][k]["uuid"]}
        c,r=adm("PUT",path+rt,{"version":o["version"],"lists":{"relationships":[rel],"headerColor":"#384659"}})
        assert c==200,r
    link(area,"ONE_TO_MANY",0,car,2)
    link(car,"MANY_TO_ONE",2,area,0)
    assert sql("insert into appdata.flx_zone (id,title) values (8,'North'),(9,'South')")
    assert sql("alter table appdata.flx_car alter column title set not null")
    for widget in ["dropdownField","radioButtonField","checkboxField","multipleDropdownField"]:
        expression = f"""a!localVariables(local!zone, a!{widget}(label: "Region",
          data: a!recordData(recordType: 'recordType!FLX Zone', filters: a!queryFilter(
            field: 'recordType!FLX Zone.fields.id', operator: "=", value: 8)),
          choiceLabel: 'recordType!FLX Zone.fields.title', choiceValue: 'recordType!FLX Zone.fields.id',
          value: local!zone, saveInto: local!zone))"""
        x = Screen(adm,kind="preview",expression=expression)
        check(widget+" honors filters", "North" in x.text() and "South" not in x.text(),x.r)
        value = {"recordChoice":8}
        many = widget in ("checkboxField","multipleDropdownField")
        c,r=x.send("Region",[value] if many else value)
        check(widget+" saves the typed key",c==200 and find(x.ui,labelled("Region"))["value"]==([8] if many else 8),r)
    plural = expression.replace("choiceLabel:", "choiceLabels:").replace("choiceValue:", "choiceValues:")
    x = Screen(adm,kind="preview",expression=plural)
    eq("plural record fields reject unoffered keys", x.send("Region",[{"recordChoice":9}])[0],400)
    eq("plural record fields accept offered keys", x.send("Region",[{"recordChoice":8}])[0],200)

    log = make("Journal",[{"name":"stamp","type":"DateTime"},{"name":"author","type":"Text"}])
    assert sql("insert into appdata.flx_journal(id,title,stamp) values (1,'Arrived','2025-01-02'),(2,'Departed','2025-01-03')")
    history = """a!eventHistoryListField(eventData: {a!eventData(
        recordType: 'recordType!FLX Journal', timestamp: 'recordType!FLX Journal.fields.stamp',
        eventTypeName: upper(fv!data['recordType!FLX Journal.fields.title']),
        filters: a!queryFilter(field:'recordType!FLX Journal.fields.id', operator:"=", value:1))})"""
    x = Screen(adm,kind="preview",expression=history)
    eq("event labels use the filtered row", [e["label"] for e in x.ui["events"]], ["ARRIVED"])
    x = Screen(adm,kind="preview",expression=history.replace("value:1", "value:9"))
    eq("no event rows do not evaluate the label", x.ui["events"], [])
    assert sql("insert into appdata.flx_journal(id,title,stamp) select i,'Log '||i,'2025-01-04' from generate_series(3,103) i")
    x = Screen(adm,kind="preview",expression=history.replace('operator:"="','operator:">="'))
    eq("first hundred events", (len(x.ui["events"]),x.ui["more"]), (100,True))
    request = dict(screen=x.r["screen"],id=x.ui["#id"],historyPage=1)
    c,last = adm("POST","/suite/api/event",request)
    eq("page through timestamp ties", (c,[e["label"] for e in last["events"]],last["more"]), (200,["LOG 103","DEPARTED","ARRIVED"],False))
    source = history.split("{")[1].split("}")[0]
    pair = source.replace('operator:"="','operator:">="').replace("value:1","value:3") + "," + source
    x = Screen(adm,kind="preview",expression=history.replace(source,pair))
    eq("one global event page", (len(x.ui["events"]),x.ui["more"]), (100,True))
    last = adm("POST","/suite/api/event",dict(request,screen=x.r["screen"],id=x.ui["#id"]))[1]
    eq("older source waits", ([e["label"] for e in last["events"]],last["more"]), (["LOG 103","ARRIVED"],False))
    x = Screen(adm,kind="preview",expression=history.replace(source,",".join([source]*21)))
    eq("event source limit",len(x.ui["events"]),20)
    pair = source.replace('operator:"="','operator:"<="').replace("value:1","value:50") + "," + source.replace('operator:"="','operator:">"').replace("value:1","value:50")
    x = Screen(adm,kind="preview",expression=history.replace(source,pair))
    eq("two short sources fill more than one page",(len(x.ui["events"]),x.ui["more"]),(100,True))
    last = adm("POST","/suite/api/event",dict(request,screen=x.r["screen"],id=x.ui["#id"]))[1]
    eq("final events after merging short sources",([e["label"] for e in last["events"]],last["more"]),(["LOG 103","DEPARTED","ARRIVED"],False))
    eq("negative history page refused",adm("POST","/suite/api/event",dict(request,historyPage=-1))[0],400)
    eq("history stops at 5,000 events",adm("POST","/suite/api/event",dict(request,historyPage=50))[0],400)
    section("Replies on event records")
    def viewers(users):
        c,r=adm("PUT",path+log,dict(version=obj(log)["version"],roles={"record_type_viewer":{"users":users}}))
        assert c==200,r
    assert sql("update appdata.flx_journal set author='ben' where id=1")
    viewers(["ben","dee"])
    comments = history.replace("eventTypeName:", "user:'recordType!FLX Journal.fields.author', comment:'recordType!FLX Journal.fields.title', eventTypeName:")
    def timeline(person, expr=comments): return Screen(person,kind="preview",expression=expr)
    def reply(x, message, thread=None, **extra):
        return x.c("POST","/suite/api/event",dict(screen=x.r["screen"],id=x.ui["#id"],historyPage=0,
            reply=dict(thread=thread or x.ui["events"][0]["thread"],message=message,**extra)))
    def alerts(person): return person("GET","/suite/api/home")[1]["replyAlerts"]
    first = timeline(adm)
    assert first.ui["events"],first.r
    check("record lookup stays on server", "source" not in first.ui["events"][0])
    eq("invalid thread",reply(first,"guess","other")[0],403)
    eq("empty reply",reply(first,"   ")[0],400)
    eq("reply size bound",reply(first,"a"*2001)[0],400)
    eq("reply as current reader",reply(first,"Welcome")[0],200)
    eq("original author notified", [m["comment"] for m in alerts(ben)], ["Welcome"])
    eq("no self notification",alerts(adm),[])
    other = timeline(dee,comments.replace("eventTypeName:", "allowUsersToReply:false,eventTypeName:"))
    eq("read-only history shares replies",[m["comment"] for m in other.ui["events"][0]["replies"]],["Welcome"])
    eq("read-only enforced",reply(other,"No")[0],403)
    opened = timeline(dee)
    eq("second participant",reply(opened,"Thanks",key="press-1")[0],200)
    eq("a repeated press keeps one reply",(reply(opened,"Thanks",key="press-1")[0],sql_one("select count(*) from pp_event_reply where key='press-1'")),(200,"1"))
    eq("first respondent notified",[m["comment"] for m in alerts(adm)],["Thanks"])
    eq("one alert per discussion",[m["comment"] for m in alerts(ben)],["Thanks"])
    aid = alerts(adm)[0]["id"]
    adm("POST",f"/suite/api/reply-alerts/{aid}/dismiss",{})
    eq("dismiss reply alert",alerts(adm),[])
    rule = dict(everyone=True,expr="a!queryFilter(field:'recordType!FLX Journal.fields.id',operator:\"<>\",value:1)")
    c,r=adm("PUT",path+log,dict(version=obj(log)["version"],lists={"rowSecurity":[rule]}))
    assert c==200,r
    eq("row rule hides existing alert",alerts(ben),[])
    eq("open screen loses reply access",reply(opened,"Too late")[0],403)
    eq("another reply",reply(first,"Done")[0],200)
    eq("the hidden alert is gone for good",sql_one("select count(*) from pp_reply_alert where username='ben'"),"0")
    eq("no new notification for removed participants",sql_one("select count(*) from pp_reply_alert where reply=(select max(id) from pp_event_reply)"),"0")
    eq("thread order across screens",[m["actor"] for m in timeline(adm).ui["events"][0]["replies"]],["admin","dee","admin"])
    assert sql("update appdata.flx_journal set title='Replaced' where id=1")
    eq("old comment cannot receive new replies",reply(first,"Stale")[0],403)
    eq("an edited comment keeps its replies",[m["comment"] for m in timeline(adm).ui["events"][0]["replies"]],["Welcome","Thanks","Done"])
    c,r=adm("PUT",path+log,dict(version=obj(log)["version"],lists={"rowSecurity":[]}))
    assert c==200,r
    replacement=timeline(adm)
    eq("reply to replacement",reply(replacement,"New discussion")[0],200)
    eq("which joins the same discussion",[m["comment"] for m in timeline(dee).ui["events"][0]["replies"]],["Welcome","Thanks","Done","New discussion"])
    eq("alerts outlive an edit too",[m["comment"] for m in alerts(dee)],["New discussion"])
    other_comments=comments.replace("value:1","value:2")
    second=timeline(adm,other_comments)
    # A node from before discussions had a time keeps replies under the comment's text
    assert sql(f"""insert into pp_event_reply(thread,author,message) values ('{second.ui["events"][0]["thread"]}','admin','Legacy')""")
    eq("older replies still show",[m["comment"] for m in timeline(adm,other_comments).ui["events"][0]["replies"]],["Legacy"])
    eq("reply to another record",reply(second,"Keep me")[0],200)
    assert sql(f"""
        create table flx_hold (journal bigint references appdata.flx_journal(id));
        insert into flx_hold values (2)""")
    def remove_journal(*ids):
        records=",".join(f"'recordType!FLX Journal'(id:{i})" for i in ids)
        x=Screen(adm,kind="preview",expression=f'a!buttonWidget(label:"Delete",saveInto:a!deleteRecords(records:{{{records}}}))')
        return x.send("Delete")[0]
    def discussion():
        return sql_one(f"""select count(distinct r.id),count(a.reply) from pp_event_reply r left join pp_reply_alert a on a.reply=r.id
            where r.rt='{log}' and r.record_id='1'""")
    eq("second delete blocked",remove_journal(1,2),400)
    eq("rollback keeps the discussion and its alerts",discussion(),"4|2")
    eq("delete event record",remove_journal(1),200)
    eq("delete clears all comments' replies and alerts",discussion(),"0|0")
    assert sql("insert into appdata.flx_journal(id,title,stamp,author) values (1,'Arrived','2025-01-02','ben')")
    eq("reused key and comment start empty",timeline(adm).ui["events"][0]["replies"],[])
    eq("other record and legacy replies survive",[m["comment"] for m in timeline(adm,other_comments).ui["events"][0]["replies"]],["Legacy","Keep me"])
    assert sql("drop table flx_hold; delete from appdata.flx_journal where id=2")
    eq("delete missing event",remove_journal(2),200)
    eq("no cleanup for a direct SQL delete",sql_one(f"select count(*) from pp_event_reply where rt='{log}' and record_id='2'"),"1")
    title=second.ui["events"][0]["comment"].replace("'","''")
    assert sql(f"insert into appdata.flx_journal(id,title,stamp,author) values (2,'{title}','2025-03-04','ben')")
    eq("a later record with that key and comment starts empty",timeline(adm,other_comments).ui["events"][0]["replies"],[])
    assert sql("delete from appdata.flx_journal where id=2")
    assert sql("create table appdata.flx_country(code text primary key, title text, rate numeric, day date)")
    fields = adm("GET",studio+"tables/flx_country")[1]
    c,country=adm("POST",studio+"objects",dict(app=app["uuid"],kind="recordType",name="FLX Country",table="flx_country",fields=fields,importTable=True))
    assert c==200,country
    country=country["uuid"]
    c,r=generate(country,actions=["Create","Update"])
    assert c==200,r
    create=next(a for a in obj(country)["data"]["actions"] if a["key"]=="create")
    def create_country():
        return Screen(adm,kind="start",model=create["target"],recordType=country,action=create["uuid"])
    x=create_country()
    check("natural key required",x.send("Submit")[1].get("problems"),x.r)
    for label,v in [("code","BE"),("title","Belgium"),("rate",1.25),("day","2026-12-17"),("Submit",None)]:
        c,r=x.send(label,v)
        assert c==200,r
    eq("natural key written",sql_one("select code,title from appdata.flx_country"),"BE|Belgium")
    x=create_country()
    assert x.send("code","BE")[0]==200
    check("duplicate key blocks Create", "already exists" in str(x.send("Submit")[1].get("problems")))
    eq("duplicate Create never updates",sql_one("select title from appdata.flx_country"),"Belgium")
    for field,key in [("rate",{"$dec":1.25}),("day",{"$date":"2026-12-17"})]:
        expr = f"""a!localVariables(local!key, a!dropdownField(label:"Key",data:'recordType!FLX Country',
          choiceLabel:'recordType!FLX Country.fields.title',choiceValue:'recordType!FLX Country.fields.{field}',
          value:local!key,saveInto:local!key))"""
        x=Screen(adm,kind="preview",expression=expr)
        eq(field+" typed key offered",find(x.ui,labelled("Key"))["choiceValues"],[key])
        c,r=x.send("Key",{"recordChoice":key})
        check(field+" recordChoice round trip",c==200 and find(x.ui,labelled("Key"))["value"]==key,r)
    assert sql("insert into appdata.flx_zone select i,'Zone '||i from generate_series(10,5010) i")
    expr = """a!localVariables(local!zone:5010,a!dropdownField(label:"Zone",data:'recordType!FLX Zone',
        choiceLabel:'recordType!FLX Zone.fields.title',choiceValue:'recordType!FLX Zone.fields.id',
        value:local!zone,saveInto:local!zone))"""
    x=Screen(adm,kind="preview",expression=expr)
    field=find(x.ui,labelled("Zone"))
    eq("first 5000 keys plus the saved selection",field["choiceValues"],list(range(8,5008))+[5010])
    eq("saved label outside the list",field["choiceLabels"][-1],"Zone 5010")
    check("unoffered key cannot be submitted",x.send("Zone",{"recordChoice":5009})[0]!=200)
    eq("saved key remains selectable",x.send("Zone",{"recordChoice":5010})[0],200)
    eq("last loaded key saves",x.send("Zone",{"recordChoice":5007})[0],200)
    eq("previous selection drops out on redraw",find(x.ui,labelled("Zone"))["choiceValues"][-1],5007)
    check("previous selection is no longer offered",x.send("Zone",{"recordChoice":5010})[0]!=200)
    numeric=Screen(adm,kind="preview",expression=expr.replace("fields.title","fields.id"))
    eq("numeric saved label",find(numeric.ui,labelled("Zone"))["choiceLabels"][-1],"5010")
    filtered=expr.replace("data:'recordType!FLX Zone'", """data:a!recordData(recordType:'recordType!FLX Zone',
        filters:a!queryFilter(field:'recordType!FLX Zone.fields.id',operator:"<",value:5010))""")
    x=Screen(adm,kind="preview",expression=filtered)
    check("lookup keeps the field filter",5010 not in find(x.ui,labelled("Zone"))["choiceValues"])
    check("filtered saved key cannot be reselected",x.send("Zone",{"recordChoice":5010})[0]!=200)
    picker=Screen(adm,kind="preview",expression="""a!localVariables(local!p,a!pickerFieldRecords(label:"Find",
        recordType:'recordType!FLX Zone',value:local!p,saveInto:local!p))""")
    c,result=adm("POST","/suite/api/event",dict(screen=picker.r["screen"],id=picker.ui["#id"],suggest="Zone",page=200))
    eq("last suggestion page exposes only labels",result["suggestions"],[dict(label="Zone 5010")])
    pick=dict(q="Zone",at=0,page=200,label="Zone 5010")
    eq("picker checks the page",picker.send("Find",dict(keep=[],add=dict(pick,page=0)))[0],400)
    eq("picker accepts a later suggestion",picker.send("Find",dict(keep=[],add=pick))[0],200)
    eq("picker saves the identifier",picker.ui["value"],5010)
    def preview(**kw):
        return adm("POST",path+car+"/preview",dict(version=obj(car)["version"],**kw))
    eq("last page of related rows",[x["value"] for x in preview(action="choices",field="zone",page=100)[1]["choices"]],[5008,5009,5010])
    eq("editor searches visible related rows",preview(action="choices",field="zone",page=0,search="Zone 5009")[1],
       dict(choices=[dict(value=5009,label="Zone 5009")],more=False))
    eq("negative related page refused",preview(action="choices",field="zone",page=-1)[0],400)
    eq("related row beyond 5000 saves",preview(action="add",row=dict(title="Late",zone=5010))[0],200)
    eq("late choice persists",sql_one("select zone from appdata.flx_car where title='Late'"),"5010")
    assert sql("truncate appdata.flx_car restart identity")
    assert sql("delete from appdata.flx_zone where id>=10")
    eq("editor rejects a stale search hit",preview(action="add",row=dict(title="Stale",zone=5009))[0],400)
    c,r=generate(area,summary=True)
    assert c==200,r
    eq("preserve populated summary",generate(area,summary=True)[0],409)
    c,r=generate(car,actions=["Create","Update","Delete"])
    assert c==200,r
    eq("duplicate actions refused",generate(car,actions=["Create"])[0],409)
    eq("late action conflict rolls back summary",generate(car,summary=True,actions=["Update"])[0],409)
    eq("no orphaned summary interface",sql_one("select count(*) from pp_object where name='FLX_Car_Summary'"),"0")
    objects={x["name"]:x for x in adm("GET",studio+"objects?app="+app["uuid"])[1]}
    eq("model folder",objects["FLX Create Car"]["parent"],kit["Process Models"])
    eq("interface folder",objects["FLX_Car_Update"]["parent"],kit["Rules & Constants"])
    actions={a["key"]:a for a in obj(car)["data"]["actions"]}
    def start(key,who=ben):
        a=actions[key]
        return Screen(who,kind="start",model=a["target"],recordType=car,action=a["uuid"],id=None if key=="create" else 1)
    check("outside user cannot launch",start("create").status!=200)
    eq("join application users",adm("POST","/suite/api/admin/groups/"+kit["Users"]+"/members",{"id":"ben"})[0],200)
    def rows():return sql_one("select id,title,zone from appdata.flx_car")
    def send(x,label,v=None):
        c,r=x.send(label,v)
        assert c==200 and not r.get("problems"),r
        return r
    x=start("create")
    assert x.status==200,x.r
    check("relationship choices", "North" in x.text() and "South" in x.text(),x.r)
    check("required field prevents submission",x.send("Submit")[1].get("problems"))
    send(x,"Cancel")
    eq("cancel skips write",rows(),"")
    x=start("create")
    assert sql("delete from appdata.flx_zone where id=9")
    check("stale choice refused",x.send("Zone",{"recordChoice":9})[0]!=200)
    send(x,"Title","Coupe")
    send(x,"Zone",{"recordChoice":8})
    send(x,"Submit")
    eq("create writes selected identifier",rows(),"1|Coupe|8")
    trip=make("Trip",[{"name":"car","type":"Integer"}])
    link(trip,"MANY_TO_ONE",2,car,0)
    assert sql("insert into appdata.flx_trip(id,title,car) values (1,'Commute',1),(2,'Walk',null)")
    nested = """a!textField(label:"Destination",value:rv!record['recordType!FLX Trip.relationships.related']
        ['recordType!FLX Car.relationships.related.fields.title'],readOnly:true)"""
    c,r=adm("PUT",path+trip,{"version":obj(trip)["version"],"lists":{"views":[dict(name='"Detail"',url="detail",ui=nested)]}})
    assert c==200,r
    def destination(i): return Screen(adm,kind="record",type=trip,id=i).text()
    check("nested summary loads the related zone","North" in destination(1))
    check("no car does not inherit another row's zone","North" not in destination(2))
    detail=Screen(ben,kind="record",type=area,id=8)
    check("summary includes related car and header","Coupe" in detail.text() and detail.r["record"]["headerColor"]=="#384659",detail.r)
    listed=Screen(ben,kind="recordList",type=car)
    eq("create appears on list",[a["title"] for a in listed.r["record"]["actions"]],["Create Car"])
    single=Screen(ben,kind="record",type=car,id=1)
    eq("Users can only update",[a["title"] for a in single.r["record"]["actions"]],["Update Car"])
    check("Users cannot open Delete",start("delete").status!=200)
    check("Users cannot start Delete model directly",Screen(ben,kind="start",model=actions["delete"]["target"]).status!=200)
    def visibility(expr):
        o=obj(car)
        for a in o["data"]["actions"]:
            if a["key"]=="update": a["visible"]=expr
        c,r=adm("PUT",path+car,dict(version=o["version"],lists=dict(actions=o["data"]["actions"])))
        assert c==200,r
    visibility("""rv!record['recordType!FLX Car.relationships.related.fields.title'] = "North" """)
    x=start("update")
    send(x,"Title","Roadster")
    send(x,"Submit")
    eq("related visibility does not invalidate Update",rows(),"1|Roadster|8")
    visibility("")
    o=obj(car)
    live=dict(name="checked",type="DateTime",custom=True,expr="now()")
    c,r=adm("PUT",path+car,dict(version=o["version"],lists=dict(fields=o["data"]["fields"]+[live])))
    assert c==200,r
    stale=start("update")
    send(stale,"Title","Stale")
    cancel=start("update")
    x=start("update")
    check("update receives record","Roadster" in x.text(),x.r)
    send(x,"Title","Sedan")
    time.sleep(1.05)  # now() must differ even at whole-second precision.
    send(x,"Submit")
    eq("Update with now() preserves key",rows(),"1|Sedan|8")
    c,r=stale.send("Submit")
    check("stale update refused",c==409 and "changed" in str(r),r)
    send(cancel,"Cancel")
    eq("stale submit and cancel preserve newer row",rows(),"1|Sedan|8")
    eq("join application administrators",adm("POST","/suite/api/admin/groups/"+kit["Administrators"]+"/members",{"id":"ben"})[0],200)
    check("cancel stays on record",not send(start("delete"),"Cancel").get("recordGone"))
    eq("cancel preserves row",rows(),"1|Sedan|8")
    left,right=start("update"),start("update")
    send(left,"Title","Wagon")
    send(right,"Title","Truck")
    replies=race(left,right,lambda form:form.send("Submit"))
    eq("simultaneous updates have one winner",sorted(c for c,_ in replies),[200,409])
    eq("winner persisted",rows(),"1|"+("Wagon" if replies[0][0]==200 else "Truck")+"|8")
    # Put a human wait on the generated Submit path. Each task resumes in a new transaction.
    update=actions["update"]["target"]
    o=obj(update)
    model=o["model"]
    gate=next(n for n in model["nodes"] if n["id"]==1)
    gate["defaultTo"]=4
    next(edge for edge in gate["to"] if edge["to"]==2)["to"]=4
    model["nodes"].append(dict(id=4,kind="internal.17",name="Review",x=350,y=120,
        assignees=[dict(kind="user",value="ben")],to=[dict(to=2)]))
    c,r=adm("PUT",path+update,dict(version=o["version"],model=model))
    assert c==200,r
    def waiting(title):
        x=start("update")
        send(x,"Title",title)
        send(x,"Submit")
        pid,tid=sql_one(f"select p.id,t.id from pp_process p join pp_task t on p.id=t.process where p.model='{update}' and t.status='assigned' order by p.id desc limit 1").split("|")
        return pid,Screen(ben,kind="task",id=int(tid))
    pid,task=waiting("Too late")
    assert sql("update appdata.flx_car set title='Newer' where id=1")
    send(task,"Done")
    eq("concurrent edit survives task completion",rows(),"1|Newer|8")
    eq("conflict pauses at Write Records",sql_one(f"select status,state->'tokens'->0->>'node' from pp_process where id={pid}"),"paused|2")
    repair=f"/suite/api/processes/{pid}/repair"
    current=adm("GET",repair)[1]
    c,r=adm("POST",repair,dict(action="resume",token=current["tokens"][0]["id"],revision=current["revision"],
        variables=dict(papillonOriginal=dict(id=1,title="Newer",zone=8))))
    assert c==200,r
    eq("repair cannot replace the opening snapshot",rows(),"1|Newer|8")
    eq("retry still paused",sql_one(f"select status from pp_process where id={pid}"),"paused")
    eq("cancel conflicted process",adm("POST",f"/suite/api/admin/processes/{pid}/cancel",{})[0],200)
    pid,task=waiting("Cancelled")
    eq("cancel waiting Update",adm("POST",f"/suite/api/admin/processes/{pid}/cancel",{})[0],200)
    check("cancelled task cannot submit",task.send("Done")[0]>=400)
    eq("cancelled process never writes",rows(),"1|Newer|8")
    pid,task=waiting("Approved")
    assert sql("update appdata.flx_zone set title='West' where id=8")
    time.sleep(1.05)
    send(task,"Done")
    eq("unchanged base fields allow delayed write",rows(),"1|Approved|8")
    eq("delayed update completed",sql_one(f"select status from pp_process where id={pid}"),"completed")
    pid,task=waiting("Removed")
    assert sql("delete from appdata.flx_car where id=1")
    send(task,"Done")
    eq("deleted row is never recreated",rows(),"")
    eq("missing row pauses the write",sql_one(f"select status from pp_process where id={pid}"),"paused")
    eq("cancel missing row process",adm("POST",f"/suite/api/admin/processes/{pid}/cancel",{})[0],200)
    assert sql("insert into appdata.flx_car(id,title,zone) values (1,'Approved',8)")
    # Wake a real timer job only after a separate writer has committed.
    o=obj(update)
    model=o["model"]
    wait=next(n for n in model["nodes"] if n["id"]==4)
    wait.update(kind="core.7",name="Wait",assignees=[],timers=[dict(amounts=[["minutes","10"]],absolute="",to=None)])
    c,r=adm("PUT",path+update,dict(version=o["version"],model=model))
    assert c==200,r
    x=start("update")
    send(x,"Title","Delayed")
    send(x,"Submit")
    pid=sql_one(f"select id from pp_process where model='{update}' and status='active' order by id desc limit 1")
    assert pid
    assert sql("update appdata.flx_car set title='Latest' where id=1")
    assert sql(f"update pp_job set run_at=now() where kind='timer' and payload->>'process'='{pid}'")
    check("worker pauses stale timer update",until(lambda:sql_one(f"select status from pp_process where id={pid}")=="paused"))
    eq("timer preserves intervening edit",rows(),"1|Latest|8")
    eq("cancel stale timer process",adm("POST",f"/suite/api/admin/processes/{pid}/cancel",{})[0],200)
    check("delete returns to list",send(start("delete"),"Delete").get("recordGone"))
    eq("confirmed delete removes row",rows(),"")
    return car

def exercise_exported(adm, ben, sql, sql_one):
    """What real exported applications lean on: aggregated fields, pickers, chart links, dates and action names."""
    section("Habits of exported applications")
    studio = "/suite/api/studio/"
    path = studio+"objects/"
    c, app = adm("POST",studio+"apps",{"name":"Greenhouse lab","prefix":"GHX","generate":True})
    assert c==200,app
    kit = {x["name"]:x["uuid"] for x in app["made"]}
    def make(name, extra):
        c,r=adm("POST",studio+"objects",{"app":app["uuid"],"kind":"recordType","name":"GHX "+name,"table":"ghx_"+name.lower(),"fields":[{"name":"id","type":"Integer","key":True},{"name":"title","type":"Text"}]+extra})
        assert c==200,r
        return r["uuid"]
    def obj(rt): return adm("GET",path+rt)[1]
    def put(rt, client=adm, **lists): return client("PUT",path+rt,{"version":obj(rt)["version"],"lists":lists})
    bed=make("Bed",[])
    plant=make("Plant",[{"name":"bed","type":"Integer"},{"name":"height","type":"Integer"},{"name":"planted","type":"DateTime"}])
    f={x["name"]:x["uuid"] for x in obj(plant)["data"]["fields"]}; g={x["name"]:x["uuid"] for x in obj(bed)["data"]["fields"]}
    for rt,kind,a,to,b in [(bed,"ONE_TO_MANY",g["id"],plant,f["bed"]),(plant,"MANY_TO_ONE",f["bed"],bed,g["id"])]:
        c,r=put(rt,relationships=[{"name":"related","type":kind,"from":a,"target":to,"to":b}]); assert c==200,r
    assert sql("insert into appdata.ghx_bed (id,title) values (1,'North bed'),(2,'South bed'),(3,'Empty bed')")
    assert sql("insert into appdata.ghx_plant (id,title,bed,height,planted) values (1,'Fern',1,10,'2026-01-05'),(2,'Moss',1,2,'2026-01-20'),(3,'Reed',2,30,'2026-03-02'),(4,'Sedge',1,12,'2026-03-09')")
    def measure(fn, field, filters=""): return f"a!measure(function: \"{fn}\", field: 'recordType!GHX Bed.relationships.related.fields.{field}'{filters})"
    tall=""", filters: a!queryLogicalExpression(operator: "OR", filters: {a!queryFilter(field: 'recordType!GHX Plant.fields.height', operator: ">", value: 5)})"""
    c,r=put(bed,fields=obj(bed)["data"]["fields"]+[dict(name="tall",type="Integer",custom=True,expr=measure("COUNT","id",tall)),dict(name="total",type="Integer",custom=True,expr=measure("SUM","height"))])
    check("aggregated custom fields are accepted",c==200,r)
    eq("aggregated fields are never stored",sql_one("select count(*) from information_schema.columns where table_name='ghx_bed' and column_name like 'cf_%'"),"0")
    def value(expression, who=adm):
        c,r=who("POST",studio+"test",{"expression":expression}); assert c==200,r
        return r.get("value",r)
    def beds(extra="", who=adm, page="a!pagingInfo(1, 10, a!sortInfo('recordType!GHX Bed.fields.id', true))"):
        return Screen(who,kind="preview",expression=f"""a!localVariables(local!q: a!queryRecordType(recordType: 'recordType!GHX Bed', pagingInfo: {page}{extra}).data,
          a!textField(label: "Beds", readOnly: true, value: joinarray(a!forEach(local!q, fv!item['recordType!GHX Bed.fields.title'] & "=" & fv!item['recordType!GHX Bed.fields.tall'] & "/" & fv!item['recordType!GHX Bed.fields.total']), ", ")))""")
    shown=lambda x: find(x.ui,labelled("Beds"))["value"] if x.ui else x.r
    eq("counts and sums over related records",shown(beds()),"North bed=2/24, South bed=1/30, Empty bed=0/")
    eq("separate aggregates sort without multiplying rows",shown(beds(page="""a!pagingInfo(1, 3, {
        a!sortInfo('recordType!GHX Bed.fields.tall', true),a!sortInfo('recordType!GHX Bed.fields.total',false)})""")),
        "Empty bed=0/, South bed=1/30, North bed=2/24")
    eq("sort by an aggregated field",shown(beds(page="a!pagingInfo(1, 1, a!sortInfo('recordType!GHX Bed.fields.tall', false))")),"North bed=2/24")
    eq("filter by an aggregated field",shown(beds(""", filters: a!queryFilter(field: 'recordType!GHX Bed.fields.tall', operator: "=", value: 0)""")),"Empty bed=0/")
    assert sql("update appdata.ghx_plant set height=1 where id=4")
    eq("aggregated fields are always current",shown(beds()),"North bed=1/13, South bed=1/30, Empty bed=0/")
    eq("join application users",adm("POST","/suite/api/admin/groups/"+kit["Users"]+"/members",{"id":"ben"})[0],200)
    c,r=put(bed,views=[dict(name='"Summary"',url="summary",visible="",ui="a!textField(label: \"Tall\", readOnly: true, value: \"[\" & rv!record['recordType!GHX Bed.fields.tall'] & \"]\")")]); assert c==200,r
    tally=lambda: (lambda x: find(x.ui,labelled("Tall"))["value"] if x.ui else x.r)(Screen(ben,kind="record",type=bed,id=1,view="summary"))
    eq("a reader sees the count",tally(),"[1]")
    c,r=put(plant,rowSecurity=[dict(everyone=True,expr="""a!queryFilter(field: 'recordType!GHX Plant.fields.title', operator: "<>", value: "Fern")""")]); assert c==200,r
    eq("hidden rows aren't counted",tally(),"[0]")
    ordered = """a!localVariables(local!top: a!queryRecordType(recordType: 'recordType!GHX Bed',
        pagingInfo:a!pagingInfo(1,1,a!sortInfo('recordType!GHX Bed.fields.tall',false))).data[1],
        a!textField(label:"Beds", readOnly:true, value:local!top['recordType!GHX Bed.fields.title']))"""
    c,r=put(bed,views=obj(bed)["data"]["views"]+[dict(name='"Sorted"',url="sorted",visible="",ui=ordered)])
    assert c==200,r
    eq("sorting by count respects child visibility", shown(Screen(ben,kind="record",type=bed,id=1,view="sorted")), "South bed")
    # A rule that counts through the other type, which counts this one again
    c,r=put(plant,rowSecurity=[dict(everyone=True,expr="""a!queryFilter(field: 'recordType!GHX Plant.relationships.related.fields.tall', operator: ">", value: 0)""")]); assert c==200,r
    tally(); eq("a rule that leads back to itself doesn't stop the server",ben("GET","/suite/api/me")[0],200)
    c,r=put(plant,rowSecurity=[]); assert c==200,r
    c,r=put(bed,fields=obj(bed)["data"]["fields"]+[dict(name="loop",type="Integer",custom=True,expr=measure("COUNT","id",""", filters: a!queryFilter(field: 'recordType!GHX Plant.relationships.related.fields.loop', operator: ">", value: 0)"""))])
    if c==200: beds(); eq("nor does a field that measures itself",adm("GET","/suite/api/me")[0],200)
    else: check("a field can't measure itself",c==400,r)
    c,r=put(bed,fields=[x for x in obj(bed)["data"]["fields"] if x["name"]!="loop"]); assert c==200,r
    c,r=put(bed,fields=[{**x,"expr":measure("COUNT","id",""", filters: a!queryFilter(field: 'recordType!GHX Plant.fields.planted', operator: "<", value: now())""")} if x["name"]=="total" else x for x in obj(bed)["data"]["fields"]]); assert c==200,r
    eq("an aggregate can compare with the clock",shown(beds()),"North bed=1/3, South bed=1/1, Empty bed=0/0")

    section("Pickers")
    def picker(kind, extra): return Screen(adm,kind="preview",expression=f"""a!localVariables(local!v, {{a!{kind}(label: "Pick", value: local!v, saveInto: local!v, {extra}), a!textField(label: "Saved", readOnly: true, value: tostring(local!v))}})""")
    def suggest(x, text):
        i=find(x.ui,labelled("Pick"))["#id"]
        return x.c("POST","/suite/api/event",{"screen":x.r["screen"],"revision":x.r.get("revision",0),"id":i,"suggest":text})
    saved=lambda x: find(x.ui,labelled("Saved"))["value"]
    c,r=adm("POST",studio+"objects",{"app":app["uuid"],"kind":"rule","name":"GHX_Numbers","params":[{"name":"text","type":"Text"}],"expression":"""a!localVariables(local!ids: {11, 12, 21}, local!hit: where(a!forEach(local!ids, search(ri!text, "Number " & fv!item) > 0)), a!dataSubset(data: a!forEach(index(local!ids, local!hit, {}), "Number " & fv!item), identifiers: index(local!ids, local!hit, {})))"""})
    assert c==200,r
    x=picker("pickerFieldCustom","""selectedLabels: if(isnull(local!v), {}, "Number " & local!v), suggestFunction: rule!GHX_Numbers(text: _)""")
    assert x.status==200,x.r
    c,r=suggest(x,"number 1"); eq("a custom picker shows labels, never identifiers",r.get("suggestions"),[{"label":"Number 11"},{"label":"Number 12"}])
    c,r=x.send("Pick",{"keep":[],"add":{"q":"number 1","at":1,"label":"Number 12"}}); check("a suggestion is saved as its identifier",c==200 and saved(x)=="12",r)
    c,r=x.send("Pick",{"keep":[0],"add":{"q":"number 1","at":0,"label":"Number 99"}}); check("a made-up choice is refused",c!=200,r)
    c,r=x.send("Pick",{"keep":[]}); check("a choice can be taken away",c==200 and saved(x) in ("",None),r)
    x=picker("pickerFieldRecords","""recordType: 'recordType!GHX Plant', filters: a!queryFilter(field: 'recordType!GHX Plant.fields.bed', operator: "=", value: 1)""")
    eq("a record picker searches titles",[s["label"] for s in suggest(x,"mos")[1].get("suggestions",[])],["Moss"])
    eq("a record picker keeps to its filters",suggest(x,"reed")[1].get("suggestions"),[])
    c,r=x.send("Pick",{"keep":[],"add":{"q":"mos","at":0,"label":"Moss"}}); check("a record is saved as its key",c==200 and saved(x)=="2",r)
    x=picker("pickerFieldUsers",f"groupFilter: togroup(\"{kit['Users']}\")")
    if x.status==200:
        eq("a user picker offers the group's members",[s["id"] for s in suggest(x,"ben")[1].get("suggestions",[])],["ben"])
        eq("a user picker leaves others out",suggest(x,"admin")[1].get("suggestions"),[])
        check("someone outside the group can't be saved",x.send("Pick",[{"$obj":"user","id":"admin"}])[0]!=200)
        check("nor can something that isn't a person",x.send("Pick",[{"$obj":"folder","id":"anything"}])[0]!=200 and x.send("Pick",[{"$obj":"group","id":kit["Users"]}])[0]!=200)
    else: check("a user picker with a group filter opens",False,x.r)

    section("Charts")
    for source, flag, expected in [("'recordType!GHX Plant'", "", True), ("a!recordData(recordType: 'recordType!GHX Plant')", ", showRefreshButton: false", False), ("{1,2}", ", showRefreshButton: true", False)]:
        grid = Screen(adm, kind="preview", expression=f'a!gridField(label: "Plot", data: {source}, columns: a!gridColumn(label: "Index", value: fv!index){flag})')
        eq(f"grid refresh control for {source} {flag}", (find(grid.ui, labelled("Plot")) or {}).get("showRefreshButton"), expected)
    chart=lambda config: Screen(adm,kind="preview",expression=f"""a!localVariables(local!picked: "nothing", {{a!pieChartField(label: "By bed", data: 'recordType!GHX Plant', config: a!pieChartConfig({config})), a!textField(label: "Picked", readOnly: true, value: local!picked)}})""")
    x=chart("""primaryGrouping: a!grouping(field: 'recordType!GHX Plant.relationships.related.fields.title', alias: "bed"), link: a!dynamicLink(value: fv!selection.bed, saveInto: local!picked)""")
    pie=find(x.ui,labelled("By bed")) if x.ui else {}
    eq("a chart without measures counts records",sorted((s["label"],s["data"][0]) for s in pie.get("series",[])),[("North bed",3),("South bed",1)])
    link=find([s for s in pie.get("series",[]) if s["label"]=="South bed"],lambda v:v.get("#t")=="dynamicLink")
    check("each slice has its own link",link)
    c,r=x.event(link["#id"]); check("a slice's link reads fv!selection",c==200 and find(x.ui,labelled("Picked"))["value"]=="South bed",r)
    x=Screen(adm,kind="preview",expression="""a!lineChartField(label: "Planted", data: 'recordType!GHX Plant', config: a!lineChartConfig(primaryGrouping: a!grouping(field: 'recordType!GHX Plant.fields.planted', alias: "d", interval: "AUTO"), measures: {a!measure(function: "COUNT", field: 'recordType!GHX Plant.fields.id', alias: "n")}))""")
    line=find(x.ui,labelled("Planted")) if x.ui else {}
    eq("AUTO groups dates by month here",(line.get("categories"),line.get("series",[{}])[0].get("data")),(["Jan 2026","Mar 2026"],[2,2]))

def exercise_plan(adm, ben, ai, sql, sql_one, pr=None, designer=None):
    section("Application plan")
    studio = "/suite/api/studio/"
    draft = {"mode":"plan","prompt":"Track repairs", "document":{"name":"form.png","data":"iVBORw0KGgpmb3Jt"}}
    eq("plans explain when AI is off",adm("POST",studio+"ai/draft",draft)[0],409)
    import base64
    eq("provider image limit",adm("GET",studio+"ai",node=ai)[1]["pictureMiB"],5)
    for file, content, status in [("whiteboard.jpg",b"not a picture",400),("flow.gif",b"GIF89a",400),
                                   ("large.png",b"\x89PNG\r\n\x1a\n"+bytes((5 << 20)-7),413)]:
        bad = dict(draft, document=dict(name=file,data=base64.b64encode(content).decode()))
        eq("reject before metering "+file, adm("POST",studio+"ai/draft",bad,node=ai)[0],status)
    c, r = adm("POST", studio+"ai/draft", draft, node=ai)
    assert c == 200, (c, r)
    check("plan sends schema and optional picture", "additionalProperties" in AI_SEEN[-1]["messages"][0]["content"] and
          AI_SEEN[-1]["messages"][-1]["content"][0]["type"] == "image_url")
    eq("higher plan allowance respects provider ceiling",AI_SEEN[-1]["max_tokens"],8192)
    plan = r["plan"]
    eq("plan from provider", plan["prefix"], "RDX")
    c, r = adm("POST", studio+"ai/draft", dict(draft, current=json.dumps(plan), prompt="Revise it"), node=ai)
    check("provider sees editable prior plan", c == 200 and "Repair Desk" in str(AI_SEEN[-1]["messages"][-1]), r)
    eq("revision keeps original name and prefix",(r["plan"]["name"],r["plan"]["prefix"]),("Repair Desk","RDX"))
    check("bad persona editable",any("persona" in msg for msg in r["problems"]),r)
    eq("malformed provider plan refused", adm("POST", studio+"ai/draft", dict(draft, prompt="Invalid plan"), node=ai)[0], 502)
    eq("plan drafts count toward the same quota", adm("POST", studio+"ai/draft", draft, node=ai)[0],429)
    eq("plan audit counts the provider calls", sql_one("select count(*) from pp_audit where username='admin' and target='Application plan' and detail='asking'"), "3")
    if designer:
        assert sql("delete from pp_audit where username='dee' and action='ai skill'")
        c,r=designer("POST",studio+"ai/draft",dict(draft,prompt="Truncate plan"),node=ai)
        check("provider limit explained",c==502 and "token limit" in str(r),r)
        check("designer plan excludes personas","empty personas" in AI_SEEN[-1]["messages"][0]["content"])
        c,r=designer("POST",studio+"ai/draft",dict(draft,prompt="Revise it",prefix="ABC"),node=ai)
        check("typed prefix before schema check",c==200 and r["plan"]["prefix"]=="ABC",r)
        eq("designer needs administrator for personas",designer("POST",studio+"plans/build",plan)[0],403)
    build = studio+"plans/build"
    check("ordinary users cannot build", ben("POST",build,plan)[0] in (403,404))
    eq("invalid plan refused", adm("POST", build, dict(plan, pages=[]))[0], 400)
    # Fail the last create after tables and groups already exist within the transaction.
    assert sql("alter table pp_object add constraint plan_test check(name <> 'RDX Site')")
    try:
        check("late error fails the build", adm("POST", build, plan)[0] >= 400)
        eq("rollback removes the application and objects", sql_one("select count(*) from pp_object where name='Repair Desk' or name like 'RDX%'"), "0")
        eq("rollback removes the table", sql_one("select to_regclass('appdata.rdx_ticket') is null"), "t")
        eq("rollback removes object audits", sql_one("select count(*) from pp_audit where username='admin' and detail='Application plan'"), "0")
    finally:
        assert sql("alter table pp_object drop constraint plan_test")
    responses = race(adm.node, ai, lambda node: adm("POST",build,plan,node=node))
    eq("only one competing build succeeds", sorted(c for c,_ in responses), [200,409])
    r = next(body for c,body in responses if c == 200)
    eq("one successful build in the audit", sql_one("select count(*) from pp_audit where username='admin' and action='plan.build'"), "1")
    app_id = r["uuid"]
    objs = {o["name"]:o["uuid"] for o in adm("GET",studio+"objects?app="+r["uuid"])[1]}
    def folders(client):
        listed = client("GET",studio+"objects?app="+r["uuid"])[1]
        eq("generated objects in application",{o["uuid"] for o in listed},set(objs.values()))
        for o in listed:
            if o["kind"] in ("interface","processModel","constant","rule"):
                eq(o["name"]+" folder",o.get("parent"),objs["RDX "+("Process Models" if o["kind"]=="processModel" else "Rules & Constants")])
    folders(adm)
    if pr:
        before = len(AI_SEEN)
        check("text-only model explains disabled pictures", "ai.plan-images" in pr("GET",studio+"ai")[1]["pictureDisabled"])
        eq("disabled pictures rejected by server",pr("POST",studio+"ai/draft",draft)[0],400)
        for kind in ["expression", "interface"]:
            c, error = pr("POST", studio+"ai/draft", dict(draft,mode="draft",kind=kind))
            check(kind+" refuses pictures on a text-only model", c == 400 and "disabled" in str(error), error)
        eq("disabled pictures never sent",len(AI_SEEN),before)
        code,package,_=adm.raw("GET",studio+"export/"+r["uuid"])
        assert code==200,package[:200]
        code,job=pr.form(f"{DEP}/deployments",{"name":"Plan import","packageFileName":"plan.zip"},[("plan.zip",package)])
        assert code==200 and wait_for(pr,"deployments",job["uuid"])["status"]=="COMPLETED",job
        folders(pr)
    c, err = adm("POST", build, plan)
    check("retry lists conflicts", c == 409 and "RDX Ticket" in str(err) and "rdx_area" in str(err), err)
    for group in ["RDX Users","RDX Reviewers"]:
        eq("join "+group, adm("POST","/suite/api/admin/groups/"+objs[group]+"/members", {"id":"ben"})[0],200)
    check("sample data", "Workshop" in Screen(adm,kind="recordList",type=objs["RDX Area"]).text())
    for button, title in [("Decline","Broken shelf"),("Approve","New hinge")]:
        x = Screen(ben,kind="page",site="rdx",page="page2")
        assert x.status == 200,x.r
        assert x.send("title",title)[0]==200
        # Radio buttons send the one-based choice index. The first choice is Yes.
        for field, value in [("areaId", {"recordChoice":1}), ("estimate", 42.25), ("urgent", 1), ("due", "2027-06-30")]:
            c, r = x.send(field, value)
            assert c == 200, (field, r)
        c,r=x.send("Submit")
        check("start form submitted",c==200 and r.get("done"),r)
        task=until(lambda: next((t for t in ben("GET","/suite/api/tasks")[1] if t["name"]=="Check ticket"),None),5)
        assert task, "review task missing"
        review=Screen(ben,kind="task",id=task["id"])
        check("assigned reviewer sees entered values", title in review.text(),review.r)
        c,r=review.send(button)
        check("review "+button,c==200 and r.get("done"),r)
    listing=Screen(adm,kind="page",site="rdx",page="page1")
    check("only approved record listed","New hinge" in listing.text() and "Broken shelf" not in listing.text(),listing.r)
    dash=Screen(adm,kind="page",site="rdx",page="page3")
    check("generated dashboard opens",dash.status==200 and "Total RDX Ticket" in dash.text() and "New hinge" in dash.text(),dash.r)

    rt = objs["RDX Ticket"]
    detail = Screen(adm, kind="record", type=rt, id=1)
    check("summary shows the submitted record", "New hinge" in detail.text(), detail.r)
    data = adm("GET", studio+"objects/"+rt)[1]["data"]
    eq("many-to-one relationship resolved", data["relationships"][0]["target"], objs["RDX Area"])
    def missing_index():
        return any(f["check"]=="Unindexed relationship key" and f["uuid"]==objs["RDX Ticket"] and "areaid" in f["advice"]
                   for f in adm("GET","/suite/api/admin/health")[1]["findings"])
    check("relationship without an index",missing_index())
    assert sql("create index rdx_by_area on appdata.rdx_ticket(areaid,id)")
    check("leading composite key resolves the finding",not missing_index())
    actions = data["actions"]
    action = next(x for x in actions if x["key"]=="update")
    standalone = Screen(ben, kind="start", model=action["target"])
    check("edit requires a record", not find(standalone.ui, labelled("Submit")), standalone.r)
    edit = Screen(adm, kind="start", model=action["target"], recordType=rt, id=1, action=action["uuid"])
    check("edit opens with saved values", "New hinge" in edit.text(), edit.r)
    edit.send("title", "Replaced hinge")
    c,r=edit.send("Submit")
    check("edit submitted", c==200 and r.get("done"),r)
    eq("typed values survive approval and edit", sql_one("select areaid,estimate,urgent,due from appdata.rdx_ticket"), "1|42.25|t|2027-06-30")
    changed=Screen(adm,kind="recordList",type=rt)
    check("edit updates the same row","Replaced hinge" in changed.text() and "New hinge" not in changed.text(),changed.r)

    section("Add to an existing application")
    endpoint = studio+"plans/"+app_id
    req = dict(draft,app=app_id,prompt="Add a maintenance log",
               document=dict(name="diagram.JPG",data=base64.b64encode(b"\xff\xd8\xff"+bytes((5<<20)-3)).decode()))
    if designer:
        before = len(AI_SEEN)
        for method,path,payload in [("GET",endpoint,None),("POST",endpoint+"/build",plan),("POST",studio+"ai/draft",req)]:
            check("application editor required "+path,designer(method,path,payload,node=ai)[0] in (403,404))
        eq("unauthorized request never reaches AI",len(AI_SEEN),before)
    assert sql("delete from pp_audit where username='admin' and action='ai skill'")
    c,r=adm("POST",studio+"ai/draft",req,node=ai)
    check("extension with a five MiB JPEG",c==200,r)
    audit = sql_one("select detail from pp_audit where username='admin' and target='Application plan' and detail<>'asking' order by id desc limit 1")
    check("plan result audit includes app and original bytes only", f"app {app_id}, attachment jpg 5242880 bytes" in audit
          and not any(x in audit for x in ["diagram", "maintenance", "/9j/"]), audit)
    parts=AI_SEEN[-1]["messages"][-1]["content"]
    eq("JPEG image part",parts[0]["image_url"]["url"][:23],"data:image/jpeg;base64,")
    context=parts[1]["text"]
    check("only visible design metadata",all(x in context for x in
        ["RDX Reviewers","RDX Request Repair","RDX Area","areaIdRecord","MANY_TO_ONE","estimate","Decimal"])
        and all(x not in context for x in ["Workshop","Replaced hinge","Check ticket","rule!",rt,app_id]),context)
    add=r["plan"]
    eq("identity pinned to application",(add["name"],add["prefix"]),("Repair Desk","RDX"))
    # Leave room for only a small part of the inventory. Keep the current plan,
    # the text attachment and the user's request intact.
    current = json.dumps(add)
    system = AI_SEEN[-1]["messages"][0]["content"]
    notes = "é" * (200000 - len(system) - len(current) - 400)
    revision = dict(req, current=current, document=dict(name="brief.txt",data=base64.b64encode(notes.encode()).decode()))
    c, revised = adm("POST",studio+"ai/draft",revision,node=ai)
    check("large revision trims existing design only", c == 200 and revised["summaryTrimmed"], revised)
    parts = AI_SEEN[-1]["messages"][-1]["content"]
    check("budget reserves document, revision and user instructions",
          parts[0]["text"].endswith(notes) and current in parts[1]["text"] and parts[1]["text"].endswith(req["prompt"])
          and len(system) + len(notes) + len(parts[1]["text"]) <= 200000 and '"trimmed":true' in parts[1]["text"])
    before = len(AI_SEEN)
    too_long = dict(req,document=dict(name="brief.txt",data=base64.b64encode(b"x"*200000).decode()))
    eq("oversized instructions still rejected", adm("POST",studio+"ai/draft",too_long,node=ai)[0],400)
    eq("oversized text never sent",len(AI_SEEN),before)
    extend=endpoint+"/build"
    eq("prefix substitution refused",adm("POST",extend,dict(add,prefix="OTHER"))[0],409)
    old=sql_one("select string_agg(uuid||':'||version,',' order by uuid) from pp_object where name like 'RDX %' or name='Repair Desk'")
    assert sql("alter table pp_object add constraint late_test check(name <> 'RDX Delete Log')")
    try:
        check("late extension failure",adm("POST",extend,add)[0]>=400)
        eq("rollback extension and DDL",sql_one("select to_regclass('appdata.rdx_log') is null and not exists(select from pp_object where name='RDX Log')"),"t")
    finally:
        assert sql("alter table pp_object drop constraint late_test")
    responses=race(adm.node,ai,lambda node: adm("POST",extend,add,node=node))
    eq("competing extensions",sorted(c for c,_ in responses),[200,409])
    eq("same application",next(b["uuid"] for c,b in responses if c==200),app_id)
    new={o["name"]:o for o in adm("GET",studio+"objects?app="+app_id)[1] if o["name"] not in objs}
    eq("same rules folder",new["RDX_Log_Summary"]["parent"],objs["RDX Rules & Constants"])
    eq("same process folder",new["RDX Create Log"]["parent"],objs["RDX Process Models"])
    eq("all existing versions unchanged",sql_one("select string_agg(uuid||':'||version,',' order by uuid) from pp_object where (name like 'RDX %' or name='Repair Desk') and name not like '% Log'"),old)
    log=adm("GET",studio+"objects/"+new["RDX Log"]["uuid"])[1]
    eq("existing reference",log["data"]["relationships"][0]["target"],objs["RDX Area"])
    form=Screen(ben,kind="start",model=new["RDX Create Log"]["uuid"])
    check("app user can start new action",form.status==200 and "Workshop" in form.text(),form.r)
    clash=dict(add, records=[dict(name="Extra", fields=[dict(name="title",type="Text")])],
        processes=[dict(name="request repair",record="Extra",steps=[dict(name="Start",type="start"),dict(name="Save",type="write")])])
    eq("case-insensitive process collision",adm("POST",extend,clash)[0],409)
    eq("no table on process collision",sql_one("select to_regclass('appdata.rdx_extra') is null"),"t")
    eq("existing rows unchanged",sql_one("select title from appdata.rdx_ticket"),"Replaced hinge")

    # Reuse an existing group and reference from a newly planned workflow.
    workflow = dict(add,records=[dict(add["records"][0], name="Service")],
        processes=[dict(name="Request Service",record="Service",steps=[
            dict(name="Submit",type="start"),dict(name="Inspect service",type="task",persona="RDX Reviewers"),
            dict(name="Store",type="write")])],pages=[dict(name="Maintenance",type="form",target="Request Service")])
    c,r=adm("POST",extend,workflow)
    check("additional workflow and separate site",c==200,r)
    form=Screen(ben,kind="page",site="rdx_maintenance",page="page1")
    check("planned form offers existing record",form.status==200 and "Workshop" in form.text(),form.r)
    if form.status==200:
        form.send("title","Replace switch")
        form.send("areaId",{"recordChoice":1})
        check("start service request",form.send("Submit")[0]==200)
        task=until(lambda: next((t for t in ben("GET","/suite/api/tasks")[1] if t["name"]=="Inspect service"),None),5)
        check("existing group gets new task",task)
        if task:
            check("finish task",Screen(ben,kind="task",id=task["id"]).send("Complete")[0]==200)
            eq("new record stored",sql_one("select title,areaid from appdata.rdx_service"),"Replace switch|1")
    check("original site still live","Replaced hinge" in Screen(ben,kind="page",site="rdx",page="page1").text())
    if designer:
        c,r=adm("POST",studio+"apps",dict(name="Parts & Tools",prefix="",generate=False))
        assert c==200,r
        app=studio+"objects/"+r["uuid"]
        ep=studio+"plans/"+r["uuid"]
        def grant(role):
            obj=adm("GET",app)[1]
            roles={"administrators":{"users":["admin"]},"authors":{"users":[]},"readers":{"users":[]}}
            roles[role]["users"]=["dee"]
            c,r=adm("PUT",app,dict(version=obj["version"],roles=roles))
            assert c==200,r
        grant("readers")
        eq("viewer cannot summarize",designer("GET",ep)[0],403)
        grant("authors")
        eq("editor can summarize",designer("GET",ep)[0],200)
        eq("punctuation skipped in initials", designer("GET",ep)[1]["prefix"], "PT")
        change=dict(add,name="Parts & Tools",prefix="PT",records=[dict(name="Part",fields=[dict(name="title",type="Text")])])
        for kind,target in [("form","RDX Request Repair"),("list","RDX Ticket"),("dashboard","RDX Area")]:
            foreign = dict(change,records=[],pages=[dict(name="Outside",type=kind,target=target)])
            eq("foreign "+kind+" page refused",designer("POST",ep+"/build",foreign)[0],400)
        eq("foreign reference refused",designer("POST",ep+"/build",dict(change,records=add["records"]))[0],400)
        c,r=designer("POST",ep+"/build",change)
        check("editor adds objects without default folders",c==200,r)
        grant("readers")
        eq("revoked editor cannot build",designer("POST",ep+"/build",change)[0],403)

def exercise_member_sorts(adm):
    section("Ordering paged group members")
    for user,first in [("sorta","Zoe"),("sortb","Ada"),("sortc","Ada")]:
        c,r = adm("POST","/suite/api/admin/users",dict(username=user,firstName=first,lastName="Lane",
                    email=user+"@example.com",role="user"))
        assert c==200,r
    def group(name,users,groups=()):
        members = [dict(id=u,group=False) for u in users]+[dict(id=g,group=True) for g in groups]
        c,r = adm("POST","/suite/api/studio/objects",dict(kind="group",name=name,members=members))
        assert c==200,r
        return r["uuid"]
    late = group("Yellow team",["sortb","sorta"])
    early = group("Blue team",["sortc"])
    root = group("Picker teams",["sorta"],[late,early])
    def query(sort="",kind="ALL",direct=False,start=1,size=-1):
        extra = ","+sort if sort else ""
        expr = f'a!groupMembers(togroup("{root}"),{str(direct).lower()},"{kind}",a!pagingInfo({start},{size}{extra}))'
        return adm("POST","/suite/api/studio/test",dict(expression=expr))
    def page(*args,**kw):
        c,r=query(*args,**kw)
        assert c==200,r
        return r["value"]
    names = 'a!sortInfo("name",true)'
    users = 'a!sortInfo("USERNAME",false)'
    types = 'a!sortInfo("type",true)'
    eq("default sort and recursive deduplication",page()["data"],["sorta","sortb","sortc"]+sorted([late,early]))
    result = page(users,"USER",start=2,size=1)
    eq("descending username before paging",(result["data"],result["totalCount"]),(["sortb"],3))
    eq("sort metadata returned",result["sort"]["field"],"USERNAME")
    eq("display names and stable ties",page(names)["data"],["sortb","sortc",early,late,"sorta"])
    eq("direct members only",page(names,direct=True)["data"],[early,late,"sorta"])
    eq("subgroups by descending name",page('a!sortInfo("name",false)',"GROUP")["data"],[late,early])
    eq("type then name",page("{"+types+","+names+"}")["data"],[early,late,"sortb","sortc","sorta"])
    eq("name then descending username",page("{"+names+","+users+"}","USER")["data"],["sortc","sortb","sorta"])
    eq("descending type past last user",page('a!sortInfo("type",false)',start=4)["data"],sorted([late,early]))
    eq("empty late page counts all members",page(names,start=8)["totalCount"],5)
    eq("unsupported member sort refused",query('a!sortInfo("email",true)')[0],400)
    eq("invalid member paging refused",query(names,size=0)[0],400)


def exercise_plan_keys(adm, ai, sql, sql_one):
    section("Existing keys and page targets in an application plan")
    studio = "/suite/api/studio/"
    c,app = adm("POST",studio+"apps",dict(name="Shipping",prefix="SHP",generate=True))
    assert c==200,app
    uid = app["uuid"]
    endpoint = studio+"plans/"+uid
    token = "8f7c1921-4dd4-4830-bdf3-54642aa51e82"
    assert sql(f"""create table appdata.shp_bay(code text primary key,title text);
        create table appdata.shp_item(token uuid primary key,title text);
        create table appdata.shp_dock(number int primary key,title text);
        insert into appdata.shp_bay values('B-3','North bay');
        insert into appdata.shp_item values('{token}','Blue crate');
        insert into appdata.shp_dock values(17,'Pier seventeen')""")
    for name in ["Bay","Item","Dock"]:
        c,r = adm("POST",studio+"objects",dict(kind="recordType",name="SHP "+name,app=uid,
                    table="shp_"+name.lower(),importTable=True))
        assert c==200,r
    assert sql("delete from pp_audit where username='admin' and action='ai skill'")
    c,r = adm("POST",studio+"ai/draft",dict(mode="plan",app=uid,prompt="Track a shipment"),node=ai)
    assert c==200,r
    context = AI_SEEN[-1]["messages"][-1]["content"]
    check("prompt gives key types without row data",all(t+" key" in context for t in ("Text","UUID","Integer"))
          and token not in context and "North bay" not in context,context)
    plan = r["plan"]
    def build(p): return adm("POST",endpoint+"/build",p)
    wrong = json.loads(json.dumps(plan))
    wrong["records"][0]["fields"][0]["type"] = "Integer"
    eq("mismatched reference type",build(wrong)[0],400)
    c,r = build(plan)
    assert c==200,r
    form = Screen(adm,kind="page",site="shp_dispatch",page="page1")
    check("choices show labels for all three keys",all(t in form.text() for t in ["North bay","Blue crate","Pier seventeen"]),form.r)
    for name,key in [("bay","B-3"),("item",token),("dock",17)]:
        c,r = form.send(name,{"recordChoice":key})
        assert c==200,r
    eq("submit with three key types",form.send("Submit")[0],200)
    eq("stored foreign keys",sql_one("select bay,item,dock from appdata.shp_shipment"),f"B-3|{token}|17")
    expr = """a!queryRecordType(recordType:'recordType!SHP Shipment',
        fields:'recordType!SHP Shipment.relationships.itemRecord.fields.title',
        filters:a!queryFilter('recordType!SHP Shipment.relationships.bayRecord.fields.title',"=","North bay"),
        pagingInfo:a!pagingInfo(1,5)).data.itemRecord.title"""
    c,r=adm("POST",studio+"test",dict(expression=expr))
    eq("follow both relationships",r.get("value"),["Blue crate"])
    pages = dict(plan,records=[],processes=[],pages=[
        dict(name="Inventory",type="list",target="SHP Item"),
        dict(name="Summary",type="dashboard",target="SHP Bay"),
        dict(name="Send",type="form",target="SHP Dispatch")])
    for kind,target in [("list","SHP Dispatch"),("form","SHP Item"),("dashboard","Other Bay")]:
        eq("reject wrong or absent "+kind+" target",build(dict(pages,pages=[dict(name="Bad",type=kind,target=target)]))[0],400)
    versions = "select string_agg(uuid||':'||version,',' order by uuid) from pp_object where name in ('SHP Dispatch Site','SHP Dispatch','SHP Bay','SHP Item','SHP Dock','SHP Shipment')"
    before = sql_one(versions)
    c,r = build(pages)
    assert c==200,r
    eq("page-only addition leaves previous versions alone",sql_one(versions),before)
    for i,text in enumerate(["Blue crate","North bay","Pier seventeen"],1):
        screen = Screen(adm,kind="page",site="shp_inventory",page=f"page{i}")
        check("existing target on page "+str(i),screen.status==200 and text in screen.text(),screen.r)

def routes(name):
    """Every (method, path parts) a route file answers. A part that isn't fixed text comes back as None."""
    text = (ROOT / "crates/server/src" / name).read_text()
    for methods, paths in re.findall(r'\(("[A-Z]+"(?: \| "[A-Z]+")*), ?(\[[^\]]*\](?: \| \[[^\]]*\])*)\)', text):
        for path in re.findall(r"\[([^\]]*)\]", paths):
            options = [re.findall(r'"([^"]*)"', part) or [None] for part in path.split(",")]
            for parts in itertools.product(*options):
                for method in re.findall(r'"([A-Z]+)"', methods): yield method, parts

def route_permissions(adm, designer, user, visitor, app):
    """New routes are covered as soon as they're written, because the list comes from the source."""
    hidden = adm("POST", "/suite/api/studio/objects", {"kind": "rulesFolder", "name": "EQ Closed folder", "app": app})[1]["uuid"]
    before = adm("GET", "/suite/api/studio/objects/" + hidden)[1]
    designing = [("studio", m, p) for f in ("studio.rs", "design.rs") for m, p in routes(f)]
    running = [("admin", m, p) for m, p in routes("admin.rs")]
    own = [("", m, p) for m, p in routes("http.rs") if p[0] not in ("comparisons", "inspections", "deployments")]
    check("the routes were found", len(designing) > 60 and len(running) > 50 and len(own) > 25, (len(designing), len(running), len(own)))
    def codes(who, found):
        out = {}
        for area, m, p in found:
            path = "/".join(x or hidden for x in p)
            out[f"{m} {area}/{path}"] = who.raw(m, f"/suite/api/{area}/{path}".replace("api//", "api/"), None if m == "GET" else {})[0]
        return out
    def wrong(who, found, allowed): return {k: v for k, v in codes(who, found).items() if v not in allowed}
    eq("nothing answers without signing in", wrong(visitor, designing + running + own, (401,)), {})
    eq("people who aren't designers get nothing from Designer or the console", wrong(user, designing + running, (403,)), {})
    eq("designers get nothing from the console", wrong(designer, running, (403,)), {})
    named = [x for x in designing if None in x[2]]
    eq("designers can't use an object they weren't given", wrong(designer, named, (400, 403, 404)), {})
    eq("and it didn't change", adm("GET", "/suite/api/studio/objects/" + hidden)[1], before)

def odd_requests(admin):
    """Requests no page would send get a clear refusal, never a server error."""
    section("Odd requests")
    query = "?" + "&".join(f"{k}=%00-1x" for k in ("app", "object", "q", "from", "to", "page", "start", "limit", "days", "status", "screen", "id", "format", "preview", "model"))
    bodies = ([], "text", 5, {}, {"name": 5, "kind": [], "version": "x", "uuid": {}, "fields": "x", "value": {"a": [None]}, "id": -1, "change": 1, "lists": []})
    calls = [(area, m, p) for area, f in (("studio", "studio.rs"), ("studio", "design.rs"), ("admin", "admin.rs"), ("", "http.rs")) for m, p in routes(f) if p[0] not in ("logout", "comparisons", "inspections", "deployments")]
    broken = []
    for area, m, p in calls:
        for missing in ("nope", "-1", "99999999999999999999", "%00", "%F0%9F%8E%88"):
            path = f"/suite/api/{area}/{'/'.join(x or missing for x in p)}".replace("api//", "api/")
            for body in ([None] if m in ("GET", "DELETE") else bodies):
                c, b, _ = admin.raw(m, path + (query if m == "GET" and missing != "nope" else ""), body)
                if c >= 500: broken.append((c, m, path, body, b[:200])); break
            if None not in p and m != "GET": break
    check(f"{len(calls)} routes refuse odd requests without a server error", not broken, sorted({x[1:3] for x in broken}))

def exercise_procedure_types(adm, sql):
    assert sql("""
        create type appdata."Trip Stop" as (label text, days date[], units int);
        create procedure appdata.round_trip(inout matrix integer[], inout stop appdata."Trip Stop",
            inout route appdata."Trip Stop"[], out last_stop appdata."Trip Stop",
            inout labels text[], inout ids uuid[], inout days date[],
            inout stamp timestamptz, inout clock timetz, inout times time[], inout moment timestamp,
            inout payload jsonb, inout docs json[], inout amounts numeric[], inout missing boolean[],
            inout empty_values int[], inout absent uuid, out ok boolean)
        language plpgsql as $$ begin
            last_stop := route[3];
            ok := matrix[1][2] is null and matrix[2][1]=3 and (stop).units=7 and (route[1]).label='NULL'
                and route[2] is null and labels[2]='NULL' and labels[3] is null and ids[2] is null and days[2] is null
                and stamp = timestamptz '2026-02-03 04:05:06+00' and clock = timetz '01:02:03+00'
                and payload->'values' = '[1.25,null,true]'::jsonb and docs[2] is null
                and missing is null and cardinality(empty_values)=0 and absent is null;
            stamp := timestamptz '2026-01-01 01:30:00+04';
            clock := timetz '01:30:00+04';
        end $$;
        create function appdata.schedule_rows(token uuid, options json, at_time timestamptz[])
            returns table(id uuid, settings jsonb, slots timestamptz[], offsets timetz[], days date[])
            language sql stable as $$ select token, options::jsonb, at_time, array[timetz '23:15-02',null],
                case when token is null then array[[date '2030-01-02',null]] else array[date '2025-12-31',null] end $$;
        create function appdata.pick_list(items bigint[]) returns text language sql stable as $$ select 'numbers'::text $$;
        create function appdata.pick_list(items text[]) returns text language sql stable as $$ select 'words'::text $$;
    """)
    token = '12345678-1234-1234-1234-123456789abc'
    inputs = dict(labels=r'{"a,b","NULL",null,"","a""b","x\y","{}"}',ids='{"'+token+'",null}',
        days='{date(2024,2,29),null}', stamp='datetime(2026,2,3,4,5,6)',clock='time(1,2,3)',
        times='{time(4,5,6),null}', moment='datetime(2026,1,2,3,4,5)',
        payload='a!map(values:{1.25,null,true()})',docs='{a!map(x:1),null}',amounts='{-2.5,null,7}',
        missing='null',empty_values='{}',absent='null',matrix='a!fromJson("[[1,null],[3,4]]")',
        stop=r'a!map(units:7,label:"a,b""c\d()",days:{date(2024,2,29),null})',
        route='{a!map(label:"NULL"),null,a!map(label:"",units:0)}')
    def save(**change):
        args = ','.join(f'a!storedProcedureInput("{k}",{v})' for k,v in {**inputs,**change}.items())
        screen = Screen(adm,kind="preview",expression=f'''a!localVariables(local!result,
            {{a!buttonWidget(label:"Run",saveInto:a!executeStoredProcedureOnSave(dataSource:"appdata",
                procedureName:"round_trip",inputs:{{{args}}},onSuccess:a!save(local!result,fv!parameters),
                onError:a!save(local!result,fv!errorMessage))),
              a!textField(label:"Result",readOnly:true,value:local!result)}})''')
        assert screen.status==200,screen.r
        assert screen.send("Run")[0]==200
        return find(screen.ui,labelled("Result"))["value"]
    eq("typed arrays, JSON, UTC, empty lists and nulls",save(),dict(ok=True,
        labels=['a,b','NULL',None,'','a"b',r'x\y','{}'],ids=[token,None],days=[{"$date":"2024-02-29"},None],
        stamp={"$dt":"2025-12-31T21:30:00.000Z"},clock={"$time":"21:30:00.000"},
        times=[{"$time":"04:05:06.000"},None],moment={"$dt":"2026-01-02T03:04:05.000Z"},
        payload={"values":[{"$dec":1.25},None,True]},docs=[{"x":1},None],amounts=[{"$dec":-2.5},None,{"$dec":7}],
        matrix=[[1,None],[3,4]],stop=dict(label=r'a,b"c\d()',days=[{"$date":"2024-02-29"},None],units=7),
        route=[dict(label="NULL",days=None,units=None),None,dict(label="",days=None,units=0)],
        last_stop=dict(label="",days=None,units=0),missing=None,empty_values=[],absent=None))
    for key, bad in [('matrix','a!fromJson("[[1,2],[3]]")'),('route','{1}'),('stop','a!map(unknown:"secret")'),
                     ('stop','a!map(units:"secret")'),('ids','{"secret"}'),('payload','"secret"'),
                     ('days','{"2026-02-29"}'),('times','4'),('absent','"secret"')]:
        message = save(**{key:bad})
        check("bad input names "+key,isinstance(message,str) and key in message and 'secret' not in message,message)
    def pick(items):
        expr = f'a!executeStoredProcedureForQuery(dataSource:"appdata",procedureName:"pick_list",inputs:a!storedProcedureInput("items",{items}))'
        return adm("POST","/suite/api/studio/test",{"expression":expr})[1]["value"]
    eq("numeric list overload",pick('{null,2}')["results"],[[{"pick_list":"numbers"}]])
    eq("matrix overload",pick('a!fromJson("[[1,2],[null,3]]")')["results"],[[{"pick_list":"numbers"}]])
    eq("text list overload",pick('{"2"}')["results"],[[{"pick_list":"words"}]])
    eq("all-null list cannot choose an overload",pick('{null,null}')["success"],False)
    def schedule(*args):
        inputs = ','.join(f'a!storedProcedureInput("{key}",{value})' for key,value in args)
        expr = f'a!executeStoredProcedureForQuery(dataSource:"appdata",procedureName:"schedule_rows",inputs:{{{inputs}}})'
        return adm("POST","/suite/api/studio/test",{"expression":expr})[1]["value"]
    options = ('options','"{""limit"":2}"')
    slots = ('at_time','{datetime(2026,1,2,3,4,5),null}')
    key = ('token',f'"{token}"')
    eq("typed function columns",schedule(key,options,slots)["results"],[[dict(id=token,settings=dict(limit=2),
        slots=["2026-01-02T03:04:05Z",None],offsets=["01:15:00",None],days=["2025-12-31",None])]])
    eq("multidimensional output",schedule(('token','null'),options,slots)["results"][0][0]["days"],[["2030-01-02",None]])
    check("missing input named","at_time" in schedule(key,options)["error"])
    check("duplicate input named","token" in schedule(key,key,slots,options)["error"])
    check("extra input named","unknown" in schedule(key,slots,options,("unknown","1"))["error"])
    # A composite holding a type Papillon can't read itself goes through JSON, as it always did
    assert sql("""create type appdata.rt_mood as enum ('calm','busy'); create type appdata.rt_shift as (name text, mood appdata.rt_mood);
        create function appdata.shift_list() returns appdata.rt_shift[] language sql stable as $$ select array[('night','calm')::appdata.rt_shift] $$;
        create function appdata.shift_rows() returns table(n int, shift appdata.rt_shift) language sql stable as $$ select 1, ('day','busy')::appdata.rt_shift $$;""")
    def shifts(name): return adm("POST","/suite/api/studio/test",{"expression":f'a!executeStoredProcedureForQuery(dataSource:"appdata",procedureName:"{name}")'})[1]["value"]
    r = shifts("shift_list"); check("a list of composites with an enum", r["success"] and "calm" in json.dumps(r["results"]), r)
    r = shifts("shift_rows"); eq("a column of them", (r["success"],r.get("results")), (True,[[dict(n=1,shift=dict(name="day",mood="busy"))]]))
    assert sql("drop function appdata.shift_list, appdata.shift_rows; drop type appdata.rt_shift; drop type appdata.rt_mood")
    assert sql("drop procedure appdata.round_trip; drop function appdata.schedule_rows, appdata.pick_list(bigint[]), appdata.pick_list(text[])")
    assert sql('drop type appdata."Trip Stop"')

def exercise_routine_cursors(adm, sql, sql_one):
    assert sql("""
        create function appdata.list_rows(items int[]) returns refcursor language plpgsql stable as $$
        declare c refcursor := 'list "rows"'; spare refcursor := 'list spare'; begin
            open spare for select 0;
            if items is null then return null; end if;
            if items[1]=0 then return 'missing'; end if;
            open c for select items as numbers, jsonb_build_object('flag',true) as info,
                array[date '2024-02-29',null] as days;
            return c;
        end $$;
        create function appdata.mixed_list(n int) returns table(label text, entries refcursor, pos int, extra refcursor)
            language plpgsql stable as $$ begin
            if n=-1 then
                label := repeat('x',4500000);
                open entries for select repeat('y',4500000) as x;
                return next;
            end if;
            for i in 1..n loop
                label := case when i = 1 then 'first' end;
                pos := i;
                entries := 'mixed ' || i;
                open entries for select i as x;
                extra := null;
                if i=2 then open extra for select 9 as x; end if;
                return next;
            end loop;
        end $$;
        create type appdata.mixed_result as (items refcursor, tags int[]);
        create function appdata.mixed_list(take_rows boolean) returns appdata.mixed_result
            language plpgsql stable as $$ declare c refcursor; begin
                if take_rows then open c for select 8 as x; end if;
                return (c,array[1,null])::appdata.mixed_result;
            end $$;
        create function appdata.mixed_list(mode text, out entries refcursor, out n int)
            language plpgsql as $$ begin
            insert into appdata.call_log values(mode);
            n := 5;
            if mode='bad' then entries := 'closed';
            elsif mode='large' then open entries for select generate_series(1,10000) as x;
            else open entries for select 6 as x; end if;
        end $$;
        create function appdata.two_lists(kind text) returns setof refcursor language plpgsql as $$
        declare first_list refcursor := 'one'; second_list refcursor := 'two'; begin
            insert into appdata.call_log values(kind);
            if kind='rows' then
                open first_list for select generate_series(1,6000) as x;
                open second_list for select generate_series(1,4001) as x;
            elsif kind='size' then
                open first_list for select repeat('x',5000000) as x;
                open second_list for select repeat('x',5000000) as x;
            else
                open first_list for select 1 as x;
                open second_list for select 2 as x;
            end if;
            return next first_list;
            if kind='duplicate' then return next first_list; else return next second_list; end if;
        end $$;
        create procedure appdata.open_list(inout entries refcursor, out total int, out more refcursor)
            language plpgsql as $$ begin
            if entries::text='prior' then close entries; end if;
            if entries::text='absent' then return; end if;
            open entries for select 3 as x;
            total := 2;
            open more for select 4 as x;
        end $$;
        create function appdata.named_list(inout entries refcursor) language plpgsql stable as $$
            begin open entries for select 5 as x; end $$;
    """)
    def query(name,key,value):
        expr = f'a!executeStoredProcedureForQuery(dataSource:"appdata",procedureName:"{name}",inputs:a!storedProcedureInput("{key}",{value}))'
        return adm("POST","/suite/api/studio/test",{"expression":expr})[1]["value"]
    eq("query reads function cursor",query("list_rows","items","{7,null}")["results"],
        [[dict(numbers=[7,None],info=dict(flag=True),days=["2024-02-29",None])]])
    eq("null function cursor keeps its place",query("list_rows","items","null")["results"],[[]])
    check("unopened function cursor names its result","list_rows" in query("list_rows","items","{0}")["error"])
    eq("stable function INOUT cursor",query("named_list","entries",'"a""b"')["results"],[[dict(x=5)]])
    eq("volatile cursor function refused on query",query("two_lists","kind",'"unsafe"')["success"],False)
    mixed = [[dict(label="first",pos=1),dict(label=None,pos=2)],[dict(x=1)],[],[dict(x=2)],[dict(x=9)]]
    eq("ordinary rows precede each row's cursors",query("mixed_list","n","2").get("results"),mixed)
    eq("empty mixed function retains its ordinary result set",query("mixed_list","n","0").get("results"),[[]])
    eq("named composite returns both kinds of columns",query("mixed_list","take_rows","true").get("results"),
       [[dict(tags=[1,None])],[dict(x=8)]])
    eq("ordinary rows and cursor share byte budget",query("mixed_list","n","-1").get("error"),"Cursor results exceed 8 MiB")
    def action(name,key,value,success='fv!resultSets'):
        return f'''a!executeStoredProcedureOnSave(dataSource:"appdata",procedureName:"{name}",
            inputs:a!storedProcedureInput("{key}",{value}),onSuccess:a!save(local!result,{success}),
            onError:a!save(local!result,fv!errorMessage))'''
    def run(*actions):
        screen = Screen(adm,kind="preview",expression=f'''a!localVariables(local!result,
            {{a!buttonWidget(label:"Run",saveInto:{{{','.join(actions)}}}),
              a!textField(label:"Result",readOnly:true,value:local!result)}})''')
        assert screen.status==200,screen.r
        assert screen.send("Run")[0]==200
        return find(screen.ui,labelled("Result"))["value"]
    read = action("list_rows","items","{1}")
    eq("function closes its returned and spare cursors",run(read,read),[[dict(numbers=[1],info=dict(flag=True),days=[{"$date":"2024-02-29"},None])]])
    eq("set of cursors in order",run(action("two_lists","kind",'"both"')),[[dict(x=1)],[dict(x=2)]])
    for kind,reason in [("rows","Cursor returned more than 10000 rows"),("size","Cursor results exceed 8 MiB"),
                        ("duplicate","Expected a new cursor for two_lists")]:
        eq("function cursor "+kind,run(action("two_lists","kind",f'"{kind}"')),reason)
    eq("failed functions roll back",sql_one("select note from appdata.call_log"),"both")
    both = action("mixed_list","n","2")
    eq("mixed save closes cursors before the next call",run(both,both),mixed)
    eq("mixed OUT columns",run(action("mixed_list","mode",'"ok"')),[[dict(n=5)],[dict(x=6)]])
    eq("missing mixed cursor",run(action("mixed_list","mode",'"bad"')),"No open cursor for entries")
    eq("mixed rows share the limit",run(action("mixed_list","mode",'"large"')),"Cursor returned more than 10000 rows")
    eq("only the successful mixed save persists",sql_one("select note from appdata.call_log where note<>'both'"),"ok")
    assert sql("delete from appdata.call_log where note='ok'; drop function appdata.mixed_list(int),appdata.mixed_list(text),appdata.mixed_list(boolean); drop type appdata.mixed_result")
    def opened(value):
        return action("open_list","entries",value,'a!map(result:fv!resultSets,total:fv!parameters.total)')
    expected = dict(result=[[dict(x=3)],[dict(x=4)]],total=2)
    eq("null INOUT lets PostgreSQL name the cursor",run(opened("null")),expected)
    named = opened('"items""here"')
    eq("INOUT cursor name reusable after close",run(named,named),expected)
    for bad in ['"absent"','""','repeat("é",32)','3']:
        check("bad INOUT names the parameter","entries" in run(opened(bad)))
    seed = 'a!executeStoredProcedureOnSave(dataSource:"appdata",procedureName:"seed_portal")'
    eq("INOUT cannot pass a caller cursor",run(seed,opened('"prior"')),"Choose a new cursor name for entries")
    assert sql("""drop function appdata.list_rows, appdata.two_lists, appdata.named_list;
        drop procedure appdata.open_list; delete from appdata.call_log where note='both'""")

def exercise_account_edits(adm, sql_one):
    section("Two administrators, one account")
    users = "/suite/api/admin/users"
    code, made = adm("POST", users, dict(username="rae", firstName="Rae", lastName="Moss", email="rae@example.org", role="user", department="Finance"))
    assert code == 200, made
    def change(now, **was): return adm("PUT", users+"/rae", now | dict(was=was))
    def read(): return next(u for u in adm("GET", users)[1] if u["username"] == "rae")
    eq("one changes the department", change(dict(department="Legal"), department="Finance")[0], 200)
    eq("the other changes the email", change(dict(email="rae.moss@example.org"), email="rae@example.org")[0], 200)
    eq("both changes stay", (read()["department"], read()["email"]), ("Legal", "rae.moss@example.org"))
    code, said = change(dict(department="Sales"), department="Finance")
    check("a value somebody else changed isn't overwritten", code == 409 and "department of rae" in said["error"] and read()["department"] == "Legal", said)
    eq("the same change twice is fine", change(dict(department="Legal"), department="Finance")[0], 200)
    for bad in ("not-an-email", "a b@example.org", "@example.org", "rae@"):
        eq("a mistyped email is refused", (adm("PUT", users+"/rae", dict(email=bad))[0], adm("POST", users, dict(username="rae2", role="user", email=bad))[0]), (400, 400))
    eq("no address is fine", adm("PUT", users+"/rae", dict(email=""))[0], 200)
    code, said = adm("POST", users+"/ADMIN/reset", {})
    check("an administrator can't reset their own password away", code == 400 and "account" in said["error"], said)
    eq("and stays signed in", adm("GET", "/suite/api/me")[0], 200)
    ids = []
    for name in ("Outer circle", "Middle circle", "Inner circle"):
        code, g = adm("POST", "/suite/api/studio/objects", dict(kind="group", name=name)); assert code == 200, g
        ids.append(g["uuid"])
    def put(g, m): return adm("POST", f"/suite/api/admin/groups/{g}/members", dict(id=m, group=True))
    eq("groups nest", (put(ids[0], ids[1])[0], put(ids[1], ids[2])[0]), (200, 200))
    code, said = put(ids[2], ids[0])
    eq("but never inside themselves", (code, said["error"]), (400, "Inner circle is already inside Outer circle, so it can't contain it"))
    eq("nothing was added", sql_one(f"select count(*) from pp_group_member where grp='{ids[2]}' and is_group"), "0")

def exercise_batched_cleanup(b, sql, sql_one):
    section("Cleanup commits small batches")
    # Count rows per transaction, including cascades from a single key.
    tables = ("pp_ui","pp_ui_done","pp_session","pp_login","pp_bulk_item","pp_process_steps")
    assert sql("""create table cleanup_probe(tab text, tx bigint, n int);
        create function count_cleanup() returns trigger language plpgsql as $$begin
            insert into cleanup_probe select tg_table_name,txid_current(),count(*) from removed having count(*)>0;
            return null;
        end$$;""" + "".join(f"""create trigger cleanup_count after delete on {table}
            referencing old table as removed for each statement execute function count_cleanup();""" for table in tables))
    try:
        assert sql("""insert into pp_process(id,model,model_version,name,status,pvs,state,initiator)
            values (-93,'tidy',1,'Old','completed','{}','{}','admin'),(-94,'tidy',1,'Keep','active','{}','{}','admin');
            insert into pp_process_steps(process,events) select -93,'[]' from generate_series(1,2001);
            insert into pp_process_steps(process,events) values (-94,'[]');
            create temporary table tidy as select 'tidy-'||i as key,
                now()+case when i=0 then interval '1 day' else interval '-100 days' end as expires
                from generate_series(0,2001)i;
            insert into pp_ui(id,username,source,state,expires) select key,'admin','{}','{}',expires from tidy;
            insert into pp_ui_done select key,'admin',key,'{}',expires from tidy;
            insert into pp_session(hash,username,csrf,expires) select key,'admin','',expires from tidy;
            insert into pp_login(username,ip,ok,at) select 'tidy',key,true,expires from tidy;
            with keys as (insert into pp_bulk(username,key,request,expires)
                select 'admin',key,jsonb_build_array(null,'pause',(select jsonb_agg(n) from generate_series(1,600)n)),expires
                from tidy where key in ('tidy-0','tidy-1','tidy-2','tidy-3') returning id)
            insert into pp_bulk_item select id,n,'{}' from keys cross join generate_series(1,600)n""")
        assert sql("begin; delete from pp_process where id=-93; rollback")
        eq("rollback keeps the history",sql_one("select count(*) from pp_process_steps where process=-93"),"2001")
        eq("rollback did not queue a live history",sql_one("select count(*) from pp_step_cleanup where process=-93"),"0")
        assert sql("delete from pp_process where id=-93")
        check("removed process cannot gain new steps",not sql("insert into pp_process_steps(process,events) values(-93,'[]')"))
        assert b.cli("restart").returncode == 0
        check("cleanup drains the backlog",until(lambda: sql_one("select count(*) from pp_step_cleanup where process=-93")=="0"))
        totals = json.loads(sql_one("""select json_object_agg(tab,n) from (select tab,max(n) n from (
            select tab,tx,sum(n) n from cleanup_probe group by tab,tx) x group by tab) y"""))
        check("no transaction deletes over 1,000 rows from any table",all(0<totals.get(t,0)<=1000 for t in tables),totals)
        eq("only unexpired entries and live history remain",sql_one("""select
            (select string_agg(id,',') from pp_ui where id like 'tidy-%'),
            (select string_agg(screen,',') from pp_ui_done where screen like 'tidy-%'),
            (select string_agg(hash,',') from pp_session where hash like 'tidy-%'),
            (select string_agg(ip,',') from pp_login where username='tidy'),
            (select count(*) from pp_bulk_item i join pp_bulk b on b.id=i.batch where b.key like 'tidy-%'),
            (select count(*) from pp_process_steps where process=-94)"""),"tidy-0|tidy-0|tidy-0|tidy-0|600|1")
    finally:
        assert sql("""drop function count_cleanup() cascade; drop table cleanup_probe;
            delete from pp_ui where id like 'tidy-%'; delete from pp_ui_done where screen like 'tidy-%';
            delete from pp_session where hash like 'tidy-%'; delete from pp_login where username='tidy';
            delete from pp_bulk where key like 'tidy-%'; delete from pp_process where id in (-93,-94)""")

def exercise_queue_counts(adm, sql):
    def counts():
        code, text = adm("GET","/metrics")
        assert code == 200, text
        return {label:int(value) for label,value in re.findall(r'papillon_(?:jobs|processes)\{\w+="(\w+)"\} (\d+)',text)}
    empty = dict(waiting=0,late=0,failed=0,active=0,paused=0)
    eq("empty queues still publish zeroes",counts(),empty)
    assert sql("""insert into pp_process(id,model,model_version,name,status,pvs,state,initiator,held_by)
        values (-91,'metrics',1,'Held','active','{}','{}','admin','{-91}'),
               (-92,'metrics',1,'Error','paused','{}','{}','admin','{}');
        insert into pp_job(kind,payload,run_at) values
            ('timer','{"process":-91}',now()-interval '2 hours'),
            ('timer','{"process":-91}','infinity'),
            ('timer','{"process":-92}',now()+interval '1 day')""")
    try:
        eq("held overdue work waits, failed work stays failed",counts(),dict(empty,active=1,paused=1,waiting=2,failed=1))
        findings = adm("GET","/suite/api/admin/health")[1]["findings"]
        eq("health agrees with job counts",{x["check"]:x["count"] for x in findings
            if x["check"] in ("Late jobs","Failed jobs")},{"Failed jobs":1})
    finally:
        assert sql("delete from pp_job where payload->>'process' in ('-91','-92'); delete from pp_process where id in (-91,-92)")

def exercise_task_pages(adm, sql, sql_one):
    pid = sql_one("""insert into pp_process(model,model_version,name,status,pvs,state,initiator)
        values ('inbox-test',1,'Inbox%Desk','active','{}','{}','admin') returning id""").splitlines()[0]
    assert pid.isdigit(), pid
    try:
        assert sql(f"""with tasks as (
            insert into pp_task(process,token,node,name,inputs,priority,deadline)
            select {pid},i,1,'Check '||i,'{{}}',i%3,case when i<=3 then now()-i*interval '1 day' end
            from generate_series(1,204)i order by i returning id,token)
            insert into pp_task_assignee select id,'user',case when token=204 then 'other' else 'ADMIN' end from tasks""")
        def page(params):
            code, body = adm("GET", "/suite/api/home?size=50&"+params)
            assert code == 200, body
            return [t["name"] for t in body["tasks"]],body["moreTasks"]
        eq("assignment, literal search and stable ties",page("q=inbox%25desk"),([f"Check {i}" for i in range(203,153,-1)],True))
        eq("past the former cutoff",page("offset=200&q=Inbox"),(["Check 3","Check 2","Check 1"],False))
        eq("deadline puts undated last",page("sort=deadline&q=Inbox")[0][:4],["Check 3","Check 2","Check 1","Check 203"])
        eq("task name search ignores case",page("q=cHeCk%20203"),(["Check 203"],False))
        eq("an empty page is final",page("q=Inbox&offset=250"),([],False))
        eq("overdue high priority",page("priority=0&overdue=true&q=Inbox"),(["Check 3"],False))
        eq("priority breaks ties by newest",page("sort=priority&q=Inbox")[0][:2],["Check 201","Check 198"])
        tid = sql_one(f"select id from pp_task where process={pid} and token=1")
        eq("an exact task ID comes first, even the oldest",page("q="+tid)[0][:1],["Check 1"])
    finally:
        assert sql(f"delete from pp_process where id={pid}")

def main():
    section("Setting up a cluster")
    a, b, prod = Node("node-a", "dev"), Node("node-b", "dev"), Node("prod", "prod")
    b.set.update({"ai.provider": "openai", "ai.url": fake_ai(), "ai.model": "test-model", "ai.calls-per-user-hour": "3", "ai.max-tokens":"8192"})
    r = a.cli("configure", "--unattended", "--set", "server.prot=1"); check("a misspelled setting is refused", r.returncode and "server.prot" in r.stderr, r)
    a.set["procedures.query"] = "preview_note,log_note,pick_list,schedule_rows,list_rows,two_lists,named_list,mixed_list,bulk_rows,bulk_json,shift_list,shift_rows"
    a.set["procedures.save"] = "log_note,seed_portal,quiet,pal_add,round_trip,list_rows,two_lists,open_list,mixed_list,change_session"
    b.set["integrations.allow-local"] = "true"
    b.set["tasks.email"] = "false"  # exercise the environment switch on this node
    b.env["PAPILLON_NODE_FORGET_HOURS"] = "37"
    b.set["branding.logo-requests-per-minute"] = "2"
    b.set["upload.max-mb"] = "6"  # allow the JSON envelope of a five MiB picture
    prod.set["server.url"] = "https://apps.example.test"
    prod.set.update({"ai.provider":"openai", "ai.model":"text-only", "ai.url":b.set["ai.url"], "ai.plan-images":"false"})
    for n in (a, b, prod):
        if n is b: n.set["secret.key"] = re.search(r"secret\.key=(.+)", (a.home / "conf/passwords.properties").read_text())[1]
        r = n.configure(); check(f"{n.home.name}: configure", r.returncode == 0, r.stderr)
    eq("passwords are only readable by their owner", oct((a.home / "conf/passwords.properties").stat().st_mode & 0o777), "0o600")
    r = a.cli("settings", PAPILLON_TRACING_ENDPOINT="file:///tmp/trace")
    # A node upgraded with an endpoint that's no longer allowed still starts, with tracing off
    check("invalid collector URL turns tracing off", "tracing is off" in r.stderr, r.stderr)
    bad_url = "https://example.test/v1/traces?token=private-trace-token"
    r = a.cli("settings", PAPILLON_TRACING_ENDPOINT=bad_url)
    check("collector queries are refused without echoing tokens", "query string" in r.stderr and "private-trace-token" not in r.stdout + r.stderr, r.stderr)
    props = a.home / "conf/custom.properties"
    before = props.read_bytes()
    r = a.cli("configure", "--unattended", "--set", "tracing.endpoint=" + bad_url)
    check("configure leaves the previous settings intact", r.returncode and props.read_bytes() == before)
    r = a.cli("doctor", PAPILLON_DB_PASSWORD="wrong"); check("doctor explains a wrong password", r.returncode and "password" in (r.stdout + r.stderr).lower(), r)
    r = a.cli("doctor", PAPILLON_DB_TLS="require")
    check("required TLS refuses a plaintext database", r.returncode and "PostgreSQL at" in r.stdout, r.stdout)
    r = a.cli("start"); check("node a starts", r.returncode == 0, r)
    assert sql("""insert into pp_setting values ('branding','{"logo":"data:image/png;base64,iVBORw0KGgo="}')""")
    import otlp
    collector = otlp.Collector()
    r = b.cli("start", PAPILLON_TRACING_ENDPOINT=collector.url); check("node b joins", r.returncode == 0, r)
    import hashlib
    image = bytes.fromhex("89504e470d0a1a0a")
    digest = hashlib.sha256(image).hexdigest()
    eq("existing logos migrate to a hash", Client(a)("GET", "/suite/api/branding")[1], {"logoHash": digest})
    eq("the new node serves the original bytes", Client(b).raw("GET", "/suite/api/branding/logo/" + digest)[1], image)
    logo_path = "/suite/api/branding/logo/"
    eq("missing logos count too", Client(b).raw("GET", logo_path + "0"*64)[0], 404)
    status, _, headers = Client(b).raw("HEAD", logo_path + digest)
    eq("logo limit covers HEAD across hashes", (status, headers.get("retry-after")), (429, "60"))
    eq("each node has its own logo budget", Client(a).raw("GET", logo_path + digest)[0], 200)
    eq("portal requests have a separate budget", Client(b).raw("GET", "/suite/portal-api/absent")[0], 404)
    r = prod.cli("start"); check("the second environment starts", r.returncode == 0, r)
    r = a.cli("user", "add", "admin", "--role", "admin", "--password-stdin", stdin="first console pw 1\n"); check("first administrator", r.returncode == 0, r)
    prod.cli("user", "add", "admin", "--role", "admin", "--password-stdin", stdin="first console pw 1\n")
    def key(n): r = n.cli("key", "add", "e2e", "--user", "admin"); return re.search(r"\S{30,}", r.stdout)[0]
    dk, pk = key(a), key(prod)
    short = a.cli("key", "add", "short", "--user", "admin", "--days", "2")
    limited = Client(a, key=short.stdout.strip())
    eq("a dated CLI key works", limited("GET", "/suite/api/me")[0], 200)
    eq("CLI lifetime is two days", sql_one("select expires-created_at from pp_api_key where name='short'"), "2 days")
    assert sql("update pp_api_key set expires=now() where name='short'")
    eq("expired key fails on another node", limited("GET", "/suite/api/me", node=b)[0], 401)
    listing = a.cli("key", "list").stdout.splitlines()
    eq("only the expired key is marked", [line.split()[1] for line in listing if "(expired)" in line], ["short"])
    keys = "/suite/api/admin/keys"
    issuer = Client(a, key=dk)
    for days in (0, -1, 1.5, "7"):
        eq("invalid lifetime rejected", issuer("POST", keys, {"username":"admin", "name":"bad", "days":days})[0], 400)
    eq("admin issues a dated key", issuer("POST", keys, {"username":"admin", "name":"dated", "days":1})[0], 200)
    expiry = {k["name"]: k["expires"] for k in issuer("GET", keys)[1]}
    check("expiry is optional", expiry["dated"] and expiry["e2e"] is None)
    cases_zip = Path(os.environ.get("CASES_OUT", ROOT / "examples/case-management.zip"))
    if "CASES_OUT" in os.environ:
        sp.run([sys.executable, ROOT / "tools/build_cases.py", cases_zip], check=True,
               env={**os.environ, "PAPILLON_URL": prod.url, "PAPILLON_API_KEY": pk})
    r = a.cli("doctor"); check("doctor finds nothing wrong", r.returncode == 0, r.stdout + r.stderr)
    until(lambda: len(Client(a, key=dk)("GET", "/suite/api/admin/overview")[1]["nodes"]) == 2)
    eq("both nodes are up", [n["up"] for n in Client(a, key=dk)("GET", "/suite/api/admin/overview")[1]["nodes"]], [True, True])
    r = a.cli("health","--json",PAPILLON_API_KEY=dk)
    check("health CLI retrieves admin findings",r.returncode==0 and any(x["check"]=="Process cleanup disabled" for x in json.loads(r.stdout)["findings"]),r.stderr)
    eq("readiness remains available without an admin key",a.cli("health").returncode,0)
    eq("ready check", Client(b).raw("GET", "/health/ready")[0], 200)
    metrics = Client(a, key=dk).raw("GET", "/metrics")[1].decode()
    available = set(re.findall(r"^# TYPE (papillon_\w+)", metrics, re.M))
    check("metrics", available)
    exercise_queue_counts(Client(a,key=dk),sql)
    eq("metrics only on its exact path, which proxies block", [Client(a).raw("GET", p)[0] for p in ("/metrics/", "//metrics", "/%6detrics")], [404, 404, 404])
    dashboard = json.loads((ROOT / "deploy/grafana-dashboard.json").read_text())
    used = set(re.findall(r"papillon_\w+", json.dumps(dashboard)))
    check("dashboard uses six published metrics", len(used) == 6 and used <= available, used - available)

    section("Building and deploying an application")
    r = sp.run([sys.executable, ROOT / "tools/build_sample.py", os.environ.get("SAMPLE_OUT", TMP / "built.zip")], env={**os.environ, "PAPILLON_URL": a.url, "PAPILLON_API_KEY": dk}, capture_output=True, text=True); check("the sample is built through Studio's API", r.returncode == 0, r.stdout + r.stderr)
    dev, pr = Client(a, key=dk), Client(prod, key=pk)
    apps = dev("GET", "/suite/api/studio/objects")[1]; app = next(o for o in apps if o["kind"] == "application")["uuid"]
    r = a.cli("deploy", "export", app, "--out", TMP / "dev.zip", "--url", b.url, "--key", dk); check("export from the other node", r.returncode == 0, r.stderr)
    r = a.cli("check", TMP / "dev.zip")
    check("check finds no gaps in our own package", r.returncode == 0 and "Compatibility warnings:" not in r.stdout and "Not supported yet" not in r.stdout and "ERROR" not in r.stdout, r.stdout)
    def check_package(path):
        r = a.cli("check", path, "--json")
        assert r.returncode == 0, r.stderr
        report = json.loads(r.stdout)
        check(f"check reads {path.name}", report["objects"] and not report["unreadable"], report)
        return report["gaps"]
    for package in sorted((ROOT / "examples").glob("*.zip")):
        eq(f"check finds no gaps in {package.name}", check_package(package), [])
    zip1 = (TMP / "dev.zip").read_bytes()
    before = len(pr("GET", "/suite/api/studio/objects")[1])
    r = a.cli("deploy", "inspect", TMP / "dev.zip", "--url", prod.url, "--key", pk); check("inspection passes", r.returncode == 0 and "0 unchanged" in r.stdout, r.stdout + r.stderr)
    eq("inspection changes nothing", len(pr("GET", "/suite/api/studio/objects")[1]), before)
    target = ["--url", prod.url, "--key", pk]
    live = [app, "--from-url", b.url, "--from-key", dk, *target]
    r = a.cli("deploy", "compare", "--package", TMP/"dev.zip", *target)
    check("compare ZIP with empty target", r.returncode == 0 and "SOURCE_ONLY" in r.stdout and app in r.stdout, r.stderr)
    eq("comparison leaves target alone", len(pr("GET", "/suite/api/studio/objects")[1]), before)
    r = a.cli("deploy", "promote", *live)
    check("promote from the live server", r.returncode == 0 and "IMPORTED" in r.stdout, r.stdout+r.stderr)
    r = a.cli("deploy", "compare", *live)
    check("live comparison after promotion", r.returncode == 0 and r.stdout and all(x.startswith("UNCHANGED") for x in r.stdout.splitlines()), r.stdout+r.stderr)
    r = a.cli("deploy", "import", TMP / "dev.zip", "--name", "First", "--url", prod.url, "--key", pk); check("import into the second environment", r.returncode == 0 and "FAILED" not in r.stdout, r.stdout + r.stderr)
    r = a.cli("deploy", "import", TMP / "dev.zip", "--name", "Again", "--url", prod.url, "--key", pk); check("importing again skips unchanged objects", r.returncode == 0 and "IMPORTED" not in r.stdout and "SKIPPED" in r.stdout, r.stdout)
    r = prod.cli("deploy", "export", app, "--out", TMP / "prod.zip", "--url", prod.url, "--key", pk); check("export again", r.returncode == 0, r.stderr)
    o1, o2 = objects(zipfile.ZipFile(io.BytesIO(zip1))), objects(zipfile.ZipFile(TMP / "prod.zip"))
    check(f"all {len(o1)} files survive the round trip byte for byte", len(o1) > 15 and o1 == o2, [k for k in o1.keys() | o2.keys() if o1.get(k) != o2.get(k)])
    # An import that changes who has access shows in Design changes, as a Designer save does
    pm = next(o["uuid"] for o in pr("GET", "/suite/api/studio/objects")[1] if o["kind"] == "processModel")
    v = pr("GET", f"/suite/api/studio/objects/{pm}")[1]["version"]
    c, r = pr("PUT", f"/suite/api/studio/objects/{pm}", {"version": v, "roles": {"VIEWER": {"users": ["admin"]}}}); check("change access on the target", c == 200, r)
    r = a.cli("deploy", "import", TMP / "dev.zip", "--name", "Back", "--url", prod.url, "--key", pk); check("importing puts the package's access back", r.returncode == 0 and "IMPORTED" in r.stdout, r.stdout + r.stderr)
    eq("and records it as a security change", psql(f"select detail like '%(roles), package import' from pp_audit where target='{pm}' and action='security-change' order by id desc limit 1", "prod").stdout.splitlines()[2].strip(), "t")

    section("Deployment API")
    pk_zip = [("p.zip", zip1)]; meta = {"name": "x", "packageFileName": "p.zip"}
    # Replace one rule in an exported Appian-style package. Both reports should
    # identify each call once and provide a usable alternative on the same line.
    unsupported = TMP / "unsupported.zip"
    with zipfile.ZipFile(io.BytesIO(zip1)) as source, zipfile.ZipFile(unsupported,"w") as out:
        for k in source.namelist():
            xml = source.read(k)
            if k.startswith("content/") and b"<name>EQ_statusColor</name>" in xml:
                xml = re.sub(b"<definition>.*?</definition>",
                    b"<definition>={a!mapField(),regexextract(),a!exportDataStoreEntityToExcel(),a!mapField()}</definition>",xml,flags=re.S)
            out.writestr(k,xml)
    gaps = check_package(unsupported)
    c, inspection = pr.form(f"{DEP}/inspections",meta,[("p.zip",unsupported.read_bytes())])
    assert c == 200, inspection
    warnings = wait_for(pr,"inspections",inspection["uuid"])["summary"]["problems"]["warnings"]
    for call, alternative in [("a!mapField()", "a!safeLink()"), ("regexextract()", "regexfirstmatch()")]:
        for title, entries, key, message in [("check",gaps,"name","message"),("inspection",warnings,"objectName","warningMessage")]:
            lines = [x[message] + " " + x.get("advice","") for x in entries if x[key]=="EQ_statusColor" and call in x[message]]
            check(title+" explains "+call, len(lines)==1 and alternative in lines[0], entries)
    for title, entries, key, message in [("check",gaps,"name","message"),("inspection",warnings,"objectName","warningMessage")]:
        check(title+" recognizes Excel export", all("exportdatastoreentitytoexcel" not in x[message].lower() for x in entries if x[key]=="EQ_statusColor"), entries)
    partial = io.BytesIO()
    with zipfile.ZipFile(io.BytesIO(zip1)) as source, zipfile.ZipFile(partial,"w") as out:
        fields = [k for k in source.namelist() if k.startswith("content/") and k.endswith(".xml")]
        for k in source.namelist():
            if k != fields[0]: out.writestr(k, source.read(k) + (b"<!--changed-->" if k == fields[1] else b""))
    c, diff = pr.form(f"{DEP}/comparisons", meta, [("p.zip", partial.getvalue())])
    changes = {o["uuid"]:o["status"] for o in diff["objects"]}
    eq("comparison separates target-only and changed objects", [changes[Path(k).stem] for k in fields[:2]], ["TARGET_ONLY","CHANGED"])
    eq("no key", Client(prod).form(f"{DEP}/deployments", meta, pk_zip)[0], 401)
    eq("Bearer keys work", Client(prod)("GET", f"{DEP}/deployments/nope", authorization=f"Bearer {pk}")[0], 404)
    eq("no package", pr.form(f"{DEP}/deployments", {"name": "x"})[0], 400)
    eq("no name", pr.form(f"{DEP}/deployments", {"packageFileName": "p.zip"}, pk_zip)[0], 400)
    def migrate(files, kind="deployments", extra=(), package=zip1):
        zipfile_data = io.BytesIO(package)
        with zipfile.ZipFile(zipfile_data, "a") as z:
            for n, data in files: z.writestr("databaseScripts/"+n, data)
        body = {**meta, "databaseScripts":[{"fileName":n,"orderId":str(i)} for i,n,_ in extra]}
        c, r = pr.form(f"{DEP}/{kind}", body, [("p.zip",zipfile_data.getvalue())]+[(n,d) for _,n,d in extra])
        assert c == 200, r
        return wait_for(pr, kind, r["uuid"])
    scripts = [("02-seed.sql", "insert into appdata.migrations values (2)"),
               ("01-init.sql", "create table appdata.migrations(i int); insert into appdata.migrations values(1)")]
    def report(d): return [(s["fileName"],s["status"]) for s in d["summary"]["databaseScripts"]]
    eq("inspection orders SQL without applying", report(migrate(scripts,"inspections")), [("01-init.sql","PENDING"),("02-seed.sql","PENDING")])
    check("inspection left schema alone", psql("select * from appdata.migrations", "prod").returncode != 0)
    eq("failed script fails import", migrate(scripts+[("03.sql","commit")])["status"], "FAILED")
    check("failed batch rolls back DDL", psql("select * from appdata.migrations", "prod").returncode != 0)
    eq("scripts apply in order", report(migrate(scripts)), [("01-init.sql","APPLIED"),("02-seed.sql","APPLIED")])
    extra = [(10,"a.sql",b"insert into appdata.migrations values(4)"),(2,"b.sql",b"insert into appdata.migrations values(3)")]
    eq("skip old files and order attachments numerically", report(migrate(scripts,extra=extra)),
        [("01-init.sql","SKIPPED"),("02-seed.sql","SKIPPED"),("b.sql","APPLIED"),("a.sql","APPLIED")])
    # Recreate the earlier filename-only ledger with real deployment artifacts.
    legacy = """alter table pp_database_script drop constraint pp_database_script_pkey;
        alter table pp_database_script drop column scope;
        alter table pp_database_script add primary key(name)"""
    assert psql(legacy, "prod").returncode == 0
    result = prod.cli("migrate")
    check("upgrade filename-only SQL history", result.returncode == 0, result.stderr)
    eq("upgrade preserves previous executions", report(migrate(scripts)), [("01-init.sql","SKIPPED"),("02-seed.sql","SKIPPED")])
    other_id = "04fd11ce-a663-4040-8c06-5524270ebeaa"
    second = io.BytesIO()
    with zipfile.ZipFile(io.BytesIO(zip1)) as source, zipfile.ZipFile(second,"w") as dest:
        path = f"application/{app}.xml"
        dest.writestr(path.replace(app,other_id),source.read(path).replace(app.encode(),other_id.encode()))
    other_sql = [("01-init.sql","create table appdata.other_migrations(i int)")]
    eq("other application has a pending script with the same name", report(migrate(other_sql,"inspections",package=second.getvalue())), [("01-init.sql","PENDING")])
    eq("second application applies its own script", report(migrate(other_sql,package=second.getvalue())), [("01-init.sql","APPLIED")])
    eq("second application also skips a repeat", report(migrate(other_sql,package=second.getvalue())), [("01-init.sql","SKIPPED")])
    eq("attachment history also survives upgrade", report(migrate([],extra=extra)), [("b.sql","SKIPPED"),("a.sql","SKIPPED")])
    def named_package(name):
        buf = io.BytesIO()
        with zipfile.ZipFile(buf, "w") as z: z.writestr("META-INF/papillon-package-id", name)
        return buf.getvalue()
    # The very same script already ran in this database: another package's copy is skipped too
    for name, expected in (("billing","APPLIED"),("orders","SKIPPED"),("billing","SKIPPED")):
        eq("SQL-only package "+name, report(migrate([("01-init.sql","select 1")],package=named_package(name))), [("01-init.sql",expected)])
    assert psql("insert into pp_database_script(scope,name,sha256,deployment,by) values ('','unknown.sql','legacy','lost','admin')","prod").returncode == 0
    eq("missing legacy artifact blocks replay", migrate([("unknown.sql","create table appdata.unsafe(i int)")])["status"],"FAILED")
    check("ambiguous migration never ran", psql("select * from appdata.unsafe","prod").returncode != 0)
    eq("changed script refused", migrate([("01-init.sql","select 42")])["status"],"FAILED")
    eq("each insert ran once", psql("select string_agg(i::text,',' order by ctid) from appdata.migrations","prod").stdout.splitlines()[2].strip(),"1,2,3,4")

    c, r = pr.form(f"{DEP}/inspections", {"packageFileName": "p.zip"}, [("p.zip", b"not a zip")]); r = wait_for(pr, "inspections", r["uuid"]) if c == 200 else r; check("a broken package is reported", c == 400 or r["status"] == "FAILED", r)
    for v in ("v1", "v3"): c, r = pr.form(f"/suite/deployment-management/{v}/inspections", {"packageFileName": "p.zip"}, pk_zip); check(f"{v} inspection", c == 200 and wait_for(pr, "inspections", r["uuid"], f"/suite/deployment-management/{v}")["status"] == "COMPLETED", r)
    objs = {o["name"]: o for o in pr("GET", "/suite/api/studio/objects")[1]}; lim = objs["EQ_APPROVAL_LIMIT"]["uuid"]
    c, r = pr.form(f"{DEP}/deployments", {**meta, "customizationFileName": "c.properties"}, pk_zip + [("c.properties", f"content.{lim}.VALUE=900\n".encode())]); d = wait_for(pr, "deployments", r["uuid"]); eq("import with a customization file", d["status"], "COMPLETED")
    c, o = pr("GET", f"/suite/api/studio/objects/{lim}"); check("it changed the constant", "900" in json.dumps(o["data"]["value"]), o["data"])

    section("Deployment review")
    prod.cli("user", "add", "rev", "--role", "admin", "--password-stdin", stdin="second console pw 2\n")
    sender, reviewer = Client(prod, "admin", "first console pw 1"), Client(prod, "rev", "second console pw 2")
    eq("an administrator turns review on", reviewer("PUT", "/suite/api/admin/settings/deploy.review", {"value": "true"})[0], 200)
    c, r = pr.form(f"{DEP}/deployments", {**meta, "customizationFileName": "c.properties"}, pk_zip + [("c.properties", f"content.{lim}.VALUE=901\n".encode())])
    held = r.get("uuid")
    eq("a deployment waits for review", pr("GET", f"{DEP}/deployments/{held}")[1].get("status"), "PENDING_REVIEW")
    check("and changes nothing yet", "901" not in json.dumps(pr("GET", f"/suite/api/studio/objects/{lim}")[1]["data"]["value"]))
    eq("the sender can't approve their own", sender("POST", f"/suite/api/admin/deployments/{held}/approve", {})[0], 403)
    eq("another administrator approves it", reviewer("POST", f"/suite/api/admin/deployments/{held}/approve", {"note": "compared"})[0], 200)
    eq("then it runs with its customization file", wait_for(pr, "deployments", held)["status"], "COMPLETED")
    check("and the change is there", "901" in json.dumps(pr("GET", f"/suite/api/studio/objects/{lim}")[1]["data"]["value"]))
    eq("it can't be approved twice", reviewer("POST", f"/suite/api/admin/deployments/{held}/approve", {})[0], 409)
    c, r = pr.form(f"{DEP}/deployments", meta, pk_zip)
    eq("a rejected deployment never runs", (reviewer("POST", f"/suite/api/admin/deployments/{r['uuid']}/reject", {"note": "not today"})[0], pr("GET", f"{DEP}/deployments/{r['uuid']}")[1].get("status")), (200, "REJECTED"))
    reviewer("DELETE", "/suite/api/admin/settings/deploy.review")
    evil = io.BytesIO()
    with zipfile.ZipFile(evil, "w") as z: z.writestr("../../../../tmp/papillon-evil.xml", "<x/>"); z.writestr("META-INF/MANIFEST.MF", "x")
    pr.form(f"{DEP}/inspections", {"packageFileName": "p.zip"}, [("p.zip", evil.getvalue())]); check("paths in a ZIP can't escape", not os.path.exists("/tmp/papillon-evil.xml"))

    section("Promoting new application members")
    studio = "/suite/api/studio/"
    c, bundle = dev("POST", studio+"apps", dict(name="Promotion desk", prefix="PD", generate=False))
    assert c == 200, bundle
    desk = bundle["uuid"]
    def add_rule(client, name):
        c, rule = client("POST", studio+"objects", dict(app=desk, kind="rule", name=name, expression="1"))
        assert c == 200, rule
    def promote_desk():
        result = a.cli("deploy", "promote", desk, "--from-url", b.url, "--from-key", dk, *target)
        assert not result.returncode, result.stderr
        return sorted(o["name"] for o in pr("GET", studio+"objects?app="+desk)[1])
    add_rule(dev, "PD_First")
    eq("first promotion includes its rule", promote_desk(), ["PD_First"])
    add_rule(pr, "PD_Local")
    add_rule(dev, "PD_Second")
    eq("same application version gains the new rule and keeps local members", promote_desk(),
       ["PD_First", "PD_Local", "PD_Second"])

    section("Load tool")
    for account in ("load1", "load2"):
        r = prod.cli("user", "add", account, "--group", "EQ Users", "--group", "EQ Approvers", "--password-stdin", stdin="test workload pw\n")
        assert r.returncode == 0, r.stderr
    assert pr("POST", "/suite/webapi/equipment-categories", {"name": "Test"})[0] == 201
    def load(users):
        return sp.run([sys.executable, ROOT / "tools/load.py", prod.url, "--users", str(users), "--rounds", "1"],
                      env={**os.environ, "PAPILLON_LOAD_PASSWORD": "test workload pw"}, text=True, capture_output=True, timeout=60)
    r = load(3)
    check("missing account stops the load before any writes", r.returncode and "load3" in r.stderr and not pr("GET", "/suite/webapi/equipment-requests")[1], r.stderr)
    r = load(2)
    check("load tool reports the full mix and percentiles", r.returncode == 0 and "28 requests" in r.stdout and "p99 ms" in r.stdout and "task submit" in r.stdout, r.stdout + r.stderr)
    eq("two users each completed their approval", psql("select count(distinct requestedby) from appdata.eq_request where status='Approved'", "prod").stdout.splitlines()[2].strip(), "2")

    section("People and permissions")
    adm = Client(a, "admin", "first console pw 1"); eq("administrator signs in", adm.status, 200)
    if adm("GET", "/suite/api/home")[0] == 403: adm("POST", "/suite/api/password", {"old": "first console pw 1", "new": "second console pw 2"}); adm = Client(a, "admin", "second console pw 2")
    exercise_task_pages(adm, sql, sql_one)
    section("Stored procedures")
    exercise_procedure_types(adm, sql)
    assert sql("""
        create table appdata.call_log(note text);
        create function appdata.preview_note(note text, copies int) returns table(message text)
            language sql stable as $$ select repeat(note,copies) $$;
        create function appdata.preview_note(note int, copies int) returns table(message int)
            language sql stable as $$ select note*copies $$;
        create function appdata.seed_portal() returns int language plpgsql as $$
            declare prior refcursor := 'prior'; begin open prior for select 31 as points; return 1; end $$;
        create procedure appdata.quiet() language plpgsql as $$
            declare spare refcursor := 'unused'; begin
                insert into appdata.call_log values('quiet');
                open spare for select 1;
            end $$;
        create procedure appdata.log_note(in note text, out saved int, out amount float8, out small smallint, out day_saved date, out balance numeric, out token uuid, out details refcursor, out extra refcursor)
            language plpgsql as $$ declare prior refcursor := 'prior'; spare refcursor := 'not "returned"'; probe integer; begin
                insert into appdata.call_log values(note);
                if note='seed' then
                    open spare for select 2;
                elsif note='borrow' then
                    details := 'prior';
                    return;
                elsif note='verify' then
                    if exists(select from pg_cursors where name in ('unused','not "returned"')) then
                        raise exception 'leaked cursor';
                    end if;
                    fetch next from prior into probe;
                    if probe is distinct from 31 or current_setting('statement_timeout')='1s' then
                        raise exception 'wrong portal or timeout';
                    end if;
                    close prior;
                end if;
                details := 'note "detail"';
                if note='split' then
                    open details for select generate_series(1,6000) as points;
                    open extra for select generate_series(1,4001) as points;
                elsif note='bytes' then
                    open details for select repeat('x',5000000) as message;
                    open extra for select repeat('y',5000000) as message;
                elsif note='exact' then
                    -- {"points":7,"message":""} takes 25 bytes before adding the text.
                    open details for select 7 as points, repeat('x',8388608-25) as message;
                elsif note='midbatch' then
                    -- Row three would fail if fetched after the second takes us over budget.
                    open details for select repeat('x', 5000000 + 1/(i-3)) as message from generate_series(1,3) i;
                elsif note='large' then
                    open details for select generate_series(1,10001) as points;
                else
                    open details for select 7 as points, note as message;
                end if;
                if note='reject' then raise exception 'rejected'; end if;
                saved := 42; amount := 2.5; small := 4; day_saved := date '2026-01-03';
                balance := -10002.125; token := '12345678-1234-1234-1234-123456789abc';
            end $$;
    """)
    exercise_routine_cursors(adm, sql, sql_one)
    def routine(expr): return adm("POST", "/suite/api/studio/test", {"expression":expr})
    query = """a!executeStoredProcedureForQuery(dataSource:"jdbc/Papillon", procedureName:"preview_note",
        inputs:{a!storedProcedureInput("copies",2),a!storedProcedureInput(name:"note", value:"O'Brien")})"""
    eq("function inputs bound by name", routine(query)[1]["value"]["results"], [[{"message":"O'BrienO'Brien"}]])
    eq("select integer overload", routine(query.replace('"O\'Brien"', '7'))[1]["value"]["results"], [[{"message":14}]])
    eq("null cannot choose overload", routine(query.replace('"O\'Brien"', 'null'))[1]["value"]["success"], False)
    eq("routine ignores input case", routine(query.replace("copies","CoPiEs"))[1]["value"]["results"], [[{"message":"O'BrienO'Brien"}]])
    for invalid in [query.replace("copies","NOTE"), query.replace("preview_note","absent"), query.replace("jdbc/Papillon","other"),
                    query.replace("copies","note"), query.replace("copies","extra"), query.replace("preview_note","log_note")]:
        eq("invalid routine or input rejected",routine(invalid)[1]["value"]["success"],False)
    eq("routine disabled on a different node",adm("POST","/suite/api/studio/test",{"expression":query},node=b)[1]["value"]["success"], False)
    eq("dynamic procedure name refused",routine(query.replace('"preview_note"', '"preview" & "_note"'))[0],400)
    save_note = """a!executeStoredProcedureOnSave(dataSource:"appdata",procedureName:"log_note",
        inputs:a!storedProcedureInput("note",save!value),onSuccess:a!save(local!result,fv!parameters.saved+fv!parameters.amount+fv!parameters.small+day(fv!parameters.day_saved)+fv!parameters.balance+len(fv!parameters.token)+fv!resultSets[1][1].points),
        onError:a!save(local!result,fv!errorMessage))"""
    eq("procedure not run on render", routine(save_note)[0],400)
    form = Screen(adm, kind="preview", expression=f'''a!localVariables(local!result,
        {{a!textField(label:"Note",saveInto:{save_note}),a!textField(label:"Result",readOnly:true,value:local!result)}})''')
    assert form.status == 200, form.r
    eq("opening a screen does not write",sql_one("select count(*) from appdata.call_log"),"0")
    note = "O'Brien; $1"
    eq("execute on save",form.send("Note",note)[0],200)
    eq("output reaches callback",find(form.ui,labelled("Result"))["value"],{"$dec":-9907.625})
    eq("procedure error handled",form.send("Note","reject")[0],200)
    eq("error reaches callback",find(form.ui,labelled("Result"))["value"],"Stored procedure execution failed")
    log = a.cli("logs","server").stdout
    check("log SQLSTATE without procedure text", "Stored procedure failed: P0001" in log and 'Stored procedure failed: "rejected"' not in log)
    eq("oversized procedure cursor handled",form.send("Note","large")[0],200)
    eq("cursor overflow reaches error callback",find(form.ui,labelled("Result"))["value"],"Cursor returned more than 10000 rows")
    for note_key, reason in [("split","Cursor returned more than 10000 rows"),("bytes","Cursor results exceed 8 MiB"),("midbatch","Cursor results exceed 8 MiB")]:
        eq("combined cursor overflow handled",form.send("Note",note_key)[0],200)
        eq("combined cursor limit",find(form.ui,labelled("Result"))["value"],reason)
    eq("only the successful call persists",sql_one("select note from appdata.call_log"),note)
    eq("exact cursor budget accepted",form.send("Note","exact")[0],200)
    eq("exact budget reaches success callback",find(form.ui,labelled("Result"))["value"],{"$dec":-9907.625})
    # A function gives the caller a portal before any procedures run. Procedures
    # must leave it alone, close their own extras and restore the caller's timeout.
    def invocation(key, seconds):
        return save_note.replace("save!value",f'"{key}"').replace('inputs:',f'timeout:{seconds},inputs:')
    before = ','.join(f'a!executeStoredProcedureOnSave(dataSource:"appdata",procedureName:"{name}")' for name in ["seed_portal","quiet"])
    actions = before + "," + ",".join(invocation(key,seconds) for key,seconds in [("seed",1),("borrow",1),("verify",30)])
    probe = Screen(adm,kind="preview",expression=f'''a!localVariables(local!result,
        {{a!buttonWidget(label:"Probe",saveInto:{{{actions}}}),a!textField(label:"Result",readOnly:true,value:local!result)}})''')
    eq("five calls in one save",probe.send("Probe")[0],200)
    eq("only the caller portal survives and timeout is restored",find(probe.ui,labelled("Result"))["value"],{"$dec":-9907.625})
    eq("borrowed cursor rejected",sql_one("select count(*) from appdata.call_log where note='borrow'"),"0")
    eq("procedure without outputs succeeded",sql_one("select count(*) from appdata.call_log where note='quiet'"),"1")
    eq("procedure with extra cursor succeeded",sql_one("select count(*) from appdata.call_log where note='seed'"),"1")
    assert sql("drop function appdata.seed_portal; drop procedure appdata.quiet; drop procedure appdata.log_note; drop function appdata.preview_note(text,int), appdata.preview_note(int,int); drop table appdata.call_log")
    import saml
    saml.exercise(adm, Client(a), TMP, eq, sql_one)
    P = {}
    passwords = {"ana": "long passphrase 1", "ben": "long passphrase 2", "dee": "long passphrase 3", "zed": "long passphrase 4"}
    for n, role in [("ana", "user"), ("ben", "user"), ("dee", "designer"), ("zed", "user")]:
        c, r = adm("POST", "/suite/api/admin/users", {"username": n, "firstName": n.title(), "lastName": "T", "email": f"{n}@example.com", "role": role}); assert c == 200, r
        x = Client(a, n, r["password"])
        if n == "ana": eq("a one-time password only allows changing it", x("GET", "/suite/api/home")[0], 403)
        x("POST", "/suite/api/password", {"old": r["password"], "new": passwords[n]}); P[n] = Client(a, n, passwords[n])
    ana, ben, dee, zed = (P[n] for n in ("ana", "ben", "dee", "zed"))
    exercise_presets(adm, ben, b)
    eq("designers cannot compare", dee.form(f"{DEP}/comparisons", meta, pk_zip)[0], 403)
    eq("designers cannot promote", dee.form(f"{DEP}/deployments", meta, pk_zip)[0], 403)
    before_sessions = sql_one("select count(*) from pp_session where username='ana'")
    eq("reject a password containing the username", ana("POST", "/suite/api/password", {"old":passwords["ana"], "new":"the-ANA-account"})[0], 400)
    eq("rejection leaves sessions alone", sql_one("select count(*) from pp_session where username='ana'"), before_sessions)
    other = Client(b, "ana", passwords["ana"])
    eq("second device is signed in", other("GET", "/suite/api/me")[0], 200)
    others = "/suite/api/logout/others"
    eq("a key cannot sign out sessions", dev("POST", others)[0], 403)
    eq("signing out other devices needs CSRF", ana("POST", others, x_csrf=None)[0], 403)
    eq("sign out other devices", ana("POST", others)[0], 200)
    eq("second device is signed out", other("GET", "/suite/api/me")[0], 401)
    eq("current session stays signed in", ana("GET", "/suite/api/me", node=b)[0], 200)
    eq("another user stays signed in", ben("GET", "/suite/api/me")[0], 200)
    base = "/suite/api/documents"
    c, files = ana("POST", base, b'--up\r\nContent-Disposition: form-data; name="file"; filename="note.txt"\r\n\r\nhello\r\n--up--\r\n', content_type="multipart/form-data; boundary=up")
    eq("upload succeeds", c, 200)
    c, own = adm("POST", base, b'--up\r\nContent-Disposition: form-data; name="file"; filename="own.txt"\r\n\r\nmine\r\n--up--\r\n', content_type="multipart/form-data; boundary=up")
    assert c == 200, own
    text_url = base + "/" + own[0]["id"]
    eq("text viewer uses plain text", adm.raw("GET", text_url + "?preview=1")[2]["content-type"], "text/plain; charset=utf-8")
    eq("the viewer checks the same permissions", ana.raw("GET", text_url + "?preview=1")[0], 403)
    check("ordinary text downloads stay attachments", "attachment" in adm.raw("GET", text_url)[2]["content-disposition"])
    def office(ext, part, xml):
        data = io.BytesIO()
        with zipfile.ZipFile(data, "w", zipfile.ZIP_DEFLATED) as z:
            z.writestr(part, xml)
        url = base + "/" + adm.upload("memo." + ext, data.getvalue())
        eq("only the reader can see the file card", ana("GET", url + "?preview=card")[0], 403)
        eq("Office preview permission", ana("GET", url + "?preview=1")[0], 403)
        eq("Office download bytes", adm.raw("GET", url)[1], data.getvalue())
        status, body, headers = adm.raw("GET", url + "?preview=1")
        assert status == 200 and headers["content-type"] == "text/plain; charset=utf-8"
        return body.decode()
    eq("docx text only", office("DOCX", "word/document.xml", '<w:document xmlns:w="urn:w"><w:p><w:t>A &amp; B</w:t></w:p><w:p><w:t>&lt;b&gt;</w:t></w:p></w:document>'), "A & B\n<b>")
    eq("first slide", office("pptx", "ppt/slides/slide1.xml", "<p><t>Sales</t></p>"), "Sales")
    eq("OpenDocument text", office("odt", "content.xml", "<p>Open <span>Office</span></p>"), "Open Office")
    for xml in ("<p>", "<p>" + "x" * (1 << 20) + "</p>"):
        check("bad or oversized XML falls back to the download", office("odt", "content.xml", xml).startswith("Preview unavailable"))
    data = base + "/" + adm.upload("costs.csv", b"item,cost\n<b>Lamp</b>,2\n")
    eq("a CSV file previews as a table", adm("GET", data + "?preview=sheet")[1]["rows"], [["item", "cost"], ["<b>Lamp</b>", "2"]])
    eq("spreadsheet preview permission", ana("GET", data + "?preview=sheet")[0], 403)
    eq("a broken workbook says so", "Download the file" in adm("GET", base + "/" + adm.upload("bad.xlsx", b"no") + "?preview=sheet")[1]["note"], True)
    eq("only spreadsheets have a sheet preview", adm("GET", text_url + "?preview=sheet")[0], 400)
    for kind in ("fileUploadField", "signatureField"):
        def attachment(initial):
            return Screen(adm, kind="preview", expression=f'a!localVariables(local!doc: {initial}, a!{kind}(label: "Attach", value: local!doc, saveInto: local!doc))')
        form = attachment("null")
        eq(kind + " accepts own upload", form.send("Attach", [own[0]["id"]])[0], 200)
        foreign = files[0]["id"]
        eq(kind + " refuses another uploader's document", form.send("Attach", [own[0]["id"], foreign])[0], 400)
        eq(kind + " retains existing document", attachment(f'todocument("{foreign}")').send("Attach", [foreign])[0], 200)
        eq(kind + " can clear", form.send("Attach", [])[0], 200)
    # Browsers list folders and groups a column at a time, with only what the person may see
    assert sql("insert into pp_folder(id,name,parent,created_by) values ('b-root','Shelf',null,'dee'),('b-new','New','b-root','dee'),('b-old','Archive','b-root','dee'),('b-private','Elsewhere',null,'ben'),('b-secret','Secret','b-private','ben')")
    memo = dee.upload("memo.txt", b"1"); assert sql(f"update pp_document set folder='b-old' where id='{memo}'")
    def browser(kind, root, extra="", who=dee, start="null"):
        folders = kind.startswith(("document", "folder"))
        return Screen(who, kind="preview", expression=f"""a!localVariables(local!at: {start}, local!pick: null, {{
            a!{kind}BrowserFieldColumns(label: "Look", {"rootFolder" if folders else "rootGroup"}: {root}, {"navigationValue" if folders else "pathValue"}: local!at,
                {"navigationSaveInto" if folders else "pathSaveInto"}: local!at, selectionValue: local!pick, selectionSaveInto: local!pick{extra}),
            a!textField(label: "Picked", value: if(isnull(local!pick), "nothing", tostring(local!pick)), readOnly: true)}})""")
    columns = lambda s: [[n["label"] for n in l] for l in find(s.ui, labelled("Look"))["levels"]]
    chosen = lambda s: find(s.ui, labelled("Picked"))["value"]
    s = browser("document", 'tofolder("b-root")'); eq("a document browser lists folders by name", columns(s), [["Archive", "New"]])
    eq("opening one shows what's in it", (s.send("Look", {"level": 0, "index": 0})[0], columns(s), chosen(s)), (200, [["Archive", "New"], ["memo"]], "nothing"))
    eq("clicking a document selects it", (s.send("Look", {"level": 1, "index": 0})[0], chosen(s) != "nothing", find(s.ui, labelled("Look"))["levels"][1][0]["selected"]), (200, True, True))
    eq("a click outside the columns is refused", s.send("Look", {"level": 7, "index": 0})[0], 400)
    eq("it opens where navigationValue says", columns(browser("document", 'tofolder("b-root")', start='tofolder("b-old")')), [["Archive", "New"], ["memo"]])
    eq("but not outside the root folder", columns(browser("document", 'tofolder("b-root")', start='tofolder("b-private")')), [["Archive", "New"]])
    eq("someone without access sees nothing in it", columns(browser("document", 'tofolder("b-private")')), [[]])
    s = browser("folder", 'tofolder("b-root")'); s.send("Look", {"level": 0, "index": 0}); eq("a folder browser opens and selects, without documents", (columns(s), chosen(s) != "nothing"), ([["Archive", "New"], []], True))
    s = browser("documentAndFolder", 'tofolder("b-root")', ", readOnly: true"); eq("read-only still browses", (s.send("Look", {"level": 0, "index": 0})[0], columns(s), chosen(s)), (200, [["Archive", "New"], ["memo"]], "nothing"))
    eq("but selects nothing", s.send("Look", {"level": 1, "index": 0})[0], 400)
    crew = next(g["uuid"] for g in adm("GET", "/suite/api/admin/groups")[1] if g["name"] == "EQ Users")
    assert sql(f"insert into pp_group_member values ('{crew}','ana',false) on conflict do nothing")
    users = f'togroup("{crew}")'
    s = browser("user", users); at = [n["label"] for n in find(s.ui, labelled("Look"))["levels"][0]].index("Ana T")
    eq("a user browser selects a member", (s.send("Look", {"level": 0, "index": at})[0], chosen(s)), (200, "ana"))
    eq("and a second click clears it", (s.send("Look", {"level": 0, "index": at})[0], chosen(s)), (200, "nothing"))
    check("a group browser can hide people", "Ana T" in str(columns(browser("group", users))) and "Ana T" not in str(columns(browser("group", users, ", hideUsers: true"))))
    s = browser("group", users); at = columns(s)[0].index("Ana T"); eq("and never selects one", s.send("Look", {"level": 0, "index": at})[0], 400)
    check("a path must follow the memberships", "isn't a member" in json.dumps(browser("userAndGroup", users, start='{touser("dee")}').r))
    eq("no root shows only the label", find(browser("user", "null").ui, labelled("Look"))["levels"], [])
    assert sql(f"update pp_document set folder=null where id='{memo}'; delete from pp_folder where id like 'b-%'")
    # a!submitUploadedFiles() files uploads without a submit button, and a document as target gets a new version
    assert sql("insert into pp_folder(id,name,parent,created_by) values ('f-submitted','Submitted',null,'admin')")
    place = lambda d: sql_one(f"select coalesce(folder,'none') from pp_document where id='{d}'")
    def uploader(target, save="a!submitUploadedFiles(onSuccess: a!save(local!said, \"Filed\"), onError: a!save(local!said, fv!error.message))", kind="fileUploadField"):
        return Screen(adm, kind="preview", expression=f"""a!localVariables(local!doc: null, local!other: null, local!said: "Nothing yet", {{
            a!{kind}(label: "File", target: {target}, value: local!doc, saveInto: local!doc),
            a!{kind}(label: "Other", target: {target}, value: local!other, saveInto: local!other),
            a!textField(label: "Said", value: local!said, readOnly: true),
            a!buttonWidget(label: "Keep", submit: false, saveInto: {save})}})""")
    said = lambda form: find(form.ui, labelled("Said"))["value"]
    for kind in ("fileUploadField", "signatureField"):
        form = uploader('tofolder("f-submitted")', kind=kind); d = adm.upload("sheet.png", b"\x89PNG\r\n\x1a\n")
        form.send("File", [d]); eq(kind + " waits for a!submitUploadedFiles", place(d), "none")
        eq(kind + " is filed by it", (form.send("Keep")[0], said(form), place(d)), (200, "Filed", "f-submitted"))
        eq("submitting again is harmless", (form.send("Keep")[0], place(d)), (200, "f-submitted"))
    form = uploader('tofolder("f-submitted")', save="a!submitUploadedFiles(documents: local!other)"); d, e_ = adm.upload("one.txt", b"1"), adm.upload("two.txt", b"2")
    form.send("File", [d]); form.send("Other", [e_]); form.send("Keep")
    eq("documents limits which files are submitted", (place(d), place(e_)), ("none", "f-submitted"))
    form = uploader('tofolder("f-nowhere")'); d = adm.upload("lost.txt", b"1"); form.send("File", [d]); c, r = form.send("Keep")
    check("a folder that can't take files runs onError", c == 200 and "Editor rights" in said(form) and place(d) == "none", said(form))
    check("it doesn't run while a screen is shown", "only run when something is saved" in json.dumps(Screen(adm, kind="preview", expression="a!submitUploadedFiles()").r))
    form = Screen(adm, kind="preview", expression="""a!localVariables(local!doc: null, {
        a!fileUploadField(label: "File", target: tofolder("f-submitted"), fileDescriptions: "Signed copy", value: local!doc, saveInto: local!doc),
        a!buttonWidget(label: "Send", submit: true, saveInto: a!submitUploadedFiles())})"""); d = adm.upload("signed.txt", b"1"); form.send("File", [d])
    eq("a button that files uploads and submits keeps their descriptions", (form.send("Send")[0], place(d), sql_one(f"select description from pp_document where id='{d}'")), (200, "f-submitted", "Signed copy"))
    x = Screen(dee, kind="preview", expression='a!localVariables(local!doc: todocument("long-gone"), a!fileUploadField(label: "File", fileDescriptions: "x", value: local!doc, saveInto: local!doc))')
    eq("a deleted file with a description doesn't stop the form opening", x.status, 200)
    manual = adm.upload("manual.txt", b"first"); assert sql(f"update pp_document set folder='f-submitted' where id='{manual}'")
    revision = lambda d: sql_one(f"select version||' '||name from pp_document where id='{d}'")
    form = uploader(f'todocument("{manual}")'); d = adm.upload("changed.txt", b"second"); form.send("File", [d]); form.send("Keep"); form.send("Keep")
    eq("a document as target gets one new version and keeps its name", (said(form), revision(manual), adm.raw("GET", base + "/" + manual)[1]), ("Filed", "2 manual", b"second"))
    eq("the earlier version stays in its history", adm.raw("GET", base + "/" + manual + "/versions/1")[1], b"first")
    form = uploader(f'todocument("{manual}")'); form.send("File", [adm.upload("wrong.png", b"\x89PNG\r\n\x1a\n")]); form.send("Keep")
    check("the new version needs the same kind of file", ".txt" in said(form) and revision(manual) == "2 manual", said(form))
    form = uploader(f'todocument("{manual}")'); form.send("File", [adm.upload("x.txt", b"x"), adm.upload("y.txt", b"y")]); form.send("Keep")
    check("and one file", "one file" in said(form) and revision(manual) == "2 manual", said(form))
    assert sql(f"update pp_document set locked_by='someone' where id='{manual}'")
    form = uploader(f'todocument("{manual}")'); form.send("File", [adm.upload("x.txt", b"x")]); c, r = form.send("Keep")
    check("a locked document can't be replaced by an upload", "nlock this document" in said(form) and revision(manual) == "2 manual", (c, r, said(form)))
    assert sql(f"update pp_document set locked_by=null where id='{manual}'")
    form = Screen(adm, kind="preview", expression="""a!localVariables(local!doc: null, {
        a!fileUploadField(label: "Proof", value: local!doc, saveInto: local!doc, maxSelections: 2, fileNames: "Proof: " & fv!file.name & " " & fv!file.size,
          validations: {if(length(fv!files) > 1, "One is enough", null), if(contains(touniformstring(fv!files.extension), "exe"), "No programs", null), if(sum(fv!files.size) > 5, "Too big", null)}),
        a!buttonWidget(label: "Go", submit: true)})""")
    proof = lambda: find(form.ui, labelled("Proof"))
    small, large = adm.upload("a.txt", b"123"), adm.upload("b.exe", b"1234567")
    check("an empty upload passes checks on fv!files", form.status == 200 and not [x for x in proof().get("validations") or [] if x], form.r)
    c, r = form.send("Proof", [small]); eq("fileNames names the upload from fv!file", (c, proof()["value"]["label"]), (200, "Proof_ a 3")); eq("an upload shows its extension beside its name", proof()["value"]["ext"], "txt")
    form.send("Proof", [small, large]); eq("validations read each file's extension and size", [x for x in proof()["validations"] if x], ["One is enough", "No programs", "Too big"])
    eq("a file already there keeps its name", proof()["value"][0]["label"], "Proof_ a 3")
    eq("and they stop the form", len(form.send("Go")[1].get("problems", [])) >= 3, True)
    eq("maxSelections is checked on the server", form.send("Proof", [small, large, adm.upload("c.txt", b"1")])[0], 400)
    # A grid selection is rows the grid showed, as plain keys
    pick = Screen(adm, kind="preview", expression='a!localVariables(local!sel: {}, {a!gridField(label: "Pick", data: {a!map(id: 1, n: "a"), a!map(id: 2, n: "b"), a!map(id: 3, n: "c")}, columns: a!gridColumn(label: "N", value: fv!row.n), selectable: true, maxSelections: 2, selectionValue: local!sel, selectionSaveInto: local!sel), a!textField(label: "Got", value: joinarray(local!sel, ","), readOnly: true)})')
    grid = find(pick.ui, labelled("Pick")); keys = grid.get("ids") or [1, 2, 3]
    c, r = pick.send("Pick", [keys[1]])
    check("a shown row can be selected", c == 200 and find(pick.ui, labelled("Got"))["value"] == str(keys[1]), (c, r, keys))
    eq("a row the grid didn't show can't", pick.send("Pick", [999])[0], 400)
    eq("a selection can't carry a document reference", pick.send("Pick", [{"$obj": "document", "id": "x"}])[0], 400)
    eq("maxSelections holds", pick.send("Pick", keys[:3])[0], 400)
    eq("a grid without selection takes none", Screen(adm, kind="preview", expression='a!gridField(label: "Plain", data: {a!map(id: 1)}, columns: a!gridColumn(label: "I", value: fv!row.id))').send("Plain", [1])[0], 400)
    field = b'--up\r\nContent-Disposition: form-data; name="note"\r\n\r\nx\r\n'
    eq("multipart requests stop at 128 fields", ana("POST", base, field * 129 + b'--up--\r\n', content_type="multipart/form-data; boundary=up")[0], 413)
    def two_fields(extra):
        data = (field[:-2] + b'a' * ((6 << 19) - 1) + b'\r\n') * 2
        return ana("POST", base, data + extra + b'--up--\r\n', node=b, content_type="multipart/form-data; boundary=up")[0]
    eq("multipart framing does not count against payload", two_fields(b''), 200)
    eq("multipart fields share upload budget", two_fields(field), 413)
    url = base + "/" + files[0]["id"]
    eq("uploader can download on another node", ana.raw("GET", url, node=b)[1], b"hello")
    eq("administrator can download", adm.raw("GET", url)[1], b"hello")
    eq("unrelated user cannot download upload", ben.raw("GET", url)[0], 403)
    record = json.dumps({"source": "upload_test", "roles": {"viewer": {"users": ["zed"]}},
                         "fields": [{"name": "attachment", "column": "attachment", "type": "Document"}]})
    assert sql(f"""create table appdata.upload_test (attachment text);
        insert into appdata.upload_test values ('{files[0]['id']}');
        insert into pp_object(uuid,kind,name,path,xml,data) values ('upload-test','recordType','Uploads','uploads.xml','','{record}')""")
    eq("hidden record type cannot grant document access", ben.raw("GET", url)[0], 403)
    eq("record type viewer can download attachment", zed.raw("GET", url)[1], b"hello")
    refs = json.dumps({"attachments": [{"$obj": "document", "id": files[0]["id"]}]})
    assert sql(f"insert into pp_process(model,model_version,name,status,pvs,state,initiator) values ('upload-test',1,'Upload','completed','{refs}','{{}}','ben')")
    eq("process initiator can download nested attachment", ben.raw("GET", url)[0], 200)
    # This synthetic process points at a record type instead of a process model.
    assert sql("delete from pp_process where model='upload-test'")
    def version(client, path, filename, data, expected=1):
        body = f'--up\r\nContent-Disposition: form-data; name="file"; filename="{filename}"\r\n\r\n'.encode() + data + b"\r\n--up--\r\n"
        return client("POST", path + "/versions?version=" + str(expected), body, content_type="multipart/form-data; boundary=up")
    eq("a record viewer cannot replace an attachment", version(zed, url, "note.txt", b"oops")[0], 403)
    eq("its uploader can't replace an attachment others rely on", version(ana, url, "new.txt", b"swapped")[0], 403)
    eq("an administrator uploads a second version with the same ID", version(adm, url, "new.txt", b"second"), (200, {"id": files[0]["id"], "version": 2}))
    eq("stale upload is refused", version(adm, url, "new.txt", b"stale")[0], 409)
    eq("a record sees the current version", zed.raw("GET", url)[1], b"second")
    eq("history stays private", zed.raw("GET", url+"/versions/1")[0], 403)
    eq("both versions are downloadable across nodes", [ana.raw("GET", url+"/versions/"+str(i), node=b)[1] for i in [1,2]], [b"hello", b"second"])
    eq("missing version", ana.raw("GET", url+"/versions/3")[0], 404)
    groups = {g["name"]: g["uuid"] for g in adm("GET", "/suite/api/admin/groups")[1]}
    for g, u in [("EQ Users", "ana"), ("EQ Approvers", "ben")]: eq(f"{u} joins {g}", adm("POST", f"/suite/api/admin/groups/{groups[g]}/members", {"id": u})[0], 200)
    eq("a session works on both nodes", ana("GET", "/suite/api/home", node=b)[0], 200)
    eq("changes need the CSRF token", ana("POST", "/suite/api/logout", x_csrf=None)[0], 403)
    eq("users can't open Designer", ana("GET", "/suite/api/studio/objects")[0], 403)
    eq("designers can", dee("GET", "/suite/api/studio/objects")[0], 200)
    eq("designers can't administer", dee("GET", "/suite/api/admin/users")[0], 403)
    eq("people outside the group can't see the site", zed("GET", "/suite/api/site/equipment")[0], 404)
    eq("or its Web API", zed("GET", "/suite/webapi/equipment-requests")[0], 404)
    site_rules = "/suite/api/admin/groups/" + groups["EQ Users"] + "/rules"
    assert adm("PUT", site_rules, {"rules": [{"field": "username", "value": "ZED"}]})[0] == 200
    eq("session gains rule access across nodes", zed("GET", "/suite/api/site/equipment", node=b)[0], 200)
    assert adm("PUT", site_rules, {"rules": []})[0] == 200
    eq("session loses rule access immediately", zed("GET", "/suite/api/site/equipment")[0], 404)

    for _ in range(12): code = Client(a, "zed", "guess").status
    check("guessing passwords locks the account", code == 429 and Client(b, "zed", passwords["zed"]).status == 429, code)
    eq("sign-in history is private", dee("GET", "/suite/api/admin/logins")[0], 403)
    attempts = adm("GET", "/suite/api/admin/logins")[1]
    eq("last five attempts failed", [(x["username"], x["ok"]) for x in attempts[:5]], [("zed", False)] * 5)
    unlock = "/suite/api/admin/users/ZED/unlock"
    eq("a user cannot unlock their account", zed("POST", unlock)[0], 403)
    eq("an administrator can unlock it", adm("POST", unlock)[0], 200)
    eq("unlock keeps the password", Client(b, "zed", passwords["zed"]).status, 200)
    with ThreadPoolExecutor(24) as pool: codes = list(pool.map(lambda i: Client((a, b)[i % 2], "zed", "guess").status, range(24)))
    check("guesses sent at once still stop at the limit", sum(c != 429 for c in codes) <= 5 and codes.count(429) >= 19, codes)
    assert adm("POST", unlock)[0] == 200
    def locked(user): return next(u["locked"] for u in adm("GET", "/suite/api/admin/users")[1] if u["username"] == user)
    assert sql("""insert into pp_login(username,ip,ok)
        select 'ana','127.0.0.1',false from generate_series(1,50);
        insert into pp_login(username,ip,ok) values ('other','192.0.2.1',false)""")
    eq("a shared address locks a recent user", locked("zed"), True)
    assert sql("update pp_login set at=now()-interval '1 hour' where lower(username)='zed'")
    eq("no current address on file", locked("zed"), False)
    eq("even correct credentials are blocked", Client(b, "zed", passwords["zed"]).status, 429)
    eq("a blocked attempt identifies the address", locked("zed"), True)
    eq("unlock a shared address", adm("POST", unlock)[0], 200)
    eq("the console and login agree", (locked("zed"), Client(b, "zed", passwords["zed"]).status), (False, 200))
    eq("another account keeps its own lock", locked("ana"), True)
    eq("unrelated addresses stay unchanged", sql_one("select count(*) from pp_login where ip='192.0.2.1' and not address_cleared"), "1")
    assert adm("POST", "/suite/api/admin/users/ana/unlock")[0] == 200
    zone = "/suite/api/admin/zone"
    eq("set environment zone", adm("PUT", zone, {"zone":"America/New_York"})[0], 200)
    def local(): return adm("POST", "/suite/api/studio/test", {"expression": 'text(datetime(2024,7,1,2), "yyyy-MM-dd HH:mm z")'})[1]["value"]
    eq("default crosses midnight", local(), "2024-06-30 22:00 EDT")
    clock = Screen(adm, kind="preview", expression='a!localVariables(local!d, a!dateTimeField(label:"When",value:local!d,saveInto:local!d))')
    eq("local form entry on second node", clock.send("When", {"$wall":"2024-06-30T22:00"}, node=b)[0], 200)
    eq("form returns UTC", find(clock.ui, labelled("When"))["value"], {"$dt":"2024-07-01T02:00:00.000Z"})
    check("missing spring hour refused", clock.send("When", {"$wall":"2024-03-10T02:15"})[0] >= 400)
    eq("own zone", adm("POST", "/suite/api/zone", {"zone":"Asia/Kathmandu"})[0], 200)
    eq("quarter hour offset", local(), "2024-07-01 07:45 +0545")
    check("bad time zone refused", adm("POST", "/suite/api/zone", {"zone":"Mars/Olympus"})[0] >= 400)
    eq("admin restores inheritance", adm("PUT", "/suite/api/admin/users/admin", {"zone":""})[0], 200)
    eq("inherited again", local(), "2024-06-30 22:00 EDT")
    eq("restore GMT", adm("PUT", zone, {"zone":"GMT"})[0], 200)
    import base64, hmac
    policy = "/suite/api/admin/two-step"
    eq("designers cannot set two-step policy", dee("PUT", policy, [])[0], 403)
    eq("require an authenticator for users", adm("PUT", policy, ["user"])[0], 200)
    eq("a session without a code stops working once it's required", zed("GET", "/suite/api/me")[0], 401)
    credentials = {"username":"zed", "password":passwords["zed"]}
    def otp(**extra): return Client(b)("POST", "/suite/api/login", {**credentials, **extra})
    status, body, headers = Client(a).raw("POST", "/suite/api/login", credentials)
    check("enrollment without a session", status == 202 and not headers.get("set-cookie") and json.loads(body)["qr"])
    seed = base64.b32decode(json.loads(body)["seed"])
    def digits(step):
        mac = hmac.digest(seed, step.to_bytes(8, "big"), "sha1")
        i = mac[-1] & 15
        return "%06d" % ((int.from_bytes(mac[i:i+4], "big") & 0x7fffffff) % 1000000)
    eq("wrong code", otp(code="wrong")[0], 401)
    # The code of the step before is used on purpose, so don't start just before a step ends
    if time.time() % 30 > 24: time.sleep(31 - time.time() % 30)
    now = int(time.time())//30
    status, enrolled = otp(code=digits(now-1))
    check("confirm on another node", status == 200 and len(enrolled["recovery"]) == 8, status)
    eq("enrollment invalidates earlier sessions", zed("GET", "/suite/api/me")[0], 401)
    basic = "Basic " + base64.b64encode(("zed:" + passwords["zed"]).encode()).decode()
    eq("Basic cannot skip two-step", Client(a).raw("GET", "/suite/webapi/equipment-requests", authorization=basic)[0], 401)
    eq("remove requirement", adm("PUT", policy, [])[0], 200)
    eq("setting one up by choice needs the person's session, not just the password", Client(a)("POST", "/suite/api/login", {**credentials, "enroll": True})[0], 403)
    eq("enrolled user still needs a code", otp(), (202, {"challenge":True}))
    eq("normal code", otp(code=digits(now))[0], 200)
    eq("reject replay", otp(code=digits(now))[0], 401)
    backup = enrolled["recovery"][0]
    eq("recovery code", otp(code=backup)[0], 200)
    eq("used recovery code", otp(code=backup)[0], 401)
    eq("admin resets two-step", adm("POST", "/suite/api/admin/users/zed/reset-two-step")[0], 200)
    zed = Client(b, "zed", passwords["zed"])
    eq("reset restores password access", zed.status, 200)
    for node, secure in ((a, False), (prod, True)):
        c, _, login = Client(node).raw("POST", "/suite/api/login", {"username":"admin", "password":"first console pw 1"})
        eq("password sign-in issues a session", c, 200)
        cookie = login.get("set-cookie", "").split("; ")
        check("session cookie is private and SameSite=Lax", cookie[0].startswith("papillon_session=") and "HttpOnly" in cookie and "SameSite=Lax" in cookie)
        eq("Secure follows the public URL", "Secure" in cookie, secure)
        for h in (login, Client(node).raw("GET", "/suite/")[2], Client(node).raw("GET", "/suite/api/me")[2]):
            check("content security policy", "default-src 'self'" in h.get("content-security-policy", ""))
            eq("no MIME sniffing", h.get("x-content-type-options"), "nosniff")
            eq("same-origin referrers", h.get("referrer-policy"), "same-origin")
            eq("HSTS follows the public URL", h.get("strict-transport-security"), "max-age=31536000" if secure else None)
    eq("static files can't be used to read others", b"secret.key" in b"".join(Client(a).raw("GET", "/suite/static/" + x)[1] for x in ("../../conf/passwords.properties", "..%2f..%2fconf%2fpasswords.properties", "%2e%2e/conf/passwords.properties")), False)

    section("Running the application across both nodes")
    for n in ("Monitors", "Phones", "Laptops"): c, r = dev("POST", "/suite/webapi/equipment-categories", {"name": n})
    eq("Web API creates data", c, 201); eq("Web API rejects bad data", dev("POST", "/suite/webapi/equipment-categories", {})[0], 400)
    def ask(title, cost):
        s = Screen(ana, kind="page", site="equipment", page="new"); assert s.status == 200, s.r
        nodes = [a, b]
        for i, (l, v) in enumerate([("Title", title), ("Category", 2), ("Quantity", 2), ("Estimated cost", cost), ("Needed by", "2030-01-01"), ("Reason", "Because")]):
            c, r = s.send(l, v, node=nodes[i % 2]); assert c == 200, r
        return s
    s = Screen(ana, kind="page", site="equipment", page="new"); c, r = s.send("Send request"); check("required fields are checked on the server", c == 200 and len(r.get("problems", [])) >= 4, r)
    c, r = s.send("Category", 99); check("a choice that wasn't offered is refused", c == 400, (c, r))
    edit = {"screen": s.r["screen"], "revision": 0, "id": find(s.ui, labelled("Title"))["#id"]}
    results = race(a, b, lambda node: ana("POST", "/suite/api/event", dict(edit, value="first" if node is a else "second"), node=node)[0])
    eq("only one edit wins from the same screen revision", sorted(results), [200, 409])
    small = ask("Small <b>one</b>", 300)
    results = race(a, b, lambda node: small.send("Send request", node=node))
    eq("a form filled in on alternating nodes is sent once", sum(c == 200 and bool(r.get("done")) for c, r in results), 1)
    ask("Large'; drop table eq_request;--", 1500).send("Send request", node=b)
    ts = until(lambda: ben("GET", "/suite/api/tasks")[1]); check("the approver gets one task", len(ts or []) == 1, ts)
    x = Screen(ana, kind="task", id=ts[0]["id"]); check("the requester can't open it", x.status in (400, 403, 404) and not x.ui, (x.status, x.r))
    path = f"/suite/api/tasks/{ts[0]['id']}/"
    eq("a group member must first accept", ben("POST", path+"reassign", {"username":"zed"})[0], 403)
    eq("accept a group task", ben("POST", path+"accept", {})[0], 200)
    eq("unknown handoff leaves the task alone", ben("POST", path+"reassign", {"username":"absent"})[0], 400)
    stale = Screen(ben, kind="task", id=ts[0]["id"])
    eq("hand it to another person", ben("POST", path+"reassign", {"username":"zed"})[0], 200)
    eq("new owner sees the same task", zed("GET", "/suite/api/tasks")[1], ts)
    eq("old owner loses it", ben("GET", "/suite/api/tasks")[1], [])
    check("old screen cannot finish it", stale.send("Approve")[0] >= 400)
    check("old owner cannot return it", ben("POST", path+"return", {})[0] >= 400)
    eq("owner returns to the original group", zed("POST", path+"return", {})[0], 200)
    eq("group sees it again", ben("GET", "/suite/api/tasks")[1], ts)
    t = Screen(ben, kind="task", id=ts[0]["id"]); t.send("Note", "Fine"); c, _ = t.send("Approve", who=ana); check("nor use the approver's screen", c in (400, 403, 404), c)
    eq("second approver joins", adm("POST", f"/suite/api/admin/groups/{groups['EQ Approvers']}/members", {"id": "zed"})[0], 200)
    other = Screen(zed, kind="task", id=ts[0]["id"])
    # Another transaction has allocated a key but its row isn't visible to the approver yet.
    reserved = sql_one("select nextval(pg_get_serial_sequence('appdata.eq_request','id'))")
    results = race(a, b, lambda node: (other if node is a else t).send("Approve", node=node))
    eq("competing task submissions report one conflict", sorted(c for c, _ in results), [200, 409])
    eq("one approver finishes the task", sum(c == 200 and bool(r.get("done")) for c, r in results), 1)
    rows = until(lambda: (lambda l: l if all(x["status"] == "Approved" for x in l) else None)(dev("GET", "/suite/webapi/equipment-requests")[1])); check("both requests end approved", len(rows or []) == 2, dev("GET", "/suite/webapi/equipment-requests"))
    check("text is stored exactly", {r["title"] for r in rows or []} == {"Small <b>one</b>", "Large'; drop table eq_request;--"}, rows)
    eq("the task is gone", ben("GET", "/suite/api/tasks")[1], [])
    eq("approval never rewinds a reserved request ID", sql_one("select pg_sequence_last_value(pg_get_serial_sequence('appdata.eq_request','id')::regclass)"), reserved)
    d = Screen(ana, kind="page", site="equipment", page="dashboard"); check("the dashboard counts them", find(d.ui, lambda v: v.get("totalCount") == 2), d.r)

    # Open on the traced node. Edits reuse the categories cached when the screen first opened.
    eq("open a fresh form on the traced node", ana("POST", "/suite/api/screen", dict(kind="page", site="equipment", page="new"), node=b)[0], 200)
    Client(b).raw("GET", "/suite/api/tasks/private-path?key=private-query")
    collector.verify(until, check, [passwords["ana"], dk, "private-path", "private-query", "drop table eq_request"])
    eq("collector loss does not interrupt requests", ana("GET", "/suite/api/home", node=b)[0], 200)

    section("Designer")
    rule = next(o for o in apps if o["name"] == "EQ_needsApproval")["uuid"]; o = dee("GET", f"/suite/api/studio/objects/{rule}")
    edits = ["ri!cost > 5", "ri!cost > 6"]
    results = race(a, b, lambda node: adm("PUT", f"/suite/api/studio/objects/{rule}", {"version": 1, "change": {"expression": edits[0 if node is a else 1]}}, node=node)[0])
    eq("two saves of one object version produce one conflict", sorted(results), [200, 409])
    v = adm("GET", f"/suite/api/studio/objects/{rule}")[1]["version"]; eq("saving makes a new version", v, 2)
    eq("saving over someone else's change is refused", adm("PUT", f"/suite/api/studio/objects/{rule}", {"version": 1, "change": {"expression": "true"}})[0], 409)
    eq("a broken expression is refused", adm("PUT", f"/suite/api/studio/objects/{rule}", {"version": 2, "change": {"expression": "if(("}})[0], 400)
    for node in (a, b):
        saved = adm("GET", f"/suite/api/studio/objects/{rule}", node=node)[1]
        check("node sees only the winning edit", [e for e in edits if e in json.dumps(saved["data"])] == [e for e, code in zip(edits, results) if code == 200], saved["data"])

    c, r = dee("POST", "/suite/api/studio/objects", {"kind": "application", "name": "Dee's app"}); mine = r.get("uuid"); check("a designer creates an application", c == 200, r)
    c, r = dee("POST", "/suite/api/studio/objects", {"kind": "interface", "name": "DEE_Form", "app": mine}); form = r.get("uuid"); check("and an interface in it", c == 200, r)
    c, r = dee("PUT", f"/suite/api/studio/objects/{form}", {"version": 1, "change": {"expression": 'a!textField(label: "Hi", value: ri!a)'}}); check("and can save it", c == 200, r)
    check("and sees the applications they may edit", {o["name"] for o in dee("GET", "/suite/api/studio/objects")[1] if o["kind"] == "application"} == {"Dee's app", "Equipment Requests"}, dee("GET", "/suite/api/studio/objects")[1])
    c, r = Client(a, "ana", passwords["ana"])("PUT", f"/suite/api/studio/objects/{form}", {"version": 2, "change": {"expression": "1"}}); eq("others can't change it", c, 403)

    section("Designer's editing tools")
    S = "/suite/api/studio/"; ana2 = Client(a, "ana", passwords["ana"])
    def made(**k): c, r = dee("POST", S + "objects", {"app": mine, **k}); assert c == 200, r; return r["uuid"]
    for m, path in (("GET", "names"), ("GET", "deleted"), ("GET", "unreferenced"), ("GET", f"objects/{form}/versions/1"), ("POST", f"objects/{form}/run"), ("POST", f"objects/{form}/duplicate")): eq(f"users can't reach {m} {path.split('/')[-1]}", ana2(m, S + path, {} if m == "POST" else None)[0], 403)
    section("Rule-backed records")
    source = made(kind="rule", name="DEE_Catalog", params=[dict(name=n, type="Variant") for n in ["filters","pagingInfo","identifier","searchText"]],
        expression='''todatasubset(if(a!isNullOrEmpty(ri!filters),
          {a!map(id:1,title:"Lamp"),a!map(id:2,title:"Desk")}, {a!map(id:2,title:"Desk")}),ri!pagingInfo)''')
    catalog = made(kind="recordType", name="DEE Catalog", sourceRule=source)
    page = Screen(dee, kind="recordList", type=catalog)
    check("rule supplies the list and links", page.status == 200 and "Lamp" in page.text() and "Desk" in page.text() and "recordLink" in page.text(), page.r)
    eq("rule supplies a single record", Screen(dee, kind="record", type=catalog, id=2).r.get("title"), "Desk")
    check("wrong key from a rule never opens", Screen(dee, kind="record", type=catalog, id=7).status >= 400)
    for paging, flt in [('2,1', ''), ('1,1', '''filters:a!queryFilter(field:'recordType!DEE Catalog.fields.id',operator:"=",value:2),''')]:
        c,r = dee("POST", S+"test", dict(expression=f"""a!queryRecordType(recordType:'recordType!DEE Catalog',{flt}pagingInfo:a!pagingInfo({paging})).identifiers"""))
        check("source handles paging and filters", c == 200 and r["value"] == [2], r)
    eq("rule source made no table", sql_one("select count(*) from pg_tables where schemaname='appdata' and tablename like '%catalog%'"), "0")

    unknown20 = made(kind="rule",name="DEE_UnknownTotal",params=[dict(name="pagingInfo",type="Variant")],
        expression='a!dataSubset(startIndex:ri!pagingInfo.startIndex,totalCount:-1,data:{a!map(id:8,title:"Last")})')
    made(kind="recordType",name="DEE Uncounted",sourceRule=unknown20)
    def page20(count):
        return dee("POST",S+"test",dict(expression=f"""a!queryRecordType(recordType:'recordType!DEE Uncounted',
            pagingInfo:a!pagingInfo(8,1),fetchTotalCount:{count})"""))
    code, result = page20("false")
    check("uncounted source page retains key",code == 200 and result["value"]["totalCount"] == -1 and result["value"]["identifiers"] == [8],result)
    eq("an explicit count still needs a valid total",page20("true")[0],400)

    section("Merging independent edits")
    joint = S + "objects/" + made(kind="rule", name="DEE_MergeEdits", expression="1 +\n2 +\n3")
    changes = [dict(description="checked"), dict(expression="4 +\n2 +\n3")]
    results = race(a, b, lambda node: (dee if node is a else adm)("PUT", joint, dict(version=1, change=changes[0 if node is a else 1]), node=node)[0])
    eq("two editors can save independent changes", results, [200, 200])
    c, r = dee("PUT", joint, dict(version=1, change=dict(expression="1 +\n2 +\n5")))
    eq("changes to the same expression conflict, even on separate lines", c, 409)
    eq("overlapping lines conflict", adm("PUT", joint, dict(version=1, change=dict(expression="9 +\n2 +\n3")))[0], 409)
    eq("no base means no merge", adm("PUT", joint, dict(version=99, change=dict(name="bad")))[0], 409)
    current = dee("GET", joint, node=b)[1]
    eq("both edits survive reload and conflicts", (current["description"],current["data"]["definition"],current["version"]), ("checked","4 +\n2 +\n3",3))
    eq("version history keeps the old expression", dee("GET", joint+"/versions/1")[1]["data"]["definition"], "1 +\n2 +\n3")

    section("Imported record rules")
    secured = made(kind="recordType", name="DEE Loans", table="b9_loan", fields=[
        dict(name="id", type="Integer", key=True), dict(name="owner", type="User")])
    path = S+"objects/"+secured
    definition = adm("GET", path)[1]
    key, owner = [f["uuid"] for f in definition["data"]["fields"]]
    xml = adm.raw("GET", path+"/xml")[1].decode().replace('name="record_type_viewer"', 'name="record_type_viewer" allowForAll="true"')
    def grant(membership, data):
        return f'<a:recordRowLevelSecurityCfg><membershipFilter>{json.dumps(membership)}</membershipFilter><dataFilter>{json.dumps(data).replace("<","&lt;")}</dataFilter><isActive>true</isActive></a:recordRowLevelSecurityCfg>'
    own_rule = grant(dict(type="FIELDS",config=dict(fields=[dict(type="USER",uuid=owner)])), dict(type="ALLOW_ALL",config={"#v":[],"#t":"Variant?list"}))
    low_rule = grant(dict(type="GROUPS",config=dict(uuids=[groups["EQ Approvers"]])), dict(type="ALLOW_WHEN",config=dict(target=key,operator="<",value=dict(type="LITERAL",value={"#v":3,"#t":"int"}))))
    def import_rules(body):
        package = io.BytesIO()
        with zipfile.ZipFile(package,"w") as z:
            z.writestr("recordType/"+secured+".xml",xml.replace("</recordType>",body+"</recordType>"))
        c,r = dev.form(DEP+"/deployments",meta,[("p.zip",package.getvalue())])
        assert c == 200,r
        eq("import native rules",wait_for(dev,"deployments",r["uuid"])["status"],"COMPLETED")
    import_rules(own_rule + low_rule)
    assert sql("insert into appdata.b9_loan values(1,'ana'),(2,'zed'),(3,'ben'),(4,'zed')")
    def loans(who): return [i for i in range(1,5) if Screen(who,kind="record",type=secured,id=i).status == 200]
    eq("owner sees own records", loans(ana), [1])
    eq("group condition adds to personal access", loans(ben), [1,2,3])
    eq("administrators retain access", loans(adm), [1,2,3,4])
    check("Designer reads imported filters", "loggedInUser" in str(adm("GET",path)[1]["data"]["rowSecurity"]))
    import_rules(own_rule + low_rule.replace("ALLOW_WHEN","UNKNOWN"))
    eq("a partly unknown policy stays closed", loans(ana), [])
    import_rules(own_rule + low_rule)
    eq("known policy restored", loans(ana), [1])

    brand = S + "objects/" + made(kind="site", name="DEE Welcome", url="dee-welcome")
    fields = {"isStaticDisplayName":"false", "displayName":'loggedInUser() & rand()', "accentColorExpr":'if(loggedInUser() = "dee", "#112233", "#abcdef")'}
    assert dee("PUT", brand, {"version":1, "change":{"fields":fields}})[0] == 200
    for viewer, name, accent in [(dee, "dee", "#112233"), (adm, "admin", "#abcdef")]:
        card = next(s for s in viewer("GET", "/suite/api/home")[1]["sites"] if s["url"] == "dee-welcome")
        opened = viewer("GET", "/suite/api/site/dee-welcome")[1]
        check("Home and site share a cached name for " + name, card["name"].startswith(name) and opened["name"] == card["name"], card)
        eq("the viewer gets their own colour", (card["accent"], opened["style"]["accentColor"]), (accent, accent))
    assert dee("PUT", brand, {"version":2, "change":{"fields":{"displayName":'error("Broken greeting")'}}}, node=b)[0] == 200
    eq("another node's edit replaces the cached name", dee("GET", "/suite/api/site/dee-welcome")[1]["name"], "DEE Welcome")
    check("Designer explains the name failure", "Broken greeting" in str(dee("GET", brand)[1]["brandingErrors"]))
    r1 = made(kind="rule", name="DEE_Twice"); c, r = dee("PUT", S + "objects/" + r1, {"version": 1, "change": {"expression": "ri!n * 2", "params": [{"name": "n", "type": "xsd:int"}]}}); check("a rule with an input is saved", c == 200, r)
    c, r = dee("POST", f"{S}objects/{r1}/run", {"inputs": {"n": {"expr": "21", "type": "xsd:int"}}}); check("it runs", c == 200 and r["value"] == 42, r)
    c, r = dee("POST", f"{S}objects/{r1}/run", {"inputs": {"n": {"expr": "21", "type": "xsd:int"}}, "change": {"expression": "ri!n * 3"}}); check("unsaved changes run", c == 200 and r["value"] == 63, r); eq("and aren't saved", dee("GET", S + "objects/" + r1)[1]["version"], 2)
    section("AI skills")
    eq("Designer sees the AI service, without its key", dee("GET", S + "ai", node=b)[1], {"enabled": True, "provider": "openai", "model": "test-model", "valid": None, "pictureMiB": 5, "pictureDisabled": None})
    eq("AI is off where it isn't set up", dee("GET", S + "ai")[1], {"enabled": False})
    skill = made(kind="integration", type="ai", name="DEE_Classify")
    c, r = dee("PUT", S + "objects/" + skill, {"version": 1, "change": {"params": [{"name": "notes", "type": "xsd:string"}]},
                                               "config": {"instructions": "Sort inspection notes.", "prompt": {"$expr": '"Notes: " & ri!notes'}, "maxTokens": 200,
                                                          "fields": [{"name": "category", "value": "Roof, Fire or Lift"}, {"name": "summary", "value": "One line"}]}})
    check("an AI skill is saved", c == 200, r)
    c, r = dee("PUT", S + "objects/" + skill, {"version": 2, "config": {"type": "system.http"}})
    check("its type can't be changed back", c != 200, r)
    o = dee("GET", S + "objects/" + skill)[1]["data"]
    eq("it is an integration that asks the AI service and changes data", (o["type"], o["write"], o["config"]["maxTokens"]), ("papillon.ai", True, 200))
    run_skill = lambda node=b: dee("POST", f"{S}objects/{skill}/run", {"inputs": {"notes": {"expr": '"loose tiles"', "type": "xsd:string"}}}, node=node)
    c, r = run_skill(); v = r.get("value", {})
    check("Designer's test asks the service", c == 200 and v.get("success") is True, r)
    eq("the answer comes back as declared fields only, as text", v["result"]["data"], {"category": "Roof", "summary": "about loose tiles"})
    check("result.text leaves out what wasn't declared", "ignored" not in v["result"]["text"] and "Roof" in v["result"]["text"], v["result"]["text"])
    eq("with the model and token counts", (v["result"]["model"], v["result"]["inputTokens"], v["result"]["outputTokens"]), ("test-model", 40, 9))
    sent = AI_SEEN[-1]
    check("the instructions and fields go as the system message", sent["messages"][0]["role"] == "system" and "Sort inspection notes." in sent["messages"][0]["content"] and "category: Roof, Fire or Lift" in sent["messages"][0]["content"], sent)
    eq("the prompt is built from the inputs", sent["messages"][-1], {"role": "user", "content": "Notes: loose tiles"})
    eq("the skill's token limit is sent", sent["max_tokens"], 200)
    c, r = run_skill(a)
    check("on a node without AI the call fails cleanly", c == 200 and r["value"]["success"] is False and "turned off" in str(r["value"]["error"]), r)
    caller = made(kind="rule", name="DEE_AskOnRender"); dee("PUT", S + "objects/" + caller, {"version": 1, "change": {"expression": 'rule!DEE_Classify(notes: "x")'}})
    c, r = dee("POST", f"{S}objects/{caller}/run", {"inputs": {}}, node=b)
    check("an AI skill never runs just because something is shown", "only runs when something is saved" in json.dumps(r), r)
    direct = Screen(dee,kind="preview",expression="""a!localVariables(local!answer,{
        a!buttonWidget(label:"Classify",saveInto:a!save(local!answer,rule!DEE_Classify(notes:"loose tiles"))),
        a!textField(label:"Reply",value:local!answer.result.data.category)})""")
    c,r = direct.send("Classify",node=b)
    check("a skill used as a save value runs on the receiving node",c==200 and "Roof" in direct.text(),r)
    run_skill(); c, r = run_skill(); v = r.get("value", {})
    check("calls per person per hour are limited", v.get("success") is False and "ai.calls-per-user-hour" in str(v.get("error")), r)
    rows = sql_one("select string_agg(username||'|'||target||'|'||detail, chr(10) order by id) from pp_audit where action='ai skill'")
    # Documents go with the prompt, if the person may open them
    notes, pic, pdf = adm.upload("site notes.txt", b"Gutter leaks at the east wall"), adm.upload("roof.png", b"\x89PNG\r\n\x1a\nfake"), adm.upload("report.pdf", b"%PDF-1.4 fake")
    theirs = ben.upload("private.txt", b"not for others")
    ask_docs = lambda docs, who=adm: who("POST", f"{S}objects/{skill}/run", {"config": {"documents": {"$expr": docs}}, "inputs": {"notes": {"expr": '"see attached"', "type": "xsd:string"}}}, node=b)
    c, r = ask_docs(f'{{"{notes}", "{pic}"}}')
    check("an AI skill reads documents", c == 200 and r["value"]["success"] is True, r)
    parts = AI_SEEN[-1]["messages"][-1]["content"]
    eq("text and pictures go with the prompt", [p["type"] for p in parts], ["text", "image_url", "text"])
    check("with the document's name and text", parts[0]["text"] == "Document: site notes\n\nGutter leaks at the east wall", parts[0])
    check("pictures as data", parts[1]["image_url"]["url"].startswith("data:image/png;base64,"), parts[1])
    sql_one("with d as (delete from pp_audit where username='admin' and action='ai skill' returning 1) select count(*) from d")
    c, r = ask_docs(f'{{"{notes}", "{notes}", "{notes}"}}')
    eq("a document named twice is sent once", len(AI_SEEN[-1]["messages"][-1]["content"]), 2)
    seen = len(AI_SEEN); c, r = ask_docs("{" + ", ".join(f'"doc{i}"' for i in range(21)) + "}")
    check("more than 20 documents are refused before anything is sent", r["value"]["success"] is False and "20" in r["value"]["error"]["message"] and len(AI_SEEN) == seen, r)
    c, r = ask_docs(f'"{theirs}"', dee)
    check("documents the person can't open are refused", r["value"]["success"] is False and "can't open document" in str(r["value"]["error"]), r)
    c, r = ask_docs(f'"{pdf}"')
    check("a service without PDF support says so", r["value"]["success"] is False and "PDF" in str(r["value"]["error"]), r)
    # Designer drafts expressions with AI; the designer decides what to keep
    sql_one("with d as (delete from pp_audit where username='dee' and action='ai skill' returning 1) select count(*) from d")
    c, r = dee("POST", f"{S}ai/draft", {"prompt": "a field for the name", "current": "", "kind": "interface"}, node=b)
    eq("expression draft keeps its own cap", AI_SEEN[-1]["max_tokens"],4096)
    check("Designer drafts an expression", c == 200 and r["expression"] == 'a!textField(\n  label: "Name"\n)' and r["error"] is None, r)
    system = AI_SEEN[-1]["messages"][0]["content"]
    check("the draft knows the objects the designer can see", "rule!DEE_Twice" in system, system[-300:])
    c, r = dee("POST", f"{S}ai/draft", {"prompt": "x", "current": "1+1"}, node=a)
    eq("no drafts while AI is off", c, 409)
    c, r = ana("POST", f"{S}ai/draft", {"prompt": "x"}, node=b)
    check("only designers draft", c in (403, 404), (c, r))
    c, r = dee("POST", f"{S}ai/draft", {"prompt": " "}, node=b)
    eq("an empty description is refused", c, 400)
    c, r = dee("POST", f"{S}ai/draft", {"mode": "explain", "current": "a!forEach(ri!items, fv!item.name)"}, node=b)
    check("Designer explains an expression", c == 200 and r["explanation"].startswith("Plain answer to: The expression:\na!forEach") and "You explain" in AI_SEEN[-1]["messages"][0]["content"], r)
    eq("nothing to explain", dee("POST", f"{S}ai/draft", {"mode": "explain", "current": " "}, node=b)[0], 400)
    import base64 as b64mod
    form_png = b64mod.b64encode(b"\x89PNG\r\n\x1a\nform").decode()
    c, r = dee("POST", f"{S}ai/draft", {"prompt": "build this form", "kind": "interface", "document": {"name": "intake.png", "data": form_png}}, node=b)
    parts = AI_SEEN[-1]["messages"][-1]["content"]
    check("a draft can start from a picture of a form", c == 200 and r["error"] is None and parts[0]["type"] == "image_url" and "form or screen to build from" in parts[-1]["text"], (c, r))
    eq("only pictures and documents", dee("POST", f"{S}ai/draft", {"prompt": "x", "document": {"name": "run.exe", "data": form_png}}, node=b)[0], 400)
    check("each call is in the audit log with its tokens, not its prompt", "dee|DEE_Classify|openai test-model: 40 tokens in, 9 out" in rows and "loose tiles" not in rows, rows)

    c, r = dee("POST", S + "parse", {"expressions": ["1 + 1", "if((", "rule!DEE_Twice(1)"]}); check("mistakes are found", c == 200 and r[0] is None and r[1]["message"] and r[2] is None, r)
    eq("test cases are kept", (dee("PUT", f"{S}objects/{r1}/tests", {"cases": [{"name": "x"}]})[0], dee("GET", f"{S}objects/{r1}/tests", node=b)[1]), (200, {"cases": [{"name": "x"}]}))
    dee("PUT", f"{S}objects/{r1}/tests", {"cases": [
        {"name": "doubles", "inputs": {"n": {"expr": "21"}}, "assert": {"kind": "output", "value": "42"}},
        {"name": "check", "inputs": {"n": {"expr": "2"}}, "assert": {"kind": "expression", "value": "test!output = ri!n * 2"}},
        {"name": "wrong", "inputs": {"n": {"expr": "1"}}, "assert": {"kind": "output", "value": "3"}},
        {"name": "runs", "inputs": {"n": {"expr": "5"}}, "assert": {"kind": "runs"}}]})
    c, r = dee("POST", f"{S}apps/{mine}/tests", {}, node=b)
    mine_rule = next((x for x in r.get("rules", []) if x["uuid"] == r1), {"cases": []}) if c == 200 else {"cases": []}
    eq("a pipeline runs an application's test cases on the server", (c, [x["status"] for x in mine_rule["cases"]], r.get("ok")), (200, ["pass", "pass", "fail", "pass"], False))
    check("a failure says why", "Expected 3" in mine_rule["cases"][2]["message"], mine_rule)
    import xml.etree.ElementTree as ET
    cases = [{"name": 'wrong <&"π', "inputs": {"n": {"expr": "1"}}, "assert": {"kind": "output", "value": "3"}},
             {"name": "broken", "inputs": {"n": {"expr": "if(("}}},
             {"name": "ok", "inputs": {"n": {"expr": "1"}}}]
    dee("PUT", f"{S}objects/{r1}/tests", {"cases": cases})
    c, data, headers = dee.raw("POST", f"{S}apps/{mine}/tests?format=junit", {}, node=b)
    eq("JUnit is XML", (c, headers.get_content_type()), (200, "application/xml"))
    suite = ET.fromstring(data)
    eq("JUnit counts failures separately from errors", [suite.get(k) for k in ("tests","failures","errors")], ["3","1","1"])
    eq("JUnit preserves names and diagnostics", (suite[0].get("name"), suite[0].findtext("failure"), suite[1].find("error") is not None), (cases[0]["name"], "Expected 3, got 2", True))
    report = TMP / "suite.xml"
    def pipeline(*args, token=dk): return a.cli("test", mine, *args, PAPILLON_URL=b.url, PAPILLON_API_KEY=token)
    result = pipeline("--junit", report)
    check("failed pipeline still writes the same JUnit", result.returncode != 0 and report.read_bytes() == data, result.stderr)
    check("bad pipeline key fails", pipeline(token="wrong").returncode != 0)
    dee("PUT", f"{S}objects/{r1}/tests", {"cases": cases[2:]})
    result = pipeline()
    check("passing pipeline prints JSON", result.returncode == 0 and json.loads(result.stdout)["ok"], result.stderr)
    check("unwritable report fails the pipeline", pipeline("--junit", TMP).returncode != 0)
    dee("PUT", f"{S}objects/{r1}/tests", {"cases": [{"name": "x"}]})
    check("an old version can be read", "ri!n" not in json.dumps(dee("GET", f"{S}objects/{r1}/versions/1")[1]["data"])); eq("a missing version is refused", dee("GET", f"{S}objects/{r1}/versions/99")[0] >= 400, True)
    c, r = dee("POST", f"{S}objects/{r1}/duplicate", {"name": "DEE_Copy", "app": mine}); dup = r.get("uuid"); check("a rule is duplicated", c == 200 and dup != r1 and "ri!n * 2" in json.dumps(dee("GET", S + "objects/" + dup)[1]["data"]), r)
    check("unused objects are listed", r1 in dee("GET", S + "unreferenced")[1]); dee("PUT", S + "objects/" + dup, {"version": 1, "change": {"expression": "rule!DEE_Twice(n: ri!n)"}}); check("and leave the list once used", r1 not in dee("GET", S + "unreferenced")[1])
    dee("DELETE", S + "objects/" + dup); check("a deleted object can be found", dup in [o["uuid"] for o in dee("GET", S + "deleted")[1]]); eq("and brought back", (dee("POST", S + "deleted/" + dup, {"app": mine})[0], dee("GET", S + "objects/" + dup, node=b)[0]), (200, 200))
    theirs = made(kind="rulesFolder", name="Dee's other rules"); o = dee("GET", S + "objects/" + r1)[1]; eq("a rule can only move to a folder", dee("PUT", S + "objects/" + r1, {"version": o["version"], "change": {"fields": {"parentUuid": form}}})[0], 400)
    private = adm("POST", S + "objects", {"kind": "rulesFolder", "name": "Admin only", "app": app})[1]["uuid"]; c, r = dee("PUT", S + "objects/" + r1, {"version": o["version"], "change": {"fields": {"parentUuid": private}}}); check("and not to a folder they can't edit", c in (403, 404), (c, r))
    eq("but to one they can", dee("PUT", S + "objects/" + r1, {"version": o["version"], "change": {"fields": {"parentUuid": theirs}}})[0], 200)
    eq("admin adds a private member", adm("POST", f"{S}apps/{mine}/members", {"uuid": private})[0], 200)
    pack = dee("POST", S + "packages", {"app": mine, "name": "Shared", "uuids": [mine]})[1]["id"]
    for path in ("export/" + mine, "export?ids=" + mine, f"packages/{pack}/export"):
        c, data, _ = dee.raw("GET", S + path)
        xml = objects(zipfile.ZipFile(io.BytesIO(data))) if c == 200 else {}
        check(f"{path} filters members and manifest", any(form in n for n in xml) and not any(private in n or private.encode() in x for n, x in xml.items()))
    shared = S + "objects/" + made(kind="rule", name="DEE_Shared")
    editor = {"administrators": {"users": ["admin"]}, "authors": {"users": ["dee"]}}
    eq("admin changes security", adm("PUT", shared, {"version": 1, "roles": editor})[0], 200)
    eq("editor cannot restore old grants", dee("POST", shared + "/restore", {"version": 1})[0], 403)
    cs = made(kind="connectedSystem", name="DEE Server", baseUrl="https://one.example/v1"); c, r = dee("PUT", S + "objects/" + cs, {"version": 1, "config": {"authType": "None"}, "secrets": {"apiKeyName": "X-Key", "apiKeyValue": "s3cret-value"}}); check("a connected system takes a key", c == 200, r)
    seen = lambda: dee("GET", S + "objects/" + cs)[1]; check("the key is never sent back", seen()["environment"]["apiKeyValue"] == {"set": True} and "s3cret-value" not in json.dumps(seen()) + json.dumps(dee("GET", f"{S}objects/{cs}/xml")[1]) and b"s3cret-value" not in dee.raw("GET", S + "export/" + cs)[1], seen())
    c, r = dee("PUT", S + "objects/" + cs, {"version": 2, "config": {"baseUrl": "https://two.example/v1"}}); check("a new address forgets the key", c == 200 and "apiKeyValue" not in (seen().get("environment") or {}), (r, seen()))
    eq("set a key for the new host", dee("PUT", S + "objects/" + cs, {"version": 3, "secrets": {"apiKeyValue": "test-value"}})[0], 200)
    eq("restore old host", dee("POST", f"{S}objects/{cs}/restore", {"version": 1})[0], 200)
    check("restore forgets the other host's key", "apiKeyValue" not in (seen().get("environment") or {}))
    site = next(o["uuid"] for o in apps if o["kind"] == "site"); c, r = ana2("GET", "/suite/api/site/equipment"); check("a site tells people its pages and colours, and nothing else", c == 200 and r["pages"] and set(r) <= {"name", "showName", "pages", "logo", "favicon", "tasks", "style"} and not any(set(p) - {"name", "url", "icon", "width", "children"} for p in r["pages"]) and "roles" not in json.dumps(r), r)
    movable = S + "objects/" + made(kind="rule", name="DEE_Movable")
    eq("grant edit without admin", adm("PUT", movable, {"version": 1, "roles": editor})[0], 200)
    eq("editor cannot move into own folder", dee("PUT", movable, {"version": 2, "change": {"fields": {"parentUuid": theirs}}})[0], 403)
    pm = next(o["uuid"] for o in apps if o["kind"] == "processModel"); c, r = dee("POST", f"{S}objects/{pm}/start", {"inputs": {k: {"expr": v, "type": "Any Type"} for k, v in {"title": '"Debug"', "cost": "1", "quantity": "1", "categoryId": "1"}.items()}}); check("a process is started to test it", c == 200, r)
    if c == 200: check("its starter can watch it", until(lambda: dee("GET", f"{S}process/{r['id']}")[1].get("status") == "completed") or dee("GET", f"{S}process/{r['id']}")); eq("users can't", ana2("GET", f"{S}process/{r['id']}")[0], 403)

    section("Designer's workspace")
    for m, path in (("POST", "apps"), ("GET", f"apps/{app}/explore"), ("GET", "monitor"), ("GET", "health"), ("GET", "packages"), ("GET", "tags"), ("GET", "export?ids=" + form), ("POST", "documents")): eq(f"users can't reach {m} {path.split('?')[0].split('/')[-1]}", ana2(m, S + path, {} if m == "POST" else None)[0], 403)
    c, r = adm("POST", S + "apps", {"name": "Workspace", "prefix": "WS", "description": "", "generate": True}); check("a new application gets groups and folders", c == 200 and sorted(x["kind"] for x in r["made"]) == ["communityKnowledgeCenter", "folder", "folder", "group", "group", "processModelFolder", "rulesFolder"], r); ws = r["uuid"]; kit = {"WS " + x["name"]: x["uuid"] for x in r["made"]}
    eq("a prefix that is too long is refused", adm("POST", S + "apps", {"name": "Long", "prefix": "ABCDEFGHIJK", "description": "", "generate": False})[0], 400)
    c, r = adm("GET", f"{S}apps/{ws}/settings"); check("and remembers its groups", c == 200 and r["usersGroup"] == kit["WS Users"] and r["adminsGroup"] == kit["WS Administrators"], r)
    naming = lambda uid: [x["text"] for x in adm("GET", f"{S}health?object={uid}")[1]["findings"] if x["group"] == "Naming"]
    nk = {n: adm("POST", S + "objects", {"kind": k, "name": n, "app": ws, "type": "Text", "value": ["x"]})[1].get("uuid") for k, n in (("constant", "WS_Max_Rows"), ("constant", "WS_LIMIT"), ("rule", "GetThings"), ("rule", "WS_GetThings"))}
    check("guidance suggests the application prefix", any("WS_GetThings" in t for t in naming(nk["GetThings"])), naming(nk["GetThings"]))
    eq("and stays quiet when the name has it", (naming(nk["WS_GetThings"]), naming(nk["WS_LIMIT"])), ([], []))
    check("and suggests capitals for constants", any("WS_MAX_ROWS" in t for t in naming(nk["WS_Max_Rows"])), naming(nk["WS_Max_Rows"]))
    c, r = adm("POST", S + "objects", {"kind": "site", "name": "WS Site", "url": "ws", "app": ws}); wsite = r["uuid"]; o = adm("GET", f"{S}objects/{wsite}")[1]; check("new objects take the application's groups", kit["WS Administrators"] in json.dumps(o["data"]["roles"]) and kit["WS Users"] in json.dumps(o["data"]["roles"]), o["data"]["roles"])
    eq("a link that isn't a web address is refused", adm("PUT", f"{S}apps/{ws}/settings", {"docs": [{"name": "x", "url": "javascript:alert(1)"}]})[0], 400)
    c, r = adm("POST", S + "objects", {"kind": "translationSet", "name": "WS_Messages"})
    check("create a translation set", c == 200, r)
    messages = r["uuid"]
    data = {"defaultLocale": "en_US", "locales": ["en_US", "fr_CA"], "strings": [
        {"key": "welcome", "values": {"en_US": "Welcome", "fr_CA": "Bienvenue"}},
        {"key": "bye", "values": {"en_US": "Goodbye"}}]}
    eq("edit a translation set", adm("PUT", S + "objects/" + messages, {"version": 1, "translations": data})[0], 200)
    c, r = adm("POST", S + "objects", {"kind": "rule", "name": "WS_Greeting", "expression": '{translation!WS_Messages.welcome, a!translationText(translationSet: "WS_Messages", key: "bye")}'})
    check("save translation references", c == 200, r)
    run_greeting = S + "objects/" + r["uuid"] + "/run"
    for locale, greeting in [("fr-CA", "Bienvenue"), ("de", "Welcome"), ("", "Welcome")]:
        eq("set preferred locale", adm("POST", "/suite/api/locale", {"locale": locale})[0], 200)
        eq("localized text with fallback", adm("POST", run_greeting, {"inputs": {}}, node=b)[1]["value"], [greeting, "Goodbye"])
    c, package, _ = adm.raw("GET", S + "export/" + messages)
    files = objects(zipfile.ZipFile(io.BytesIO(package)))
    check("export separate strings", len([p for p in files if p.startswith("translationString/")]) == 2, list(files))
    c, job = pr.form(f"{DEP}/deployments", {"name": "Translations", "packageFileName": "t.zip"}, [("t.zip", package)])
    check("import translations", c == 200 and wait_for(pr, "deployments", job["uuid"])["status"] == "COMPLETED", job)
    imported = pr("GET", S + "objects/" + messages)[1]["data"]["strings"]
    eq("import retains both locales", {r["key"]: r["values"] for r in imported}, {r["key"]: r["values"] for r in data["strings"]})
    c, r = adm("POST", S + "objects", {"kind": "report", "name": "WS Weekly", "app": ws}); check("a report is made", c == 200, r); rep = r.get("uuid")
    o = adm("GET", f"{S}objects/{rep}")[1]; stub = o["data"]["urlStub"]
    c, r = adm("PUT", f"{S}objects/{rep}", {"version": o["version"], "change": {"expression": 'a!richTextDisplayField(value: "Weekly totals")'}}); check("and edited", c == 200, r)
    check("it's on Home for people who can see it", any(x["url"] == stub for x in adm("GET", "/suite/api/home")[1]["reports"]))
    c, r = adm("POST", "/suite/api/screen", {"kind": "report", "report": stub}); check("and opens at its own address", c == 200 and r["title"] == "WS Weekly" and "Weekly totals" in json.dumps(r["ui"]), r)
    check("but not for others", not any(x["url"] == stub for x in ana2("GET", "/suite/api/home")[1]["reports"]) and ana2("POST", "/suite/api/screen", {"kind": "report", "report": stub})[0] != 200)
    check("its export is an Appian report", "<tempoReportHaul" in adm.raw("GET", f"{S}objects/{rep}/xml")[1].decode())
    for m, path, body in (("GET", f"apps/{ws}/explore", None), ("GET", f"apps/{ws}/security", None), ("GET", f"apps/{ws}/missing", None), ("PUT", f"apps/{ws}/settings", {"docs": []}), ("GET", f"monitor?app={ws}", None), ("GET", f"health?object={wsite}", None), ("GET", f"export?ids={form},{wsite}", None), ("POST", "packages", {"app": ws, "name": "Mine"})): check(f"other designers can't reach {path.split('?')[0].split('/')[-1]}", dee(m, S + path, body)[0] in (403, 404), dee(m, S + path, body))
    # Two parts: how browsers send a file
    dt = adm("POST", S + "objects", {"kind": "datatype", "name": "WS_Shared", "app": ws, "fields": [{"name": "id", "type": "Integer", "key": True}]})[1]["uuid"]
    eq("shared type is readable", dee("GET", S + "objects/" + dt)[1]["level"], "viewer")
    eq("membership requires edit already", dee("POST", f"{S}apps/{mine}/members", {"uuid": dt})[0], 403)
    def send(who, file, **f): b = "wsboundary"; return who("POST", S + "documents", "".join(f'--{b}\r\nContent-Disposition: form-data; name="{k}"\r\n\r\n{v}\r\n' for k, v in f.items()).encode() + f'--{b}\r\nContent-Disposition: form-data; name="file"; filename="{file}"\r\n\r\n'.encode() + b"\x89PNG data\r\n" + f"--{b}--\r\n".encode(), content_type=f"multipart/form-data; boundary={b}")
    c, r = send(adm, "logo.png", name="WS Logo", app=ws, parent=kit["WS Artifacts"]); check("a document is uploaded", c == 200, r); logo = r.get("uuid"); check("and opens", adm.raw("GET", "/suite/api/documents/" + logo)[1] == b"\x89PNG data"); check("but not for people without access", ana2("GET", "/suite/api/documents/" + logo)[0] in (403, 404))
    check("and not into a folder someone can't edit", send(dee, "x.png", name="X", app=mine, parent=kit["WS Artifacts"])[0] in (403, 404)); eq("nor with a strange extension", send(adm, "x.p g", name="X", app=ws, parent=kit["WS Artifacts"])[0], 400)
    css = "/suite/api/admin/css-profiles"
    profiles = {"revision": 0, "default": "Standard", "profiles": [
        {"name": "Standard", "font": "serif"}, {"name": "Public & Co", "labelColor": "#012345"}]}
    route_permissions(adm, dee, ana, Client(a), app)
    process_priority(adm, app)
    exercise_large_screens(adm)
    eq("only administrators manage CSS profiles", dee("PUT", css, profiles)[0], 403)
    eq("save CSS profiles", adm("PUT", css, profiles)[0], 200)
    eq("stale profiles refused", adm("PUT", css, profiles)[0], 409)
    for bad in [{"font": "url(https://example.org)"}, {"headingColor": "red"}, {"cssText": "p {}"}]:
        change = dict(profiles, revision=1, profiles=[dict(name="Standard", **bad)])
        eq("only supported CSS properties and values", adm("PUT", css, change)[0], 400)
    eq("other node keeps both profiles", adm("GET", S + "css-profiles", node=b)[1], dict(profiles, revision=1))
    eq("unassigned site inherits default", adm("GET", "/suite/api/site/ws")[1]["style"]["cssProfile"], {"font": "serif"})
    pg = lambda u, **k: {"name": u.title(), "url": u, "target": form, "targetType": "interface", "visible": "true()", "icon": "f015", "width": "WIDE", **k}
    c, r = adm("PUT", f"{S}objects/{wsite}", {"version": o["version"], "lists": {"pages": [pg("one"), {"name": "More", "url": "more", "group": True, "visible": "true()", "icon": "f07b", "children": [pg("two"), pg("three", visible="false()")]}], "logo": logo, "favicon": logo}, "change": {"fields": {"navigationBarStyle": "STYLE2", "primaryNavLayoutType": "SIDEBAR", "tasksInSitesVisibility": "EVERYONE", "cssProfile": "Public & Co"}}}); check("a site takes a page group, a logo and a style", c == 200, r)
    c, r = adm("GET", "/suite/api/site/ws"); check("people get them, without hidden pages", c == 200 and [p["name"] for p in r["pages"]] == ["One", "More"] and [p["name"] for p in r["pages"][1]["children"]] == ["Two"] and r["logo"] == logo and r["favicon"] == logo and r["style"]["layout"] == "SIDEBAR" and r["style"]["nav"] == "STYLE2" and isinstance(r["tasks"], int), r)
    eq("assigned profile overrides default", r["style"]["cssProfile"], {"labelColor": "#012345"})
    check("site XML carries only the name", "<cssProfile>Public &amp; Co</cssProfile>" in adm.raw("GET", f"{S}objects/{wsite}/xml")[1].decode())
    c, r = adm("POST", S + "objects", {"kind": "interface", "name": "WS_Hello", "params": [{"name": "who", "type": "Text"}, {"name": "n", "type": "Integer"}, {"name": "on", "type": "Boolean"}, {"name": "day", "type": "Date"}, {"name":"instant","type":"DateTime"}, {"name":"clock","type":"Time"}],
        "expression": 'a!textField(label: "Got", readOnly: true, value: if(isnull(ri!instant),joinarray({ri!who, ri!n + 1, if(ri!on, "yes", "no"), text(ri!day, "yyyy-mm-dd")}, "|"),hour(ri!instant) & "/" & minute(ri!clock)))'}); hello = r["uuid"]
    c, r = adm("POST", S + "objects", {"kind": "site", "name": "WS Hello", "url": "ws-hello"}); hs = r["uuid"]; o2 = adm("GET", f"{S}objects/{hs}")[1]
    adm("PUT", f"{S}objects/{hs}", {"version": o2["version"], "lists": {"pages": [{**pg("hi"), "target": hello}]}})
    got = lambda params: find(adm("POST", "/suite/api/screen", {"kind": "page", "site": "ws-hello", "page": "hi", "params": params})[1]["ui"], labelled("Got"))["value"]
    link_value = lambda expr: adm("POST", S+"test", {"expression":expr})[1].get("value")
    page_ref = "'site!WS Hello.pages.hi'"
    url = link_value(f'a!urlForSite(urlParameters: a!map(who: "R&D +", on: true(), day: date(2026,12,16)), sitePage: {page_ref})')
    from urllib.parse import urlsplit, parse_qsl
    eq("site links escape typed inputs", urlsplit(url).path, "/suite/sites/ws-hello/page/hi")
    eq("generated inputs reach the page", got(dict(parse_qsl(urlsplit(url).query))), "R&D +||yes|2026-12-16")
    timed = link_value(f'a!urlForSite({page_ref},a!map(instant:datetime(2026,12,16,14,3,0),clock:time(9,37,0)))')
    eq("site link carries date-time and time",got(dict(parse_qsl(urlsplit(timed).query))),"14/37")
    linked = Screen(adm, kind="preview", expression=f"""a!linkField(links: {{
        a!pageLink(label: "Open", page: {page_ref}, urlParameters: a!map(who: "Ann", n: 4)),
        a!pageLink(label: "Gone", page: 'site!WS Hello.pages.nowhere')}})""").ui["links"]
    eq("a page link leads to its page with the inputs", linked[0]["href"], "/suite/sites/ws-hello/page/hi?who=Ann&n=4")
    eq("and to nothing when the page isn't there", linked[1]["href"], None)
    record_ref = "'recordType!EQ Request'"
    list_url = link_value(f'a!urlForRecord({record_ref}, "TEMPO")')[0]
    eq("record list opens", Screen(adm, kind="recordList", type=list_url.split("/")[-1]).status, 200)
    eq("site record links preserve identifiers and view", link_value(f'a!urlForRecord({record_ref}, {page_ref}, {{1, "A/B"}}, "detail")'),
       ["/suite/sites/ws-hello/page/hi/record/"+list_url.split("/")[-1]+"/"+i+"/detail" for i in ["1","A%2FB"]])
    eq("a page's inputs come from its address, by type", got({"who": 'Ann "A"', "N": "41", "on": "true", "day": "2026-12-16", "other": "x"}), 'Ann "A"|42|yes|2026-12-16')
    eq("values that don't fit their input are left out, and can't add code", got({"who": '") & loggedInUser() & ("', "n": "1); error(\"x", "on": "maybe", "day": "16/12/2026"}), '") & loggedInUser() & ("||no|')
    c, r = adm("POST", S + "packages", {"app": ws, "name": "Change 1", "ticket": "https://tickets.example/1", "uuids": [wsite]}); check("a package is created", c == 200, r); pk = r.get("id"); eq("a second with its name is refused", adm("POST", S + "packages", {"app": ws, "name": "change 1"})[0], 400); eq("and so is a ticket that isn't a web address", adm("PUT", f"{S}packages/{pk}", {"ticket": "javascript:1"})[0], 400)
    c, r = adm("GET", f"{S}packages/{pk}/missing"); check("it lists what the site needs", c == 200 and form in [x["uuid"] for x in r] and logo in [x["uuid"] for x in r], r); eq("which can be added", adm("POST", f"{S}packages/{pk}/objects", {"uuids": [logo]})[0], 200)
    for m, path in (("GET", "missing"), ("GET", "export"), ("POST", "objects")): check(f"other designers can't reach a package's {path}", dee(m, f"{S}packages/{pk}/{path}", {"uuids": [form]} if m == "POST" else None)[0] in (403, 404))
    logo_url = "/suite/api/documents/"+logo
    old_zip = adm.raw("GET", S+"export/"+logo)[1]
    eq("another designer cannot change this file", version(dee, logo_url, "x.png", b"no")[0], 403)
    eq("replace the file in Designer", version(adm, logo_url, "logo.png", b"updated")[0], 200)
    eq("package contains newest bytes", zipfile.ZipFile(io.BytesIO(adm.raw("GET", S+"export/"+logo)[1])).read(f"content/{logo}/file.png"), b"updated")
    c, deploy_doc = dev.form(DEP+"/deployments", meta, [("p.zip", old_zip)])
    assert c == 200, deploy_doc
    wait_for(dev, "deployments", deploy_doc["uuid"])
    eq("reimporting changed bytes with identical XML creates version 3", [x["version"] for x in adm("GET", logo_url+"/versions")[1]], [3,2,1])
    eq("the imported file is current", adm.raw("GET", logo_url)[1], b"\x89PNG data")
    c, z, _ = adm.raw("GET", f"{S}packages/{pk}/export"); names = zipfile.ZipFile(io.BytesIO(z)).namelist() if c == 200 else []; check("the export has exactly its objects", any(wsite in n for n in names) and any("logo" in n.lower() or logo in n for n in names) and not any(form in n for n in names), names)
    c, r = adm.form("/suite/deployment-management/v2/deployments", {"name": "Again", "packageFileName": "p.zip"}, [("p.zip", z)]) if c == 200 else (0, None); check("and can be imported", c == 200 and until(lambda: adm("GET", S + "deployment/" + r["uuid"])[1].get("log")), r)
    eq("deleting the package", adm("DELETE", f"{S}packages/{pk}")[0], 200); eq("leaves its objects", adm("GET", f"{S}objects/{wsite}")[0], 200)
    eq("health checks object even with app", dee("GET", f"{S}health?app={mine}&object={wsite}")[0], 404)
    tag = adm("POST", S + "tags", {"name": "Private label", "color": "#123123"})[1]["id"]
    eq("only owner or admin may edit tag", dee("PUT", f"{S}tags/{tag}", {"name": "Changed", "color": "#123456"})[0], 403)
    c, r = dee("POST", S + "tags", {"name": "Review", "color": "#123456"}); check("a tag is created", c == 200, r); tg = r.get("id"); eq("a made-up colour is refused", dee("POST", S + "tags", {"name": "Bad", "color": "red;x"})[0], 400); eq("it goes on an object", dee("POST", f"{S}tags/{tg}/objects", {"uuids": [form]})[0], 200); check("and shows in the list", tg in next(x for x in dee("GET", S + "objects")[1] if x["uuid"] == form)["tags"]); check("but not on objects someone can't edit", dee("POST", f"{S}tags/{tg}/objects", {"uuids": [wsite]})[0] in (403, 404)); eq("a tag in use stays", dee("DELETE", f"{S}tags/{tg}")[0], 403); eq("built-in tags stay", adm("DELETE", S + "tags/deprecated")[0], 400)
    c, r = adm("GET", f"{S}apps/{ws}/explore"); check("the overview counts what is there", c == 200 and [x["name"] for x in r["cards"] if x["kind"] == "site"] == ["WS Site"] and len(r["groups"]) == 2, r)
    times = adm("GET", S + "monitor")[1]["timings"]
    check("bounded route and expression timings", len(times["hours"]) == 6 and times["routes"] and times["rules"] and all("?" not in x["name"] for x in times["routes"]))
    for rows in (times["routes"], times["rules"]):
        check("rank by average", all(x["calls"] > 0 and x["max"] >= x["mean"] for x in rows) and rows == sorted(rows, key=lambda x: -x["mean"]))
    c, r = adm("GET", S + "monitor"); check("monitoring lists processes, models and tables", c == 200 and r["processes"] and r["models"] and any(x["table"] == "eq_request" for x in r["records"]), str(r)[:300]); c, r = adm("GET", f"{S}health?app={app}"); check("guidance names rules without tests", c == 200 and any(x["group"] == "Tests" for x in r["findings"]), str(r)[:300])
    c, r = adm("POST", S + "objects", {"kind": "rule", "name": "EQ_lookupEach", "app": app, "params": [{"name": "ids", "type": "Number (Integer)"}, {"name": "spare", "type": "Text"}],
        "expression": 'a!localVariables(local!unused: 1, local!rows: a!forEach(ri!ids, a!queryRecordType(recordType: "EQ Request", fields: {}, pagingInfo: a!pagingInfo(1, 1)).data), local!rows)'}); assert c == 200, r
    lk = r["uuid"]; f = [x["text"] for x in adm("GET", f"{S}health?object={lk}")[1]["findings"]]
    check("guidance names inputs and variables nobody uses", "Its rule input spare is never used" in f and "local!unused is never used" in f and not any("ids" in x or "rows" in x for x in f), f)
    check("and a query run for every item of a loop", any(x.startswith("a!queryRecordType() runs once for every item") for x in f), f)
    c, r = adm("POST", S + "objects", {"kind": "rule", "name": "EQ_lookupMany", "app": app, "params": [{"name": "ids", "type": "Number (Integer)"}], "expression": f'a!forEach(ri!ids, rule!EQ_lookupEach(ids: fv!item))'}); assert c == 200, r
    check("even through a rule", any(x["text"].startswith("A rule that queries data runs once") for x in adm("GET", f"{S}health?object={r['uuid']}")[1]["findings"]))

    c, r = adm("POST", S + "objects", dict(kind="interface", name="EQ_Guidance", app=app,
        params=[dict(name=n, type="Text") for n in ("spare", "target")],
        expression="""a!localVariables(local!blank, local!outer: 1, local!saved, {
            a!localVariables(local!OUTER: 2, a!richTextDisplayField(value: local!outer)),
            a!textField(label: "ri!spare", value: local!saved, saveInto: {local!saved, ri!TARGET})
        })"""))
    assert c == 200, r
    face_id = r["uuid"]
    def unused_inputs():
        return sorted(x["text"] for x in adm("GET", f"{S}health?app={app}")[1]["findings"]
                      if x["uuid"] == face_id and x["group"] == "Unused variables")
    eq("Monitor distinguishes shadowed and uninitialized interface locals from save targets", unused_inputs(),
       ["Its rule input spare is never used", "local!blank is never used", "local!outer is never used"])
    c, r = adm("PUT", S+"objects/"+face_id, dict(version=1, change=dict(expression="a!textField(value: ri!spare, saveInto: ri!target)")))
    assert c == 200, r
    eq("guidance clears after saving the correction", unused_inputs(), [])

    exercise_grid_guidance(adm,app)

    section("Web API limits across nodes")
    def rate_limits():
        setting = "/suite/api/admin/settings/webapi.requests-per-minute"
        eq("invalid cluster limit refused",adm("PUT",setting,{"value":"0"})[0],400)
        eq("set shared fallback",adm("PUT",setting,{"value":"1"})[0],200)
        def create(name,expr):
            code, obj = adm("POST",S+"objects",dict(kind="webApi",app=app,name="EQ_"+name,url=name,method="GET",expression=expr))
            assert code == 200,obj
            return obj["uuid"]
        uid = create("quota",'a!httpResponse(statusCode: 200, body: "OK")')
        path = S+"objects/"+uid
        url = "/suite/webapi/quota"
        code, result = adm("PUT",path,dict(version=adm("GET",path)[1]["version"],roles={"web_api_viewer":{"users":["dee"]}}))
        assert code==200,result
        def limit(value,field="papillonRequestsPerMinute"):
            current = adm("GET",path)[1]
            return adm("PUT",path,dict(version=current["version"],change={"fields":{field:value}}))[0]
        eq("anonymous request consumes no slot",Client(a).raw("GET",url)[0],401)
        responses = race(a,b,lambda node: adm.raw("GET",url,node=node))
        eq("only one node gets the last slot",sorted(r[0] for r in responses),[200,429])
        retry = next(r[2] for r in responses if r[0]==429).get("Retry-After")
        check("retry delay in seconds",retry and 1<=int(retry)<=60,retry)
        eq("invalid object override refused",limit("1.5"),400)
        eq("set object override",limit("2"),200)
        eq("another node reads the override",adm("GET",path,node=b)[1]["data"]["requestsPerMinute"],"2")
        eq("raising limit preserves used slot",dee.raw("GET",url+"/path",node=b)[0],200)
        eq("relative paths and credentials share quota",adm.raw("GET",url)[0],429)
        assert sql(f"update pp_webapi_window set resets=now()-interval '1 second' where api='{uid}'")
        eq("next window opens",adm.raw("GET",url,node=b)[:2],(200,b"OK"))
        caller = "papillonCallerRequestsPerMinute"
        eq("same username via API key shares the default minimum",dev.raw("GET",url+"/other")[0],429)
        eq("rejected retry leaves the other caller a slot",dee.raw("GET",url,node=b)[0],200)
        eq("invalid caller limit refused",limit("0",caller),400)
        eq("set caller override",limit("3",caller),200)
        eq("shared limit still applies",adm.raw("GET",url)[0],429)
        eq("increase shared limit",limit("8"),200)
        eq("another node reads caller limit",adm("GET",path,node=b)[1]["data"]["callerRequestsPerMinute"],"3")
        eq("one caller can use its override",adm.raw("GET",url)[0],200)
        responses = race(a,b,lambda node: adm.raw("GET",url,node=node))
        eq("nodes compete for the last caller slot",sorted(r[0] for r in responses),[200,429])
        eq("denied calls do not drain shared quota",sql_one(f"select requests from pp_webapi_window where api='{uid}'"),"4")
        eq("clear caller override",limit("",caller),200)
        eq("default quarter across nodes",[dee.raw("GET",url,node=n)[0] for n in (a,b)],[200,429])
        eq("clear override",limit(""),200)
        eq("default applies immediately",adm.raw("GET",url)[0],429)
        create("quotaerror",'"No HTTP response"')
        eq("another API gets its own window",adm.raw("GET",url+"error")[0],500)
        eq("expression failures still count",adm.raw("GET",url+"error",node=b)[0],429)
        eq("restore system limit",adm("DELETE",setting)[0],200)
        eq("default restored",adm.raw("GET",url)[0],200)
    rate_limits()

    section("Timers, email and failover")
    api = {"kind": "webApi", "name": "DEE_Get", "app": mine, "url": "shared/path"}
    get_api = made(**api)
    post_api = made(**{**api, "name": "DEE_Post", "method": "POST"})
    eq("same GET address refused", dee("POST", S + "objects", {**api, "name": "DEE_Second"})[0], 400)
    eq("copy needs another address", dee("POST", f"{S}objects/{get_api}/duplicate", {"app": mine, "name": "DEE_CopyApi", "url": api["url"]})[0], 400)
    eq("edit cannot reuse GET address", dee("PUT", S + "objects/" + post_api, {"version": 1, "change": {"fields": {"httpMethod": "GET"}}})[0], 400)
    original = dee.raw("GET", S + "export/" + get_api)[1]
    other = io.BytesIO()
    with zipfile.ZipFile(other, "w") as z:
        for n, x in objects(zipfile.ZipFile(io.BytesIO(original))).items():
            uid = "00000000-0000-4000-8000-000000000012"
            z.writestr(n.replace(get_api, uid), x.replace(get_api.encode(), uid.encode()).replace(b"DEE_Get", b"DEE_Imported"))
    c, r = dev.form(f"{DEP}/deployments", meta, [("p.zip", other.getvalue())])
    eq("import cannot reuse GET address", wait_for(dev, "deployments", r["uuid"])["status"], "COMPLETED_WITH_IMPORT_ERRORS")
    def step(i, kind, name, to, **k): return {"id": i, "uuid": "", "kind": kind, "name": name, "x": 100 * i + 60, "y": 100, "params": [], "outputs": [], "to": [{"to": t, "label": "", "chained": False} for t in to], "rules": [], "defaultTo": None, "assignees": [], "form": None, "sub": None, "multi": None, "timers": [], "conditions": [], "exceptions": [], "terminate": False, **k}
    c, r = adm("POST", "/suite/api/studio/objects", {"kind": "processModel", "name": "EQ Reminder", "app": app}); assert c == 200, r
    pm = r["uuid"]; o = adm("GET", f"/suite/api/studio/objects/{pm}")[1]; m = o["model"]; P_ = lambda n, e: {"name": n, "type": "Any Type", "expr": e, "value": None, "saveTo": "", "custom": False}
    m["nodes"] = [step(0, "core.0", "Start", [1]), step(1, "core.7", "Wait", [2], timers=[{"amounts": [["minutes", "0.1"]], "to": None, "absolute": ""}]), step(2, "internal3.sendemail3", "Tell them", [3], params=[P_("To", '"ana@example.com"'), P_("Subject", '"Reminder " & 1 + 1'), P_("BodyHTML", '"Hello"')]), step(3, "core.1", "End", [])]
    c, r = adm("PUT", f"/suite/api/studio/objects/{pm}", {"version": o["version"], "model": m}); check("a process saved from the modeler", c == 200, r)
    c, o = adm("GET", f"/suite/api/studio/objects/{pm}"); check("reads back the same", [(n["name"], [t["to"] for t in n["to"]]) for n in o["model"]["nodes"]] == [("Start", [1]), ("Wait", [2]), ("Tell them", [3]), ("End", [])], o["model"]["nodes"])
    x = Screen(adm, kind="start", model=pm); c, r = x.send("Start"); check("it starts", c == 200 and r.get("done"), r)
    c, r = adm("POST", S + "objects", {"kind": "interface", "name": "EQ_PickTwo", "app": app, "params": [{"name": "a", "type": "Integer"}, {"name": "b", "type": "Integer"}],
        "expression": 'a!formLayout(contents: {a!dropdownField(label: "Pick", choiceLabels: {"x", "y"}, choiceValues: {10, 20}, value: ri!a, saveInto: {ri!a, a!save(ri!b, ri!a * 2)}), a!integerField(label: "Twice", value: ri!b, saveInto: ri!b)})'}); assert c == 200, r
    c, r = adm("POST", S + "objects", {"kind": "processModel", "name": "EQ Pick Two", "app": app}); pk = r["uuid"]; o = adm("GET", S + "objects/" + pk)[1]; m = o["model"]
    m["pvs"] = [{"name": n, "type": "Integer", "parameter": True, "required": False, "hidden": False, "value": None} for n in ("a", "b")]; m["startForm"] = {"expression": "rule!EQ_PickTwo(a: pv!a, b: pv!b)", "interface": None, "inputs": []}
    assert adm("PUT", S + "objects/" + pk, {"version": o["version"], "model": m})[0] == 200
    x = Screen(adm, kind="start", model=pk); x.send("Pick", 2)
    eq("a start form shows what was just saved into its variables", (find(x.ui, labelled("Pick"))["value"], find(x.ui, labelled("Twice"))["value"]), (20, 40))

    def encrypted_forms():
        section("Encrypted Text from start form through a task and record write")
        import secrets
        secret, replacement = secrets.token_hex(20), secrets.token_hex(20)
        mask = "********"
        def no_clear(where):
            data = database_dump()
            check("database contains neither clear value " + where, all(x.encode() not in data for x in (secret,replacement)))
        preview = Screen(adm,kind="preview",inputs={"item":{"type":"EncryptedText","expr":json.dumps(secret)}},
            expression='a!encryptedTextField(label:"Try",value:ri!item,saveInto:ri!item)')
        check("preview returns the value only to its password control",preview.status == 200 and json.dumps(preview.r).count(secret)==1 and preview.r["vars"]["ri"]["item"]==mask)
        eq("malformed password input is refused",preview.send("Try",{"value":secret})[0],400)
        eq("clearing a password",preview.send("Try",None)[0],200)
        eq("cleared password stays empty",find(preview.ui,labelled("Try"))["value"],None)
        local = Screen(adm,kind="preview",expression='a!localVariables(local!s:null(), a!encryptedTextField(label:"Local", value:local!s, saveInto:local!s))')
        c,r = local.send("Local",secret,node=b)
        check("untyped local receives a sealed value",c==200 and r["vars"]["local"]["s"]==mask and json.dumps(r).count(secret)==1)
        c,r = adm("POST", S+"test",dict(expression='a!localVariables(local!x:cast(type!EncryptedText,ri!x), {typeof(local!x),text(local!x),ri!x=local!x})',
            inputs={"x":{"type":"Text","expr":json.dumps(secret)}}))
        eq("typed cast compares with ordinary text",r.get("value"),["EncryptedText",mask,True])
        c,r = adm("POST",S+"test",dict(expression='a!forEach(enumerate(10000),ri!pin=text(fv!item))',
            inputs={"pin":{"type":"EncryptedText","expr":json.dumps(secret)}}))
        check("reject bulk guesses without echoing the input",c==400 and "20 decryptions" in str(r) and secret not in str(r))
        test_app = adm("POST",S+"objects",dict(kind="application",name="Encrypted exercises"))[1]["uuid"]
        rule = adm("POST",S+"objects",dict(kind="rule",app=test_app,name="ENC_Output",expression='cast(type!EncryptedText,"fake test input")'))[1]["uuid"]
        cases = [{"name":name,"assert":{"kind":"output","value":expr}} for name,expr in [
            ("mismatch",'cast(type!EncryptedText,"different test input")'),
            ("wrong shape",'{"fake test input","extra"}')]]
        nested = adm("POST",S+"objects",dict(kind="rule",app=test_app,name="ENC_List",expression='a!map(items:{cast(type!EncryptedText,"fake test input")})'))[1]["uuid"]
        nested_cases = [{"name":word,"assert":{"kind":"output","value":f'a!map(items:{{cast(type!EncryptedText,"{word} test input")}})'}} for word in ("fake","different")]
        assert adm("PUT",S+f"objects/{nested}/tests",dict(cases=nested_cases))[0]==200
        assert adm("PUT",S+f"objects/{rule}/tests",dict(cases=cases))[0]==200
        c, result = adm("POST",S+f"apps/{test_app}/tests",{})
        check("test assertions compare secrets before masking",c==200 and result["total"]==4 and result["passed"]==1 and "test input" not in json.dumps(result))
        eq("lists compare every item and keep their shape",{rule["name"]:[case["status"] for case in rule["cases"]] for rule in result["rules"]},
           {"ENC_Output":["fail","fail"], "ENC_List":["pass","fail"]})
        def form(body):
            return dict(expression='a!formLayout(contents: {' + body + '}, buttons: a!buttonLayout(primaryButtons: a!buttonWidget(label: "Continue", submit: true)))', interface=None, inputs=[])
        c, rt = adm("POST", S+"objects", dict(kind="recordType",name="Secret Receipt",table="b29_receipt"))
        assert c == 200, rt
        mid = adm("POST", S+"objects", dict(kind="processModel",name="Private intake"))[1]["uuid"]
        path = S+"objects/"+mid
        o = adm("GET", path)[1]
        m = o["model"]
        m["pvs"] = [dict(name=n,type="EncryptedText",parameter=True,required=False,hidden=False,value=None) for n in ("pin","confirm")]
        m["startForm"] = form('''a!encryptedTextField(label:"PIN", value:pv!pin, saveInto:pv!pin),
            a!encryptedTextField(label:"Repeat", value:pv!confirm, saveInto:pv!confirm),
            a!textField(label:"Echo", value:text(pv!pin), readOnly:true),
            a!textField(label:"Match", value:if(pv!pin=pv!confirm,"yes","no"), readOnly:true)''')
        review = form('''a!encryptedTextField(label:"Edit", value:ac!entry, saveInto:ac!entry),
            a!textField(label:"Plain", value:ac!entry, readOnly:true),
            a!textField(label:"Original", value:if(ac!entry=pv!pin,"same","changed"), readOnly:true)''')
        m["nodes"] = [step(0,"core.0","Start",[1]),
            step(1,"internal.17","Private review",[2],assignees=[dict(kind="user",value="ben")],form=review,
                 params=[dict(P_("entry","pv!pin"),type="EncryptedText",custom=True,saveTo="pin")]),
            step(2,"internal3.write_records_to_source","Save receipt",[3],runAsDesigner=True,
                 params=[P_("RecordType","'recordType!Secret Receipt'"), P_("Records","a!map(title:pv!pin)")]),
            step(3,"core.1","End",[])]
        m["pvs"][0]["value"] = secret
        eq("refuse plaintext design defaults",adm("PUT",path,dict(version=o["version"],model=m))[0],400)
        m["pvs"][0]["value"] = None
        c, r = adm("PUT",path,dict(version=o["version"],model=m))
        assert c == 200, r
        xml = sql_one(f"select xml from pp_object where uuid='{mid}'")
        for tag in ('pv name="pin"', 'acp name="entry"'):
            bad, changed = re.subn(f'(<{tag}><a:value [^>]*?) xsi:nil="true"/>', r'\1>unsafe</a:value>', xml)
            assert changed == 1, tag
            package = io.BytesIO()
            with zipfile.ZipFile(package, "w") as z:
                z.writestr(sql_one(f"select path from pp_object where uuid='{mid}'"), bad)
            c,r = dev.form(DEP+"/deployments",meta,[("p.zip",package.getvalue())])
            assert c == 200,r
            eq("import refuses a literal in "+tag,wait_for(dev,"deployments",r["uuid"])["status"],"COMPLETED_WITH_IMPORT_ERRORS")
            eq("rejected model unchanged",sql_one(f"select xml from pp_object where uuid='{mid}'"),xml)
        start = Screen(adm,kind="start",model=mid)
        eq("password update goes to the other node",start.send("PIN",secret,node=b)[0],200)
        eq("ordinary text stays masked",find(start.ui,labelled("Echo"))["value"],mask)
        eq("different values",find(start.ui,labelled("Match"))["value"],"no")
        start.send("Repeat",secret)
        eq("independently encrypted values compare equal",find(start.ui,labelled("Match"))["value"],"yes")
        state = json.loads(sql_one(f"select state from pp_ui where id='{start.r['screen']}'"))
        check("equal inputs have different ciphertext",state["pv"]["pin"][0] != state["pv"]["confirm"][0] and "$encryptedText" in state["pv"]["pin"][0])
        no_clear("on the start screen")
        eq("submit encrypted inputs",start.send("Continue",node=b)[0],200)
        tid,pid = map(int,sql_one("select id,process from pp_task where name='Private review'").split("|"))
        providers = "/suite/api/admin/idps"
        c,r = adm("POST",providers,dict(kind="oidc",name="Rotation",enabled=False,secret=secrets.token_hex(32),
            config=dict(issuer="https://example.invalid",clientId="rotation")))
        assert c == 200,r
        provider = r["id"]
        credential = f"select encode(secret,'hex') from pp_idp where id='{provider}'"
        old_credential = sql_one(credential)
        # Simulate an upgrade, including a historical model with different declarations.
        assert sql(f"""update pp_process set pvs=jsonb_set(pvs,'{{pin}}',to_jsonb('{secret}'::text)) where id={pid};
            update pp_task set inputs=jsonb_set(inputs,'{{entry}}',to_jsonb('{secret}'::text)) where id={tid};
            insert into pp_process_archive(id,model,model_version,initiator,ended_at,summary)
                select -31,model,model_version,initiator,now(),jsonb_build_object('name',name,'status','completed','variables',pvs) from pp_process where id={pid};
            insert into pp_object_version(uuid,version,name,xml,by)
                select uuid,version,name,xml,updated_by from pp_object where uuid='{mid}';
            update pp_object set version=version+1,xml=replace(xml,'EncryptedText','Text') where uuid='{mid}'""")
        command = ("migrate","encrypted-text")
        check("migration requires stopped nodes", "Stop every node" in a.cli(*command).stderr)
        for n in (b,a): assert n.cli("stop").returncode == 0
        check("unsent edits need explicit acknowledgement", "--discard-screens" in a.cli(*command).stderr)
        command += ("--discard-screens",)
        r = a.cli(*command,PAPILLON_SECRET_KEY=secrets.token_hex(32))
        check("wrong key stops migration before sealing plaintext",r.returncode and "credential" in r.stderr)
        assert sql("update pp_process_archive set model_version=-1 where id=-31")
        r = a.cli(*command)
        check("missing declaration rolls back migration",r.returncode and "Missing model version" in r.stderr and
              sql_one(f"select pvs->>'pin' from pp_process where id={pid}")==secret)
        assert sql(f"update pp_process_archive set model_version=(select model_version from pp_process where id={pid}) where id=-31")
        r = a.cli(*command)
        assert not r.returncode,r.stderr
        check("audit counts migrated values",sql_one("select detail from pp_audit where action='migrate-encrypted-text'").startswith("Sealed 3 values"))
        check("migration is idempotent",a.cli(*command).stdout.startswith("Sealed 0 values"))
        no_clear("after migration")
        def stored():
            return sql_one(f"select pvs->'pin'->>'$encryptedText' from pp_process where id={pid}")
        before = stored()
        check("archive migrated",sql_one("select summary->'variables'->'pin' ? '$encryptedText' from pp_process_archive where id=-31")=="t")
        assert sql(f"update pp_process set state=jsonb_set(state,'{{tokens,0,item}}',pvs->'pin') where id={pid}")
        for n in (a,b): assert n.cli("start").returncode == 0
        eq("repair masks migrated values",adm("GET",f"/suite/api/processes/{pid}/repair")[1]["variables"][0]["value"],mask)
        eq("archive masks migrated values",adm("GET",S+"archive/-31")[1]["variables"]["pin"],mask)
        listing = adm("GET","/suite/api/admin/processes")[1]
        eq("admin list masks token items",next(x for x in listing if x["id"]==pid)["tokens"][0]["item"],mask)
        live = Screen(ben,kind="task",id=tid)
        eq("edit before rotation",live.send("Edit",replacement)[0],200)
        for n in (b,a): assert n.cli("stop").returncode == 0
        key = TMP/"new-key"
        key.write_text(secrets.token_hex(32)+"\n")
        rotate = ("secret","rotate","--new-key-file",key)
        assert sql("insert into pp_override(uuid,key,secret) values('broken','password','bad')")
        check("damaged credential aborts rotation",a.cli(*rotate).returncode != 0 and before and stored()==before)
        assert sql("delete from pp_override where uuid='broken'")
        r = a.cli(*rotate)
        assert not r.returncode,r.stderr
        check("rotation replaces ciphertext",stored() and stored()!=before)
        eq("only committed rotation audited",sql_one("select count(*) from pp_audit where action='secret-rotate'"),"1")
        r = a.cli(*command)
        check("old key refused",r.returncode and "credential" in r.stderr)
        # A second rotation authenticates the first one's output, including the archive.
        previous = key.read_text().strip()
        key.write_text(secrets.token_hex(32)+"\n")
        r = a.cli(*rotate, PAPILLON_SECRET_KEY=previous)
        assert not r.returncode,r.stderr
        for n in (a,b):
            n.set["secret.key"] = key.read_text().strip()
            assert n.configure().returncode == 0 and n.cli("start").returncode == 0
        rows = adm("GET",providers,node=b)[1]["providers"]
        check("second node reads re-encrypted sign-in credentials",old_credential and old_credential!=sql_one(credential)
              and any(x["id"]==provider and x["hasSecret"] for x in rows))
        assert adm("DELETE",providers+"/"+provider)[0]==200
        eq("open screen survives rotation",live.send("Edit",secret,node=b)[0],200)
        no_clear("after rotation")
        assert sql("delete from pp_process_archive where id=-31")
        check("a different user cannot open the task",Screen(dee,kind="task",id=tid).status >= 400)
        task = Screen(ben,kind="task",id=tid)
        check("only the password field receives the value",find(task.ui,labelled("Edit"))["value"] == secret and task.text().count(secret)==1)
        eq("ordinary field receives a mask",find(task.ui,labelled("Plain"))["value"],mask)
        eq("another user cannot refresh an open task",dee("POST","/suite/api/event",dict(screen=task.r["screen"],refresh=True))[0]>=400,True)
        eq("assigned user edits the task",task.send("Edit",replacement,node=b)[0],200)
        eq("edited value differs",find(task.ui,labelled("Original"))["value"],"changed")
        eq("variable table masks encrypted values",next(v["value"] for v in adm("GET",S+f"process/{pid}")[1]["variableRows"] if v["name"]=="pin"),mask)
        eq("monitor masks encrypted values",adm("GET",S+f"process/{pid}")[1]["variables"]["pin"],mask)
        check("process and task hold ciphertext",sql_one(f"select p.pvs->'pin' ? '$encryptedText' and t.inputs->'entry' ? '$encryptedText' from pp_task t join pp_process p on p.id=t.process where t.id={tid}")=="t")
        no_clear("with a waiting task and an unsent edit")
        eq("complete the task",task.send("Continue")[0],200)
        eq("record write is masked",sql_one("select title from appdata.b29_receipt"),mask)
        eq("completed task screen expires",task.send("Edit",secret)[0]>=400,True)
        no_clear("after completion")
        for node in (a,b):
            logs = b"".join(f.read_bytes() for f in node.home.rglob("*") if f.suffix in (".csv",".log"))
            check("logs exist and omit both values", logs and all(x.encode() not in logs for x in (secret,replacement)))
    encrypted_forms()

    section("Business calendar")
    cal = "/suite/api/admin/calendar"
    original_cal = adm("GET", cal)[1]
    schedule = {"days":[1,2,3,4], "start":"10:00:00", "end":"16:00:00", "holidays":["2026-12-21"]}
    eq("only administrators can set the calendar", dee("PUT", cal, schedule)[0], 403)
    eq("set shorter hours and a Monday holiday", adm("PUT", cal, schedule)[0], 200)
    for bad in ({"days":[]}, {"end":"08:00:00"}, {"holidays":["2026-02-29"]}):
        eq("invalid calendar is refused", adm("PUT", cal, {**schedule, **bad})[0], 400)
    eq("the other node sees the last valid schedule", adm("GET", cal, node=b)[1], schedule)
    expr = """{calisworkday(date(2026,12,18)), calisworktime(datetime(2026,12,17,16)),
        caladddays(date(2026,12,17),1), calworkdays(date(2026,12,17),date(2026,12,22)),
        caladdhours(datetime(2026,12,17,15),2), calworkhours(datetime(2026,12,17,15),datetime(2026,12,22,11)),
        workday(date(2026,12,17),1)}"""
    c, result = adm("POST", "/suite/api/screen", {"kind":"preview","expression":expr}, node=b)
    eq("Thursday to Tuesday skips Friday, the weekend and a holiday without changing workday", result.get("ui"),
        [False, False, {"$date":"2026-12-22"}, 2, {"$dt":"2026-12-22T11:00:00.000Z"}, 2, {"$date":"2026-12-18"}])
    ny = cal+"?name=New%20York"
    zone_cal = {**schedule, "days":[1,2,3,4,5], "zone":"America/New_York"}
    eq("refuse unknown time zone", adm("POST", ny, {**zone_cal, "zone":"Nowhere"})[0], 400)
    eq("add another calendar", adm("POST", ny, zone_cal)[0], 200)
    eq("calendar names ignore case", adm("POST", ny.lower(), schedule)[0], 409)
    eq("the second node sees both calendars", adm("GET", "/suite/api/admin/calendars", node=b)[1], ["Default","New York"])
    # Friday 15:00 EST + two hours is Monday 11:00 EDT, or 15:00 UTC.
    expr = """{calisworktime(datetime(2026,3,6,20),"NEW YORK"),calisworktime(datetime(2026,3,6,20)),
        caladdhours(datetime(2026,3,6,20),2,"New York"),calworkhours(datetime(2026,3,6,20),datetime(2026,3,9,15),"New York"),
        caladddays(date(2026,12,18),1,"New York"),calworkdays(date(2026,12,18),date(2026,12,22),"New York"),
        calisworkday(datetime: datetime(2026,12,19,1),calendar_name: "New York")}"""
    eq("calendar-local hours, holiday and date boundary", adm("POST", "/suite/api/screen", {"kind":"preview","expression":expr}, node=b)[1].get("ui"),
       [True,False,{"$dt":"2026-03-09T15:00:00.000Z"},2,{"$date":"2026-12-22"},2,True])
    eq("keep Default", adm("DELETE", cal)[0], 400)
    eq("remove named calendar", adm("DELETE", ny)[0], 200)
    eq("never fall back to Default for a missing name", adm("POST", "/suite/api/screen", {"kind":"preview","expression":expr})[0], 400)
    assert adm("PUT", cal, original_cal)[0] == 200

    section("Promoting again")
    lim_ = next(o["uuid"] for o in pr("GET", "/suite/api/studio/objects")[1] if o["name"] == "EQ_APPROVAL_LIMIT")
    def send_package(ids, name="Again", custom=None):
        c, z, _ = adm.raw("GET", "/suite/api/studio/export?ids=" + ids); assert c == 200, z[:200]
        files = [("p.zip", z)] + ([("c.properties", custom.encode())] if custom else [])
        c, r = pr.form(f"{DEP}/deployments", {"name": name, "packageFileName": "p.zip", **({"customizationFileName": "c.properties"} if custom else {})}, files)
        if c != 200: return {"status": "FAILED", "log": r}
        return {**wait_for(pr, "deployments", r["uuid"]), "log": pr("GET", f"{DEP}/deployments/{r['uuid']}/log")[1]}
    there = lambda uid: pr("GET", f"/suite/api/studio/objects/{uid}")[1]
    c, r = adm("POST", "/suite/api/studio/objects", {"kind": "rule", "name": "PRO_Twice", "app": app, "expression": "1"}); assert c == 200, r
    twice = r["uuid"]; eq("a first promotion", send_package(twice)["status"], "COMPLETED")
    o = adm("GET", f"/suite/api/studio/objects/{twice}")[1]
    c, r = adm("PUT", f"/suite/api/studio/objects/{twice}", {"version": o["version"], "change": {"expression": "2"}}); assert c == 200, r
    eq("a second promotion of an edited object", (send_package(twice)["status"], sql_one_prod(f"select xml like '%>2<%' or data::text like '%\"2\"%' from pp_object where uuid='{twice}'")), ("COMPLETED", "t"))
    d = send_package(lim_); check("a value set for this environment survives an import without a customization file", d["status"] == "COMPLETED" and "901" in json.dumps(there(lim_)["data"]["value"]), (d, there(lim_)["data"]))
    d = send_package(twice, custom=f"content.{lim_}.VALUE=5\n"); check("a customization line for nothing in the package is a warning", d["status"] == "COMPLETED" and lim_ in d["log"], d)
    check("and changes nothing", "901" in json.dumps(there(lim_)["data"]["value"]))
    def site_(name, url, uid=None):
        o = adm("GET", f"/suite/api/studio/objects/{uid}")[1] if uid else None
        c, r = adm("PUT", f"/suite/api/studio/objects/{uid}", {"version": o["version"], "change": {"fields": {"urlStub": url}}}) if uid else adm("POST", "/suite/api/studio/objects", {"kind": "site", "name": name, "app": app, "url": url})
        assert c == 200, r
        return uid or r["uuid"]
    one_, two_ = site_("PRO One", "pro-one"), site_("PRO Two", "pro-two"); d = send_package(f"{one_},{two_}"); eq("two sites arrive", d["status"], "COMPLETED")
    site_("", "pro-moved", one_); site_("", "pro-one", two_); d = send_package(f"{one_},{two_}")
    eq("a site can take the address another one gives up", (d["status"], there(one_)["data"]["urlStub"], there(two_)["data"]["urlStub"]), ("COMPLETED", "pro-moved", "pro-one"))
    section("Scheduled starts, process alerts and repair")
    def process_exercises():
        uuid = adm("POST", S+"objects", {"kind":"processModel","name":"EQ Schedule Lab","app":app})[1]["uuid"]
        path = S+"objects/"+uuid
        def read(): return adm("GET",path)[1]
        def publish(m, **extra):
            code, result = adm("PUT",path,dict(version=read()["version"],model=m,**extra))
            assert code == 200, result
        m = read()["model"]
        once = dict(at="2020-01-02T09:30",zone="America/New_York",repeat="once",every=1,day=1)
        m["nodes"] = [step(0,"core.0","Start",[1],schedule=once),step(1,"core.1","End",[])]
        publish(m)
        count = lambda: sql_one(f"select count(*) from pp_process where model='{uuid}'")
        assert until(lambda: count()=="1")
        m = read()["model"]
        eq("schedule survives publication",m["nodes"][0]["schedule"]["zone"],once["zone"])
        m["nodes"][1]["name"] = "Finished"
        publish(m)
        time.sleep(1)
        eq("two engines and republishing do not repeat one start",count(),"1")
        eq("one audited timer start",sql_one(f"select count(*) from pp_audit where action='timer-start' and target='{uuid}'"),"1")
        code, package, _ = adm.raw("GET", S+"export?ids="+uuid)
        assert code==200
        code, job = pr.form(f"{DEP}/deployments", {"name":"Past timer","packageFileName":"past.zip"}, [("past.zip",package)])
        assert code==200 and wait_for(pr,"deployments",job["uuid"])["status"]=="COMPLETED", job
        check("deployment log explains skipped timer","Skipped past one-time start" in pr("GET",f"{DEP}/deployments/{job['uuid']}/log")[1])
        eq("promotion skips and logs expired one-off",psql(f"select count(*) from pp_audit where target='{uuid}' and action='schedule-skipped'", "prod").stdout.splitlines()[2].strip(),"1")
        eq("no immediate start on import",psql(f"select count(*) from pp_process where model='{uuid}'", "prod").stdout.splitlines()[2].strip(),"0")
        # A web-only destination cannot pick up this overdue job during the import.
        def roles_for_prod(roles):
            assert prod.cli("configure","--unattended","--set","node.roles="+roles).returncode==0
            assert prod.cli("restart").returncode==0
        roles_for_prod("web")
        assert psql(f"""insert into pp_job(kind,payload,run_at) values
            ('start',jsonb_build_object('model','{uuid}','node',0,'runAs','admin'),'2020-01-02 14:30Z')""","prod").returncode==0
        # Force publication even when the destination XML matches byte for byte.
        code, job = pr.form(f"{DEP}/deployments", {"name":"Unchanged timer","packageFileName":"past.zip","customizationFileName":"force.properties"},
            [("past.zip",package),("force.properties",b"importSetting.FORCE_UPDATE=true")])
        assert code==200 and wait_for(pr,"deployments",job["uuid"])["status"]=="COMPLETED", job
        eq("forced import republishes matching XML",psql(f"select version from pp_object where uuid='{uuid}'","prod").stdout.splitlines()[2].strip(),"2")
        eq("unchanged import preserves overdue one-off",psql(f"select count(*) from pp_job where kind='start' and payload->>'model'='{uuid}' and run_at='2020-01-02 14:30Z'","prod").stdout.splitlines()[2].strip(),"1")
        roles_for_prod("web,engine")
        check("overdue start runs once",until(lambda: psql(f"select count(*) from pp_process where model='{uuid}'","prod").stdout.splitlines()[2].strip()=="1"))
        m["alerts"] = [dict(kind="user",value="ben")]
        m["nodes"][0]["schedule"].update(at="2090-01-02T09:30",repeat="hours",every=3,calendar="Default")
        publish(m); v_ = read()["version"]
        for back in (v_-1, v_):
            c, r = adm("POST", f"{S}objects/{uuid}/restore", {"version": back}); assert c==200, r
            if back != v_: time.sleep(1); eq("restoring an old version doesn't run its past one-time start again",count(),"1")
        due = f"kind='start' and payload->>'model'='{uuid}'"
        code, package, _ = adm.raw("GET", S+"export?ids="+uuid)
        assert code==200, package[:200]
        code, job = pr.form(f"{DEP}/deployments", {"name":"Timer import","packageFileName":"timer.zip"}, [("timer.zip",package)])
        assert code==200 and wait_for(pr,"deployments",job["uuid"])["status"]=="COMPLETED", job
        eq("ZIP import installs the schedule in the destination",psql(f"select count(*) from pp_job where {due}", "prod").stdout.splitlines()[2].strip(),"1")
        assert sql(f"""update pp_setting set value='9' where key='schema';
            update pp_job set payload=payload-'runAs' where {due};
            drop table pp_alert_window""")
        assert a.cli("migrate").returncode==0
        eq("upgrade binds the previous model editor",read()["scheduleUsers"],{"0":"admin"})
        assert b.cli("migrate").returncode==0
        eq("upgrade audited once",sql_one(f"select count(*) from pp_audit where action='schedule-migrate' and target='{uuid}' and detail like '%admin'"),"1")
        check("Health report flags the administrative start",any(f["check"]=="Schedule runs as administrator" and f["severity"]=="warning" and f["uuid"]==uuid for f in adm("GET","/suite/api/admin/health")[1]["findings"]))
        # A schema 10 database can already have bound jobs and old model-wide windows.
        assert sql(f"""update pp_setting set value='10' where key='schema';
            drop table pp_alert_window;
            create table pp_alert_window(model text,node bigint,sent timestamptz not null,primary key(model,node));
            insert into pp_alert_window values ('{uuid}',0,now())""")
        assert a.cli("migrate").returncode==0
        eq("existing account not migrated twice",sql_one(f"select count(*) from pp_audit where action='schedule-migrate' and target='{uuid}'"),"1")
        assert sql(f"insert into pp_alert_window(model,node,sent,recipient,scheduled) values ('{uuid}',0,now(),'ben',false)")
        # Fail after process creation but before the next occurrence commits.
        # Neither the start nor its audit record may escape the transaction.
        assert sql(f"""create function reject_reschedule() returns trigger language plpgsql as $$
            begin raise exception 'test rollback'; end $$;
            create trigger reject_next before update on pp_job for each row
            when (old.kind='start' and old.run_at<=now() and new.attempts=0)
            execute function reject_reschedule();
            update pp_job set run_at=now() where {due}""")
        assert until(lambda: sql_one(f"select attempts from pp_job where {due}")=="1")
        eq("failed reschedule rolls back the start",count(),"1")
        notice = "select count(*) from pp_process_alert where username='ben' and message like 'Scheduled start failed for EQ Schedule Lab%'"
        eq("failure outside the process alerts the same recipient",sql_one(notice),"1")
        eq("scheduled failure queues email",sql_one("select count(*) from pp_outbox where body like 'Scheduled start failed for EQ Schedule Lab%'"),"1")
        eq("rollback also undoes the audit event",sql_one(f"select count(*) from pp_audit where action='timer-start' and target='{uuid}'"),"1")
        assert sql("drop trigger reject_next on pp_job; drop function reject_reschedule()")
        publish(m)
        eq("republishing resets a retry",sql_one(f"select attempts,error is null from pp_job where {due}"),"0|t")
        roles = {"ADMIN_OWNER":{"users":["admin","dee"]}}
        publish(m,roles=roles)
        assert dee("PUT",path,dict(version=read()["version"],model=m))[0]==200
        def security(owners):
            assert adm("PUT",path,dict(version=read()["version"],roles={"ADMIN_OWNER":{"users":owners}}))[0]==200
        security(["admin"])
        eq("security edits preserve the run account",read()["scheduleUsers"],{"0":"dee"})
        assert sql(f"update pp_alert_window set sent=now()-interval '16 minutes' where model='{uuid}'; update pp_job set attempts=4,run_at=now() where {due}")
        assert until(lambda: sql_one(f"select attempts from pp_job where {due}")=="5")
        eq("revoked publisher cannot run as admin",count(),"1")
        eq("lost access alerts the model recipients",sql_one(notice),"2")
        security(["admin","dee"])
        assert dee("PUT",path,dict(version=read()["version"],model=m))[0]==200
        eq("republishing revives a dead job",sql_one(f"select attempts,isfinite(run_at),error is null from pp_job where {due}"),"0|t|t")
        security(["admin","dee"])
        assert sql(f"update pp_user set active=false where username='dee'; update pp_job set run_at=now() where {due}")
        assert until(lambda: sql_one(f"select attempts from pp_job where {due}")=="1")
        eq("inactive publisher cannot run",count(),"1")
        eq("repeated scheduled failure suppressed",sql_one(notice),"2")
        assert sql("update pp_user set active=true where username='dee'")
        assert sql(f"update pp_job set run_at=now()+interval '1 hour' where {due}")
        assert b.cli("restart").returncode==0 and a.cli("restart").returncode==0
        job_id = sql_one(f"select id from pp_job where {due}")
        assert adm("POST",f"/suite/api/admin/jobs/{job_id}/retry",{})[0]==200
        assert until(lambda: count()=="2")
        time.sleep(1)
        eq("one retry across two restarted engines",count(),"2")
        eq("start still acts as publisher",sql_one(f"select initiator from pp_process where model='{uuid}' order by id desc limit 1"),"dee")
        eq("one future recurrence remains",sql_one(f"select count(*) from pp_job where {due} and run_at>now()"),"1")
        m["nodes"] = [step(0,"core.0","Start",[1]),step(1,"core.4","Gate",[2],rules=[dict(expr="pv!amount > 0",to=2)]),step(2,"core.1","End",[])]
        m["pvs"] = [dict(name="amount",type="Integer",value=0)]
        m["alerts"] = [dict(kind="user",value="ben"),dict(kind="group",value=groups["EQ Approvers"]),dict(kind="expression",value='"ana"')]
        publish(m,roles={"ADMIN_OWNER":{"users":["admin","dee"]}})
        eq("removed schedule is withdrawn",sql_one(f"select count(*) from pp_job where {due}"),"0")
        def start(): return adm("POST",path+"/start",{"inputs":{}})[1]["id"]
        pid = start()
        endpoint = f"/suite/api/processes/{pid}/repair"
        def snapshot(): return dee("GET",endpoint,node=b)[1]
        def alert_list(person): return [n for n in person("GET","/suite/api/home")[1]["processAlerts"] if f"Process {pid} " in n["message"]]
        eq("users, group and expression get one alert each",[len(alert_list(person)) for person in (ben,zed,ana)],[1,1,1])
        ana("POST",f"/suite/api/process-alerts/{alert_list(ana)[0]['id']}/dismiss",{})
        eq("recipient cannot repair",ana("GET",endpoint)[0],403)
        eq("recipient cannot mutate",ana("POST",endpoint,dict(action="skip"))[0],403)
        def apply(data,action,changes=None,**kw):
            return dee("POST",endpoint,dict(action=action,variables=changes or {},token=data["tokens"][0]["id"],revision=data["revision"],**kw))[0]
        eq("model administrator retries a node",apply(snapshot(),"resume"),200)
        eq("dismissed error stays dismissed after retry",alert_list(ana),[])
        eq("one email per recipient even after retry",sql_one(f"select count(*) from pp_outbox where body like 'Process {pid} (%'"),"3")
        duplicate = start()
        eq("a second process at the same step is suppressed",sql_one(f"select count(*) from pp_process_alert where process={duplicate}"),"0")
        recipients = m["alerts"]
        m["alerts"] = [dict(kind="expression",value="pp!initiator")]
        publish(m,roles={"ADMIN_OWNER":{"users":["admin","dee"]}})
        for person,username in [(adm,"admin"),(dee,"dee"),(adm,"")]:
            run = person("POST",path+"/start",{"inputs":{}},node=b)[1]["id"]
            eq("each initiator gets one alert in the same window",sql_one(f"select username from pp_process_alert where process={run}"),username)
        m["alerts"] = recipients
        publish(m)
        assert sql(f"update pp_alert_window set sent=now()-interval '16 minutes' where model='{uuid}'")
        eq("restart is a fresh attempt",apply(snapshot(),"restart"),200)
        eq("restart alerts again outside the window",len(alert_list(ana)),1)
        old = snapshot()
        eq("invalid integer refused",apply(old,"edit",{"amount":2.5}),400)
        eq("model administrator edits a typed value",apply(old,"edit",{"amount":7}),200)
        eq("stale repair refused",apply(old,"edit",{"amount":2}),409)
        eq("resume after fixing variable",apply(snapshot(),"resume"),200)
        eq("fixed value persisted",sql_one(f"select status,pvs->>'amount' from pp_process where id={pid}"),"completed|7")
        eq("repairs audited",sql_one(f"select count(*) from pp_audit where target='{pid}' and action in ('process-edit','process-resume')"),"3")
        assert sql(f"update pp_alert_window set sent=now()-interval '16 minutes' where model='{uuid}'")
        m["alerts"] = []
        publish(m)
        setting = "/suite/api/admin/settings/process.alerts"
        assert adm("PUT",setting,{"value":"ana"})[0]==200
        for bad in ("nobody-here", "group:missing-group"):
            c, error = adm("PUT",setting,{"value":"ana,"+bad})
            check("unknown alert recipient rejected",c==400 and bad in str(error),error)
        pid = start()
        endpoint = f"/suite/api/processes/{pid}/repair"
        eq("system default gets error",len(alert_list(ana)),1)
        assert adm("DELETE",setting)[0]==200
        eq("skip failed gateway down selected path",apply(snapshot(),"skip",path=2),200)
        eq("skip continues",sql_one(f"select status from pp_process where id={pid}"),"completed")
        m["nodes"][1] = step(1,"internal.17","Repair task",[2],assignees=[dict(kind="user",value="ben")])
        publish(m)
        pid = start()
        endpoint = f"/suite/api/processes/{pid}/repair"
        eq("restart waiting task",apply(snapshot(),"restart"),200)
        eq("old task closed, new task open",sql_one(f"select string_agg(status,',' order by id) from pp_task where process={pid}"),"cancelled,assigned")
        eq("skip waiting task",apply(snapshot(),"skip"),200)
        eq("closed process cannot be restarted",adm("GET",endpoint)[0],409)
        m["nodes"][1] = step(1,"core.2","Missing path",[2])
        m["nodes"].append(step(3,"internal.16","Never reached",[1]))
        publish(m)
        pid = start()
        endpoint = f"/suite/api/processes/{pid}/repair"
        data = snapshot()
        eq("partial join visible without a live token",data["tokens"][0]["state"],"join")
        findings = adm("GET","/suite/api/admin/health")[1]["findings"]
        check("health report sees a stranded join",any(f["check"]=="Stuck without a runnable path" and f["count"] for f in findings))
        eq("release a stuck join",dee("POST",endpoint,dict(revision=data["revision"],variables={},action="skip",joinNode=1))[0],200)
        eq("release continues through end",sql_one(f"select status from pp_process where id={pid}"),"completed")
        rt = adm("POST", S+"objects", dict(kind="recordType",name="EQ Repair Order",app=app,table="repair_order",
            fields=[dict(name="id",type="Integer",key=True),dict(name="label",type="Text")]))[1]["uuid"]
        m["pvs"] = [dict(name="order",type="{urn:com:appian:recordtype:datatype}"+rt)]
        m["nodes"] = [step(0,"core.0","Start",[1]),step(1,"core.4","Check",[2],rules=[dict(expr="not(isnull(pv!order))",to=2)]),
            step(2,"internal3.write_records_to_source_23r3","Write Records",[3],params=[P_("Records","pv!order")]),step(3,"core.1","End",[])]
        publish(m)
        pid = start()
        endpoint = f"/suite/api/processes/{pid}/repair"
        def fix(action, variables):
            state = adm("GET",endpoint)[1]
            return adm("POST",endpoint,dict(revision=state["revision"],token=state["tokens"][0]["id"],variables=variables,action=action))[0]
        eq("edit pv!order",fix("edit",{"order":{"label":"Repaired"}}),200)
        eq("resume into Write Records",fix("resume",{}),200)
        eq("repaired value has a usable record type",sql_one("select label from appdata.repair_order"),"Repaired")
        assert sql(f"""insert into pp_user(username) select 'captest'||i from generate_series(1,205) i;
            insert into pp_group_member select '{groups["EQ Approvers"]}','captest'||i,false from generate_series(1,205) i;
            update pp_alert_window set sent=now()-interval '16 minutes' where model='{uuid}'""")
        m["alerts"] = [dict(kind="group",value=groups["EQ Approvers"])]
        publish(m)
        capped = start()
        eq("large group stops at 200 recipients",sql_one(f"select count(*) from pp_process_alert where process={capped}"),"200")
        assert sql("delete from pp_group_member where member like 'captest%'; delete from pp_user where username like 'captest%'")
    process_exercises()

    section("Task email preferences")
    mid = adm("POST", S+"objects", {"kind":"processModel", "name":"EQ Group Mail", "app":app})[1]["uuid"]
    obj = adm("GET", S+"objects/"+mid)[1]
    obj["model"]["nodes"] = [step(0, "core.0", "Start", [1]), step(1, "internal.17", "Group mail", [2],
        assignees=[{"kind":"group","value":groups["EQ Approvers"]}, {"kind":"user","value":"ben"}]), step(2, "core.1", "End", [])]
    assert adm("PUT", S+"objects/"+mid, {"version":obj["version"], "model":obj["model"]})[0] == 200
    def group_mail(node, addresses):
        before = int(sql_one("select coalesce(max(id),0) from pp_outbox"))
        assert Screen(adm, kind="start", model=mid).send("Start", node=node)[0] == 200
        task = next(t for t in ben("GET", "/suite/api/tasks")[1] if t["name"] == "Group mail")
        messages = [x for x in adm("GET", "/suite/api/admin/outbox")[1] if x["subject"] == "New task: Group mail" and x["id"] > before]
        check("no relative task links without server.url",all("/suite/tasks/" not in x["body"] for x in messages))
        mail = [x["to"] for x in messages]
        eq("one private notification per eligible person", sorted(mail), addresses)
        assert Screen(ben, kind="task", id=task["id"]).send("Done")[0] == 200
    group_mail(a, ["ben@example.com", "zed@example.com"])
    assert ben("POST", "/suite/api/task-email", {"enabled":False})[0] == 200
    group_mail(a, ["zed@example.com"])
    assert ben("POST", "/suite/api/task-email", {"enabled":True})[0] == 200
    group_mail(b, [])

    link = Screen(adm, kind="preview", expression=f'a!startProcessLink(label: "Pick values", processModel: "{pk}", processParameters: a!map(b: 42))')
    c, r = link.send("Pick values", {"b": 666}); assert c == 200, r
    eq("a process link passes the evaluated inputs", find(r["start"]["ui"], labelled("Twice"))["value"], 42)
    eq("a direct open cannot supply link parameters", adm("POST", "/suite/api/screen", {"kind": "start", "model": pk, "#parameters": {"b": 666}})[0], 400)

    section("Step reassignment permissions")
    def set_reassignment(disabled, handoff=""):
        obj = adm("GET", S+"objects/"+mid)[1]
        task = next(n for n in obj["model"]["nodes"] if n["kind"] == "internal.17")
        task.update(disableReassignment=disabled, handoff=handoff)
        assert adm("PUT", S+"objects/"+mid, {"version":obj["version"], "model":obj["model"]})[0] == 200
    set_reassignment(True)
    assert Screen(adm, kind="start", model=mid).send("Start")[0] == 200
    tid = next(t["id"] for t in ben("GET", "/suite/api/tasks")[1] if t["name"] == "Group mail")
    path = f"/suite/api/tasks/{tid}/"
    eq("accept is still allowed", ben("POST", path+"accept")[0], 200)
    set_reassignment(False)
    for actor in [ben, adm]:
        eq("the running version hides Reassign", Screen(actor, kind="task", id=tid).r["task"]["reassign"], False)
        eq("a direct handoff is also refused", actor("POST", path+"reassign", {"username":"ana"}, node=b)[0], 403)
    eq("return to the original group is still allowed", ben("POST", path+"return")[0], 200)
    eq("a group member can finish it", Screen(zed, kind="task", id=tid).send("Done")[0], 200)
    assert Screen(adm, kind="start", model=mid).send("Start")[0] == 200
    tid = next(t["id"] for t in ben("GET", "/suite/api/tasks")[1] if t["name"] == "Group mail")
    eq("new processes use the re-enabled setting", adm("POST", f"/suite/api/tasks/{tid}/reassign", {"username":"ben"})[0], 200)
    assert Screen(ben, kind="task", id=tid).send("Done")[0] == 200
    def held(handoff):
        set_reassignment(True, handoff)
        assert Screen(adm, kind="start", model=mid).send("Start")[0] == 200
        tid = next(t["id"] for t in ben("GET", "/suite/api/tasks")[1] if t["name"] == "Group mail")
        assert ben("POST", f"/suite/api/tasks/{tid}/accept")[0] == 200
        return tid, f"/suite/api/tasks/{tid}/"
    tid, path = held("pool")
    eq("the pool setting survives a save", [(n["disableReassignment"], n["handoff"]) for n in adm("GET", S+"objects/"+mid)[1]["model"]["nodes"] if n["kind"] == "internal.17"], [(True, "pool")])
    shown = Screen(ben, kind="task", id=tid).r["task"]
    eq("the form says it stays in the group", (shown["reassign"], shown["pool"], shown["return"]), (True, True, True))
    eq("someone outside the group is refused", ben("POST", path+"reassign", {"username":"ana"}, node=b)[0], 403)
    eq("and the task stays where it was", Screen(ben, kind="task", id=tid).r["task"]["id"], tid)
    eq("a group member can get it", ben("POST", path+"reassign", {"username":"ZED"})[0], 200)
    eq("and hand it back to the first owner", zed("POST", path+"reassign", {"username":"ben"}, node=b)[0], 200)
    eq("administrators keep to the group too", adm("POST", path+"reassign", {"username":"ana"})[0], 403)
    eq("it can still go back to the group", ben("POST", path+"return")[0], 200)
    assert Screen(zed, kind="task", id=tid).send("Done")[0] == 200
    tid, path = held("none")
    shown = Screen(ben, kind="task", id=tid).r["task"]
    eq("nothing is offered", (shown["reassign"], shown["return"]), (False, False))
    eq("neither works", [who("POST", path+x, {"username":"zed"})[0] for who in (ben, adm) for x in ("reassign", "return")], [403]*4)
    assert Screen(ben, kind="task", id=tid).send("Done")[0] == 200
    set_reassignment(True, "none")
    assert Screen(adm, kind="start", model=mid).send("Start")[0] == 200
    tid = next(t["id"] for t in ben("GET", "/suite/api/tasks")[1] if t["name"] == "Group mail"); path = f"/suite/api/tasks/{tid}/"
    eq("an administrator outside the group can't take it", adm("POST", path+"accept")[0], 403)
    assert ben("POST", path+"accept")[0] == 200
    set_reassignment(False)
    assert Screen(ben, kind="task", id=tid).send("Done")[0] == 200
    assert Screen(adm, kind="start", model=mid).send("Start")[0] == 200
    tid = next(t["id"] for t in ben("GET", "/suite/api/tasks")[1] if t["name"] == "Group mail"); path = f"/suite/api/tasks/{tid}/"
    assert ben("POST", path+"accept")[0] == 200
    assert sql(f"update pp_task set pool=null where id={tid}")
    eq("a task accepted on an older node goes on", ben("POST", path+"reassign", {"username":"ana"})[0], 200)
    eq("and still goes back to its group", (ana("POST", path+"return")[0], sql_one(f"select string_agg(kind||':'||id,',') from pp_task_assignee where task={tid}")), (200, "group:"+groups["EQ Approvers"]))
    assert Screen(zed, kind="task", id=tid).send("Done")[0] == 200
    obj = adm("GET", S+"objects/"+mid)[1]
    next(n for n in obj["model"]["nodes"] if n["kind"] == "internal.17")["assignees"] = [dict(kind="user", value=u) for u in ("Ben", "zed")]
    assert adm("PUT", S+"objects/"+mid, {"version":obj["version"], "model":obj["model"]})[0] == 200
    assert Screen(adm, kind="start", model=mid).send("Start")[0] == 200
    tid = next(t["id"] for t in ben("GET", "/suite/api/tasks")[1] if t["name"] == "Group mail"); path = f"/suite/api/tasks/{tid}/"
    eq("nothing to return before anybody accepts", ben("POST", path+"return")[0], 403)
    assert ben("POST", path+"accept")[0] == 200
    eq("one of two people has it", any(t["id"] == tid for t in zed("GET", "/suite/api/tasks")[1]), False)
    shown = Screen(ben, kind="task", id=tid).r["task"]
    eq("a task of named people can go back to them", (shown["return"], shown["returnAll"]), (True, True))
    eq("returned", ben("POST", path+"return", node=b)[0], 200)
    eq("both see it again", [any(t["id"] == tid for t in who("GET", "/suite/api/tasks")[1]) for who in (ben, zed)], [True, True])
    assert Screen(zed, kind="task", id=tid).send("Done")[0] == 200
    obj = adm("GET", S+"objects/"+mid)[1]
    next(n for n in obj["model"]["nodes"] if n["kind"] == "internal.17")["assignees"] = [dict(kind="user", value="ben")]
    assert adm("PUT", S+"objects/"+mid, {"version":obj["version"], "model":obj["model"]})[0] == 200
    assert Screen(adm, kind="start", model=mid).send("Start")[0] == 200
    tid = next(t["id"] for t in ben("GET", "/suite/api/tasks")[1] if t["name"] == "Group mail")
    shown = Screen(ben, kind="task", id=tid)
    eq("a task for one person opens and has nobody to go back to", (shown.status, shown.r["task"]["return"]), (200, False))
    assert shown.send("Done")[0] == 200

    section("Task time limits")
    c, r = adm("POST", "/suite/api/studio/objects", {"kind": "processModel", "name": "EQ Approval With Limits", "app": app}); assert c == 200, r
    lim = r["uuid"]; o = adm("GET", f"/suite/api/studio/objects/{lim}")[1]; m = o["model"]
    form = {"expression": 'a!formLayout(label: "Approve", buttons: a!buttonLayout(primaryButtons: a!buttonWidget(label: "Done", submit: true)))', "interface": None, "inputs": []}
    m["nodes"] = [step(0, "core.0", "Start", [1]),
        step(1, "internal.17", "Approve", [2], assignees=[{"kind": "user", "value": "ben"}], form=form, notify=True, deadline={"amount": "2", "unit": "days", "absolute": ""},
             escalations=[{"amounts": [["minutes", "0.05"]], "reassign": [{"kind": "user", "value": "ana"}], "email": [{"kind": "expression", "value": '"lead@example.com"'}], "message": "Approve it please"}],
             exceptions=[{"amounts": [["minutes", "0.3"]], "to": 3, "absolute": ""}]),
        step(2, "core.1", "Approved", []), step(3, "core.1", "Timed out", [])]
    c, r = adm("PUT", f"/suite/api/studio/objects/{lim}", {"version": o["version"], "model": m}); check("a task with a deadline, an escalation and a time limit is saved", c == 200, r)
    n1 = adm("GET", f"/suite/api/studio/objects/{lim}")[1]["model"]["nodes"][1]
    check("and they read back", n1["notify"] and n1["deadline"] == {"amount": "2", "unit": "days", "absolute": ""} and n1["escalations"][0]["reassign"] == [{"kind": "user", "value": "ana"}] and n1["escalations"][0]["message"] == "Approve it please" and n1["exceptions"][0]["to"] == 3 and n1["exceptions"][0]["amounts"] == [["minutes", "0.3"]], n1)
    c, r = Screen(adm, kind="start", model=lim).send("Start"); assert c == 200, r
    t = [x for x in ben("GET", "/suite/api/tasks")[1] if x["name"] == "Approve"]
    check("the assignee's task shows when it's due", len(t) == 1 and t[0]["deadline"], t)
    check("and they're emailed about it", until(lambda: any(x["subject"] == "New task: Approve" and "ben@example.com" in x["to"] for x in adm("GET", "/suite/api/admin/outbox")[1]), 30))
    check("when it's left too long, it goes to someone else", until(lambda: any(x["name"] == "Approve" for x in ana("GET", "/suite/api/tasks")[1]), 40))
    check("and the first assignee no longer has it", not any(x["name"] == "Approve" for x in ben("GET", "/suite/api/tasks")[1]))
    check("before its deadline the lead gets a reminder", until(lambda: any(x["subject"] == "Reminder: Approve" and "lead@example.com" in x["to"] for x in adm("GET", "/suite/api/admin/outbox")[1]), 30))
    check("after its time limit the task closes and the process takes the other path", until(lambda: not any(x["name"] == "Approve" for x in ana("GET", "/suite/api/tasks")[1]), 40))

    section("Process reports")
    c, r = dee("POST", S + "objects", {"kind": "processReport", "name": "EQ Open Tasks", "app": mine}); check("a designer makes a process report", c == 200, r); rep = r.get("uuid")
    o = dee("GET", S + "objects/" + rep)[1]
    cols = [{"id": 0, "name": "Task", "expr": "tp!name"}, {"id": 1, "name": "Process", "expr": "pp!name"}, {"id": 2, "name": "Note", "expr": 'upper(pv!note)'}, {"id": 3, "name": "Task ID", "expr": "tp!id"}]
    c, r = dee("PUT", S + "objects/" + rep, {"version": o["version"], "report": {"columns": cols, "openOnly": True}}); check("and gives it columns", c == 200, r)
    check("kept in Appian's report form", "<reportData>" in adm.raw("GET", f"{S}objects/{rep}/xml")[1].decode() and "<expression>=upper(pv!note)</expression>" in adm.raw("GET", f"{S}objects/{rep}/xml")[1].decode())
    c, r = adm("POST", "/suite/api/studio/objects", {"kind": "processModel", "name": "EQ Review", "app": app}); assert c == 200, r
    rv = r["uuid"]; o = adm("GET", f"{S}objects/{rv}")[1]; m = o["model"]
    m["pvs"] = [{"name": "note", "type": "Text", "parameter": True, "required": False, "hidden": False, "value": "check the cables"}]
    m["nodes"] = [step(0, "core.0", "Start", [1]), step(1, "internal.17", "Review it", [2], assignees=[{"kind": "user", "value": "dee"}], form=form), step(2, "core.1", "End", [])]
    c, r = adm("PUT", f"{S}objects/{rv}", {"version": o["version"], "model": m}); assert c == 200, r
    c, r = adm("POST", f"{S}objects/{rv}/start", {"inputs": {}}); assert c == 200, r
    q = lambda flt: dee("POST", "/suite/api/studio/test", {"expression": f'a!queryProcessAnalytics(report: "{rep}", query: a!query({flt}pagingInfo: a!pagingInfo(1, 10, a!sortInfo("c3", false))))'})[1].get("value") or {}
    v = q('filter: a!queryFilter(field: "c0", operator: "=", value: "Review it"), ')
    check("a!queryProcessAnalytics lists the person's tasks with the report's columns", v.get("totalCount") == 1 and v["data"][0]["c1"] == "EQ Review" and v["data"][0]["c2"] == "CHECK THE CABLES", v)
    check("only theirs", all(x["c0"] != "Approve" for x in (q("") .get("data") or [])), q(""))
    eq("and filters on columns", q('filter: a!queryFilter(field: "c0", operator: "=", value: "Nothing like it"), ').get("totalCount"), 0)

    c, constant = dee("POST", S+"objects", {"kind":"constant","name":"EQ_MY_TASKS","type":"ProcessReport","value":["My Tasks"],"app":mine})
    check("make a My Tasks report constant", c == 200, constant)
    def my_tasks(client, status):
        return client("POST", S+"test", {"expression":f'a!queryProcessAnalytics(report:cons!EQ_MY_TASKS, contextProcessModels:"{rv}", query:a!query(filter:a!queryFilter(field:"c5",operator:"=",value:{status}),pagingInfo:a!pagingInfo(1,10,a!sortInfo("c2",false))))'},node=b)[1]
    personal = my_tasks(dee, 0)
    row = personal.get("value",{}).get("data",[{}])[0]
    check("My Tasks uses the pattern columns", row.get("c0")=="Review it" and row["c3"]=="EQ Review" and row["c5"]==0 and row["c2"] and row["dp0"] and "dee" in str(row["c8"]),personal)
    eq("My Tasks visible column order",[x["field"] for x in personal["value"]["columnConfigs"]],["c0","c3","c5","c8","c2"])
    active = dee("POST", S+"test", {"expression":f'a!queryProcessAnalytics(report:"SYSTEM_REPORT_ACTIVE_TASKS", contextProcessModels:"{rv}")'})[1]["value"]
    eq("built-in active tasks include the assignment",active["data"][0]["dp0"],row["dp0"])
    check("task report columns have drilldown metadata",all("configuredDrilldown" in col for col in active["columnConfigs"]))
    eq("accepted excludes assigned",my_tasks(dee,1)["value"]["totalCount"],0)
    pattern = (ROOT/"web/components.js").read_text().split("['Task Report',",1)[1].split("`")[1]
    preview = Screen(dee, kind="preview", expression=pattern)
    check("pattern links the task and user", "processTaskLink" in preview.text() and "userRecordLink" in preview.text() and "Review it" in preview.text(), preview.r)
    check("status control filters the grid",preview.send("Status",3)[0]==200 and "Review it" not in preview.text(),preview.ui)
    eq("health findings are private",dee("GET","/suite/api/admin/health")[0],403)
    assert sql(f"""update pp_process set started_at=now()-interval '31 days' where model='{rv}';
        insert into pp_process(model,model_version,name,status,pvs,state,initiator)
            select '{rv}',1,'risk fixture','active',jsonb_build_object('note',repeat('x',case when i=1 then 1048576 else 1 end)),'{{}}','dee'
            from generate_series(1,99) i;
        insert into pp_job(kind,payload,run_at,error) values ('email','{{"id":-27}}','infinity','fixture');
        insert into pp_outbox(id,recipients,subject,body) values (-27,'fixture','fixture','fixture')""")
    risks = adm("GET","/suite/api/admin/health")[1]["findings"]
    check("runtime risks have counts, links and advice",all(x["count"] and x["href"] and x["severity"] and x["advice"] for x in risks)
          and any(x["uuid"]==rv and x["check"]=="Active over 30 days" for x in risks)
          and any(x["check"]=="Outbox failures" for x in risks))
    counts = {x["check"]:x["count"] for x in risks if x["uuid"]==rv}
    eq("active threshold includes exactly 100",counts.get("Many active instances"),100)
    eq("large JSON detected before compression",counts.get("Large process variables"),1)
    assert sql("delete from pp_job where error='fixture'; delete from pp_outbox where id=-27; delete from pp_process where name='risk fixture'")
    assert "performance" not in preview.r
    c, rule = dee("POST", S+"objects", {"kind":"rule","name":"EQ_TaskCount","app":mine,"expression":'a!queryProcessAnalytics(report:"My Tasks").totalCount'})
    assert c == 200,rule
    measured = Screen(dee,kind="preview",performance=True,expression='a!textField(label:"Total",value:rule!EQ_TaskCount())')
    calls = measured.r["performance"]["calls"]
    eq("performance shows inclusive component, rule and query",[(x["kind"],x["depth"]) for x in calls],[("component",0),("rule",1),("query",2)])
    check("timings nest",calls[0]["ms"] >= calls[1]["ms"] >= calls[2]["ms"] >= 0,calls)
    code, quiet = dee("POST","/suite/api/event",{"screen":measured.r["screen"],"revision":0,"refresh":True,"performance":False})
    check("leaving Performance restores a plain render",code==200 and "performance" not in quiet and quiet["ui"]==measured.ui,quiet)
    assert sql(f"""with extra as (insert into pp_task(process,token,node,name,inputs)
        select id,100+i,1,'ZZ test '||i,'{{}}' from pp_process cross join generate_series(1,12) i where model='{rv}' returning id)
        insert into pp_task_assignee select id,'user','dee' from extra""")
    measured = Screen(dee,kind="preview",performance=True,expression=pattern)
    def grid_event(g):
        grid = find(measured.ui,labelled("Tasks"))
        code,r = dee("POST","/suite/api/event",{"screen":measured.r["screen"],"revision":measured.r["revision"],"id":grid["#id"],"grid":g},node=b)
        assert code==200,r
        measured.r.update(r)
        measured.ui = r["ui"]
        return find(measured.ui,labelled("Tasks"))
    page = grid_event({"start":11})
    check("second page of ten",page["startIndex"]==11 and page["batch"]==10 and page["totalCount"]>=13,page)
    page = grid_event({"sort":0,"asc":True})
    check("sort restarts the report",page["startIndex"]==1 and page["sort"]["key"]=="c0" and "Review it" in measured.text(),page)
    grid_event({"start":11})
    c,r = measured.send("Status",3)
    check("filter resets paging and profiles only the new render",c==200 and find(measured.ui,labelled("Tasks"))["startIndex"]==1 and sum(x["kind"]=="query" for x in r["performance"]["calls"])==1,r)
    assert sql(f"delete from pp_task where process in (select id from pp_process where model='{rv}') and name like 'ZZ test %'")
    c, result = adm("POST",S+"test",{"expression":f'a!queryProcessAnalytics(report:"My Tasks",contextUsers:"dee",contextProcessModels:"{rv}")'})
    eq("even an administrator sees only their own My Tasks",result["value"]["totalCount"],0)
    # Test the assignment union against a private task and a shared queue.
    group_api = "/suite/api/admin/groups/"
    team, other_team = [adm("POST", S+"objects", {"kind":"group", "name":n})[1]["uuid"] for n in ("Review team", "Other team")]
    assert adm("POST", group_api+team+"/members", {"id":"ben"})[0] == 200
    review_pid = int(sql_one(f"select id from pp_process where model='{rv}'"))
    assert sql(f"""with t as (insert into pp_task(process,token,node,name,inputs)
        values ({review_pid},1,1,'Private review','{{}}'), ({review_pid},2,1,'Team review','{{}}')
        returning id,name)
        insert into pp_task_assignee select id,case when name='Team review' then 'group' else 'user' end,
        case when name='Team review' then '{team}' else 'ben' end from t""")
    def tasks_for(client, context):
        return client("POST", S+"test", {"expression":f'a!queryProcessAnalytics(report:"{rep}", contextProcessModels: "{rv}", {context})'}, node=b)
    eq("context selects parent process of visible tasks",tasks_for(dee,f"contextProcessIds: {{{review_pid},{review_pid}}}")[1]["value"]["totalCount"],1)
    eq("context removes tasks for other processes",tasks_for(dee,f"contextProcessIds: {review_pid+1}")[1]["value"]["totalCount"],0)
    eq("bad context fails closed",tasks_for(dee,'contextProcessIds: "oops"')[0],400)
    def names_for(client, context):
        c, out = tasks_for(client, context)
        assert c == 200, out
        return sorted(row["c0"] for row in out["value"]["data"])
    user_ctx, group_ctx = 'contextUsers:"BEN"', f'contextGroups:"{team}"'
    supervisor = "/suite/api/admin/users/ben"
    try:
        eq("designer cannot select a colleague", tasks_for(dee, user_ctx)[0], 400)
        eq("designer cannot select a queue", tasks_for(dee, group_ctx)[0], 400)
        eq("administrator sees the selected user's shared and private tasks", names_for(adm, user_ctx), ["Private review", "Team review"])
        eq("group alone has no private tasks", names_for(adm, group_ctx), ["Team review"])
        assert adm("PUT", supervisor, {"supervisor":"dee"})[0] == 200
        eq("expression returns the assigned supervisor", adm("POST", S+"test", {"expression":'user(supervisor(userinfo:"ben"),"username")'})[1]["value"], "dee")
        eq("direct supervisor can select a report", names_for(dee, user_ctx), ["Private review", "Team review"])
        eq("a supervisor outside the queue's group can't see the queue", tasks_for(dee, group_ctx)[0], 400)
        eq("nor with a report alongside", tasks_for(dee, user_ctx+", "+group_ctx)[0], 400)
        eq("one unrelated user rejects the request", tasks_for(dee, 'contextUsers:{"ben","ana"}')[0], 400)
        eq("supervisor cannot see another queue", tasks_for(dee, f'contextGroups:"{other_team}"')[0], 400)
        eq("default still selects the supervisor's own tasks", names_for(dee, 'contextUsers:{}'), ["Review it"])
    finally:
        assert adm("PUT", supervisor, {"supervisor":""})[0] == 200
        assert sql(f"delete from pp_task where process={review_pid} and name in ('Team review','Private review')")
    eq("previous supervisor loses access immediately", tasks_for(dee, user_ctx)[0], 400)

    def save_report(settings):
        ver = dee("GET", S+"objects/"+rep)[1]["version"]
        return dee("PUT", S+"objects/"+rep, {"version":ver, "report":settings})[0]
    filters = [{"field":"c1","operator":"=","value":"EQ Review"}]
    eq("saved filter needs a column", save_report({"filters":[dict(filters[0], field="c9")]}), 400)
    eq("save a task filter", save_report({"filters":filters}), 200)
    eq("query cannot widen a saved task filter", q('filter: a!queryFilter(field:"c1",operator:"<>",value:"EQ Review"), ')["totalCount"], 0)
    pcols = [cols[1], cols[2], dict(cols[3], expr="pp!id", name="ID")]
    eq("switch to processes and keep filters", save_report({"columns":pcols, "processes":True}), 200)
    eq("task contexts cannot broaden process reports", tasks_for(adm, user_ctx)[0], 400)
    eq("task assignee cannot read another initiator's process", q("")["totalCount"], 0)
    report = lambda: adm("POST", S+"test", {"expression":f'a!queryProcessAnalytics(report: "{rep}")'}, node=b)[1]["value"]
    eq("process context cannot grant access",tasks_for(dee,f"contextProcessIds: {review_pid}")[1]["value"]["totalCount"],0)
    eq("process context narrows model",tasks_for(adm,f"contextProcessIds: {review_pid+1}")[1]["value"]["totalCount"],0)
    result = report()
    eq("one process with saved filters on another node", (result["totalCount"], result["data"][0]["c2"]), (1, "CHECK THE CABLES"))
    eq("process identifier matches pp!id", result["identifiers"], [result["data"][0]["c3"]])

    dates = dict(startedFrom="2025-12-31", startedTo="2025-12-31", completedFrom="2026-01-01", completedTo="2026-01-01")
    eq("reject reversed dates", save_report({"dates":dict(startedFrom="2026-01-01", startedTo="2025-12-31")}), 400)
    eq("reject completion dates with open only", save_report({"dates":dates}), 400)
    assert sql(f"""insert into pp_process(model,model_version,name,status,pvs,state,initiator,started_at,ended_at)
        select '{rv}',1,'Range fixture','completed',jsonb_build_object('number',n),'{{}}','admin',
        case when n=5003 then '2026-01-01 UTC' when n=1 then '2025-12-31 UTC' else '2025-12-31 23:59:59.999999 UTC' end::timestamptz,
        case when n=5004 then '2026-01-02 UTC' else '2026-01-01 18:00 UTC' end::timestamptz
        from generate_series(1,5004) n""")
    try:
        settings = dict(openOnly=False, dates=dates, columns=[dict(id=0,name="Number",expr="pv!number"), dict(id=1,name="Started",expr="pp!starttime")],
                        filters=[dict(field="c1",operator="<=",value="2025-12-31")])
        eq("save date ranges", save_report(settings), 200)
        eq("reload date ranges", adm("GET", S+"objects/"+rep, node=b)[1]["data"]["dates"], dates)
        def page(start, flt=""):
            return adm("POST", S+"test", {"expression":f'a!queryProcessAnalytics(report:"{rep}",query:a!query({flt}pagingInfo:a!pagingInfo({start}, 3, a!sortInfo("c0",true))))'}, node=b)[1]["value"]
        selection = 'selection:a!querySelection(a!queryColumn("c0","number")),'
        projected = page(5001,selection)
        eq("select report columns after global sort",projected["data"],[dict(number=5001),dict(number=5002)])
        summary = """aggregation:a!queryAggregation({
            a!queryAggregationColumn(field:"c1",isGrouping:true),
            a!queryAggregationColumn(field:"c0",alias:"n",aggregationFunction:"COUNT"),
            a!queryAggregationColumn(field:"c0",alias:"high",aggregationFunction:"MAX")}),"""
        report_groups = page(1,summary)
        eq("group across report chunks before paging", (report_groups["totalCount"],[(x["n"],x["high"]) for x in report_groups["data"]]), (2,[(1,1),(5001,5002)]))
        filtered = page(1,'filter:a!queryFilter("c0","<=",3),'+summary.replace('"MAX"','"SUM"'))
        eq("filter before report SUM",[x["high"] for x in filtered["data"]],[1,5])
        eq("late report page retains group count",page(3,summary)["totalCount"],2)
        v = page(5001)
        eq("both endpoints included and globally sorted beyond 5000", (v["totalCount"], [row["c0"] for row in v["data"]]), (5002, [5001,5002]))
        eq("oldest candidate survives query filtering", page(1, 'filter:a!queryFilter(field:"c0",operator:"=",value:1), ')["totalCount"], 1)
        eq("date between includes the last evening", page(1, 'filter:a!queryFilter(field:"c1",operator:"between",value:{date(2025,12,31),date(2025,12,31)}), ')["totalCount"], 5002)
    finally:
        assert sql("delete from pp_process where name='Range fixture'")
        assert save_report(dict(openOnly=True, dates={}, columns=pcols, filters=filters)) == 200

    section("Process model drafts")
    o = adm("GET", f"{S}objects/{rv}")[1]; v0 = o["version"]; dm = o["model"]; dm["nodes"][1]["name"] = "Review it again"
    c, r = adm("PUT", f"{S}objects/{rv}/draft", {"model": dm}); check("a designer saves a draft of a process model", c == 200, r)
    o = adm("GET", f"{S}objects/{rv}")[1]
    check("it isn't published", o["version"] == v0 and o["model"]["nodes"][1]["name"] == "Review it" and o["draft"]["base"] == v0, o.get("draft"))
    eq("and the draft is kept", adm("GET", f"{S}objects/{rv}/draft")[1]["model"]["nodes"][1]["name"], "Review it again")
    bad = json.loads(json.dumps(dm)); bad["nodes"][1]["outputs"] = [{"target": "pv!note", "expr": "1 +"}]
    eq("a draft that couldn't be published isn't saved", adm("PUT", f"{S}objects/{rv}/draft", {"model": bad})[0], 400)
    check("people who can't edit it can't save drafts", dee("PUT", f"{S}objects/{rv}/draft", {"model": dm})[0] in (403, 404))
    c, r = adm("PUT", f"{S}objects/{rv}", {"version": v0, "model": dm}); assert c == 200, r
    o = adm("GET", f"{S}objects/{rv}")[1]
    check("publishing it makes a version and clears the draft", o["version"] == v0 + 1 and "draft" not in o and adm("GET", f"{S}objects/{rv}/draft")[0] == 404, o.get("draft"))

    # Two people, one model: neither loses work to the other
    def named(n): m = json.loads(json.dumps(dm)); m["nodes"][1]["name"] = n; return m
    c, r1 = adm("PUT", f"{S}objects/{rv}/draft", {"model": named("Mine"), "base": v0, "draft": None}); eq("a draft remembers the version it began from", (c, r1.get("base")), (200, v0))
    c, r = adm("PUT", f"{S}objects/{rv}/draft", {"model": named("Theirs"), "base": v0 + 1, "draft": None}); check("saving over a draft you haven't seen is refused", c == 409 and "another draft" in r["error"], (c, r))
    c, r2 = adm("PUT", f"{S}objects/{rv}/draft", {"model": named("Mine again"), "base": v0, "draft": r1["at"]}); eq("saving your own again works", c, 200)
    c, r = adm("DELETE", f"{S}objects/{rv}/draft?draft=" + quote(r1["at"])); check("discarding a draft that was saved again since is refused", c == 409 and "another draft" in r["error"], (c, r))
    c, r = adm("PUT", f"{S}objects/{rv}", {"version": v0 + 1, "model": named("Published"), "draft": None}); assert c == 200, r
    eq("publishing without having seen the draft keeps it", adm("GET", f"{S}objects/{rv}/draft")[1]["model"]["nodes"][1]["name"], "Mine again")
    c, r = adm("PUT", f"{S}objects/{rv}", {"version": v0 + 2, "model": dm, "draft": r2["at"]}); assert c == 200, r
    eq("publishing the draft clears it", adm("GET", f"{S}objects/{rv}/draft")[0], 404)

    section("Members of applications")
    bag = adm("POST", S + "objects", {"kind": "application", "name": "Member Kit"})[1]["uuid"]
    parts = [adm("POST", S + "objects", {"kind": "rule", "name": n})[1]["uuid"] for n in ("MK_one", "MK_two")]
    def in_kit(): return sorted(o["uuid"] for o in adm("GET", f"{S}objects?app={bag}")[1] if o["uuid"] in parts)
    for p in parts: assert adm("POST", f"{S}apps/{bag}/members", {"uuid": p})[0] == 200
    eq("deleting an application", adm("DELETE", f"{S}objects/{bag}?force=1")[0], 200)
    eq("and restoring it brings back what Designer added", (adm("POST", f"{S}deleted/{bag}", {})[0], in_kit()), (200, sorted(parts)))
    eq("removing an object its definition lists", adm("POST", f"{S}apps/{bag}/members", {"uuid": parts[0], "remove": True})[0], 200)
    o = adm("GET", f"{S}objects/{bag}")[1]; c, r = adm("PUT", f"{S}objects/{bag}", {"version": o["version"], "change": {"description": "Changed"}})
    eq("lasts past the next save", (c, in_kit()), (200, [parts[1]]))
    for p in [bag, *parts]: adm("DELETE", f"{S}objects/{p}?force=1")

    section("Plug-in stand-ins")
    def rule(name, expr, params):
        c, r = adm("POST", S + "objects", {"kind": "rule", "name": name, "app": app}); assert c == 200, r
        c, r2 = adm("PUT", S + "objects/" + r["uuid"], {"version": 1, "change": {"expression": expr, "params": [{"name": n, "type": "xsd:int"} for n in params]}}); assert c == 200, r2
        return r["uuid"]
    stand, uses = rule("PLG_Add", "ri!a * 10 + ri!b", ["a", "b"]), rule("PLG_UsesPlugin", "acmeadd(ri!n, 5) & \"/\" & acmeadd(b: 1, a: 2)", ["n"])
    plugin_zip = TMP / "plugin.zip"
    c, data, _ = adm.raw("GET", S + "export/" + uses)
    assert c == 200, c
    plugin_zip.write_bytes(data)
    eq("check names the missing function once for its calling rule",
       [(g["uuid"], g["message"]) for g in check_package(plugin_zip)], [(uses, "uses acmeadd()")])
    run = lambda: adm("POST", f"{S}objects/{uses}/run", {"inputs": {"n": {"expr": "2", "type": "xsd:int"}}})
    c, r = run(); check("an unknown plug-in function stops with a message", c != 200 and "acmeadd" in json.dumps(r), r)
    need = adm("GET", "/suite/api/admin/plugins")[1]["needed"]
    check("the admin console lists the plug-in an application needs", any(x["name"] == "acmeadd" and "PLG_UsesPlugin" in x["usedBy"] for x in need), need)
    eq("designers can't add stand-ins", dee("POST", "/suite/api/admin/plugins", {"kind": "function", "name": "acmeadd", "target": stand})[0], 403)
    eq("a stand-in must be a rule that exists", adm("POST", "/suite/api/admin/plugins", {"kind": "function", "name": "acmeadd", "target": pm})[0], 400)
    eq("an administrator adds a stand-in", adm("POST", "/suite/api/admin/plugins", {"kind": "function", "name": "AcmeAdd", "target": stand})[0], 200)
    c, r = run(); check("the application runs it, with inputs in order or by name", c == 200 and r["value"] == "25/21", r)
    check("it no longer counts as needed", not any(x["name"] == "acmeadd" for x in adm("GET", "/suite/api/admin/plugins")[1]["needed"]))
    from star_plugin import stars
    endpoint = "/suite/api/admin/plugins/components"
    def install(who, data):
        return who("POST", endpoint, b'--up\r\nContent-Disposition: form-data; name="file"; filename="stars.zip"\r\n\r\n'+data+b'\r\n--up--\r\n',content_type="multipart/form-data; boundary=up")
    eq("designer cannot install a component",install(dee,stars())[0],403)
    c, error = install(adm,b"not a zip")
    check("invalid component explains ZIP format",c==400 and "ZIP" in str(error) and "Office" not in str(error),error)
    eq("administrator installs stars",install(adm,stars())[0],200)
    def renamed(name):
        src = zipfile.ZipFile(io.BytesIO(stars())); out = io.BytesIO()
        with zipfile.ZipFile(out, "w") as z:
            for i in src.infolist(): z.writestr(i.filename.replace("starRating/", name + "/"), src.read(i).replace(b'rule-name="starRating"', f'rule-name="{name}"'.encode()))
        return out.getvalue()
    for name in ("isUserMemberOfGroup", "user", "groupsForUser"):
        eq(f"a component can't take the name of the built-in {name}", install(adm, renamed(name))[0], 400)
    eq("removing a component that isn't there says so", adm("DELETE", endpoint + "/nothere")[0], 404)
    catalog = dee("GET",S+"plugins")[1]
    check("designer sees all three kinds without admin targets",any(k=="People Functions" for k,_ in catalog["builtins"]) and any(x["name"]=="starrating" for x in catalog["components"]) and {"name":"acmeadd","kind":"function"} in catalog["standins"],catalog)
    eq("basic user cannot read Designer catalog",ben("GET",S+"plugins")[0],403)
    expression = 'a!localVariables(local!stars: 1,a!starRating(maximum: 5, ratingValue: local!stars, ratingSaveInto: a!save(local!stars,save!value+1), private: "secret"))'
    rating = Screen(dee,kind="preview",expression=expression)
    assert rating.status==200, rating.r
    eq("only declared parameters reach the frame",json.loads(rating.ui["parameters"]),{"maximum":5,"rating":1})
    validated = Screen(dee,kind="preview",expression='{a!starRating(maximum:5,ratingValue:1),a!buttonWidget(label:"Check",validate:true)}')
    field, button = validated.ui
    def validate(messages):
        r = dee("POST","/suite/api/event",dict(screen=validated.r["screen"],revision=validated.r.get("revision",0),id=button["#id"],componentValidations=messages),node=b)[1]
        if "revision" in r: validated.r["revision"] = r["revision"]
        return r
    check("a component that hasn't reported (another tab or step) doesn't block",'ui' in validate({}))
    eq("component message blocks the save on another node",validate({field["#id"]:"Choose a rating"})["problems"][0]["message"],"Choose a rating")
    check("cleared component can pass validation","ui" in validate({field["#id"]:""}))
    path = "/suite/api/components/"+rating.ui["revision"]
    status,body,headers = dee.raw("GET",path,node=b)
    policy = headers.get("content-security-policy","")
    check("second node serves sandboxed component",status==200 and "sandbox allow-scripts;" in policy and "default-src 'none'" in policy and "allow-same-origin" not in policy and b"secret" not in body,policy)
    def rate(key,value):
        return dee("POST","/suite/api/event",{"screen":rating.r["screen"],"revision":rating.r.get("revision",0),"id":rating.ui["#id"],"parameter":key,"value":value})
    eq("input-only cannot be saved",rate("maximum",3)[0],400)
    eq("unknown output cannot be saved",rate("other",3)[0],400)
    eq("no typed references from frame",rate("rating",{"$obj":"document","id":"other"})[0],400)
    eq("output uses the normal save expression",json.loads(rate("rating",3)[1]["ui"]["parameters"])["rating"],4)
    eq("stale component event rejected",rate("rating",2)[0],409)
    eq("designer cannot remove a component",dee("DELETE",endpoint+"/starrating")[0],403)
    bad = io.BytesIO()
    with zipfile.ZipFile(io.BytesIO(stars())) as valid, zipfile.ZipFile(bad,"w") as archive:
        for entry in valid.namelist():
            data = valid.read(entry)
            if entry=="appian-component-plugin.xml":
                data = data.replace(b"</appian-component-plugin>",b'<component rule-name="broken" version="1"/></appian-component-plugin>')
            archive.writestr(entry,data)
    eq("invalid second component rejects package",install(adm,bad.getvalue())[0],400)
    eq("failed replacement keeps the old revision",dee.raw("GET",path)[0],200)
    eq("reinstall component",install(adm,stars())[0],200)
    eq("old frame revision cannot load replacement code",dee.raw("GET",path)[0],404)
    path = "/suite/api/components/"+Screen(dee,kind="preview",expression=expression).ui["revision"]
    eq("administrator removes component",adm("DELETE",endpoint+"/starrating")[0],200)
    eq("removed frame no longer served",dee.raw("GET",path)[0],404)
    # A plug-in smart service: the step's inputs become variables of the stand-in model, and its variables the step's results
    c, r = adm("POST", S + "objects", {"kind": "processModel", "name": "PLG Greeting stand-in", "app": app}); assert c == 200, r
    sm = r["uuid"]; o = adm("GET", S + "objects/" + sm)[1]; m = o["model"]
    m["pvs"] = [{"name": "Name", "type": "Text", "parameter": True, "required": False, "hidden": False, "value": None}, {"name": "Greeting", "type": "Text", "parameter": False, "required": False, "hidden": False, "value": None}]
    m["nodes"] = [step(0, "core.0", "Start", [1]), step(1, "internal.16", "Greet", [2], outputs=[{"target": "Greeting", "expr": '"Hello " & pv!Name'}]), step(2, "core.1", "End", [])]
    c, r = adm("PUT", S + "objects/" + sm, {"version": o["version"], "model": m}); assert c == 200, r
    c, r = adm("POST", S + "objects", {"kind": "processModel", "name": "PLG Uses a plug-in step", "app": app}); assert c == 200, r
    um = r["uuid"]; o = adm("GET", S + "objects/" + um)[1]; m = o["model"]
    m["pvs"] = [{"name": "msg", "type": "Text", "parameter": False, "required": False, "hidden": False, "value": None}]
    m["nodes"] = [step(0, "core.0", "Start", [1]), step(1, "Acme.Greeting", "Greet with a plug-in", [2], params=[P_("Name", '"Ana"')], outputs=[{"target": "msg", "expr": "ac!Greeting"}]), step(2, "core.1", "End", [])]
    c, r = adm("PUT", S + "objects/" + um, {"version": o["version"], "model": m}); assert c == 200, r
    c, r = adm("POST", f"{S}objects/{um}/start", {"inputs": {}}); assert c == 200, r
    eq("a plug-in step without a stand-in stops the process", adm("GET", f"{S}process/{r['id']}")[1]["status"], "paused")
    eq("an administrator adds a step stand-in", adm("POST", "/suite/api/admin/plugins", {"kind": "step", "name": "Acme.Greeting", "target": sm})[0], 200)
    c, r = adm("POST", f"{S}objects/{um}/start", {"inputs": {}}); assert c == 200, r
    p_ = adm("GET", f"{S}process/{r['id']}")[1]
    check("with one, the step runs and its results are saved", p_["status"] == "completed" and "Hello Ana" in json.dumps(p_), p_)
    eq("stand-ins can be removed", adm("DELETE", "/suite/api/admin/plugins/acmeadd")[0], 200)

    section("Document and folder steps")
    c, up = adm("POST", "/suite/api/documents", b'--up\r\nContent-Disposition: form-data; name="file"; filename="report.txt"\r\n\r\nfigures\r\n--up--\r\n', content_type="multipart/form-data; boundary=up"); assert c == 200, up
    doc = up[0]["id"]
    def model(name, pvs, nodes):
        c, r = adm("POST", S + "objects", {"kind": "processModel", "name": name, "app": app}); assert c == 200, r
        o = adm("GET", S + "objects/" + r["uuid"])[1]; m = o["model"]
        m["pvs"] = [{"name": n, "type": t, "parameter": True, "required": False, "hidden": False, "value": None} for n, t in pvs]; m["nodes"] = nodes
        c, x = adm("PUT", S + "objects/" + r["uuid"], {"version": o["version"], "model": m}); assert c == 200, x
        return r["uuid"]
    def started(model_id, inputs):
        c, r = adm("POST", f"{S}objects/{model_id}/start", {"inputs": inputs}); assert c == 200, r
        return adm("GET", f"{S}process/{r['id']}")[1]
    automatic = model("Report without tasks", [], [step(0, "core.0", "Start", [1]), step(1, "core.1", "End", [])])
    eq("process without tasks finishes", started(automatic, {})["status"], "completed")
    eq("save a process name filter", save_report({"filters":[dict(filters[0], value="Report without tasks")]}), 200)
    eq("open processes omit finished runs", report()["totalCount"], 0)
    eq("include finished processes", save_report({"openOnly":False}), 200)
    eq("reports include processes with no tasks", report()["totalCount"], 1)

    section("Event capture in imported Write Records nodes")
    def journal_type(name, fields):
        c,r = adm("POST", S+"objects", dict(kind="recordType",name=name,table=name.lower(),fields=[
            dict(name="id",type="Integer",key=True),*fields]))
        assert c==200,r
        return adm("GET", S+"objects/"+r["uuid"])[1]
    root = journal_type("JournalBatch",[dict(name="title",type="Text")])
    log = journal_type("JournalLine",[dict(name="batch",type="Integer"),dict(name="method",type="Integer"),
        dict(name="note",type="Text"),dict(name="author",type="Text")])
    rel = dict(name="lines",type="ONE_TO_MANY",target=log["uuid"],
        **{"from":root["data"]["fields"][0]["uuid"],"to":log["data"]["fields"][1]["uuid"]})
    path = S+"objects/"+root["uuid"]
    c,r = adm("PUT",path,dict(version=root["version"],lists=dict(relationships=[rel])))
    assert c==200,r
    current = adm("GET",path)[1]
    fields = current["data"]["fields"] + [dict(name="lineCount",type="Integer",custom=True,expr="""
        a!measure(function:"COUNT",field:'recordType!JournalBatch.relationships.lines.fields.id',
        filters:a!queryFilter(field:'recordType!JournalLine.fields.method',operator:"=",value:3))""")]
    c,r = adm("PUT",path,dict(version=current["version"],lists=dict(fields=fields)))
    assert c==200,r
    rel_id = current["data"]["relationships"][0]["uuid"]
    config = f"<recordEventsConfig><eventRelationshipUuid>{rel_id}</eventRelationshipUuid></recordEventsConfig>"
    package = io.BytesIO()
    with zipfile.ZipFile(package, "w") as z:
        uid = root["uuid"]
        xml = sql_one(f"select xml from pp_object where uuid='{uid}'")
        z.writestr(f"recordType/{uid}.xml",xml.replace("</recordType>",config+"</recordType>"))
    c,r = dev.form(DEP+"/deployments",meta,[("p.zip",package.getvalue())])
    assert c==200,r
    eq("import event relationship",wait_for(dev,"deployments",r["uuid"])["status"],"COMPLETED")
    def capture(name, column):
        return model(name,[],[step(0,"core.0","Start",[1]),
            step(1,"internal3.write_records_to_source","Add",[2],params=[
                P_("RecordType","'recordType!JournalBatch'"),P_("Records",'a!map(title:"Batch")'),
                P_("CaptureEvents","true()"),P_("AutomationType_uuid_"+column.replace("-","_"),'a!automationId("AI")')]),
            step(2,"core.1","End",[])])
    write = capture("Log batch",log["data"]["fields"][2]["uuid"])
    eq("parent and event created",started(write,{})["status"],"completed")
    eq("generated key links the event",sql_one("select method from appdata.journalline l join appdata.journalbatch b on b.id=l.batch"),"3")
    def count_lines():
        return adm("POST", S+"test",dict(expression="a!queryRecordType(recordType:'recordType!JournalBatch').data"))[1]["value"][0]["lineCount"]
    eq("filtered child count",count_lines(),1)
    assert sql("update appdata.journalline set method=2")
    eq("changing the child refreshes the count",count_lines(),0)
    bad = capture("Invalid event field",log["data"]["fields"][0]["uuid"])
    eq("cannot supply the event primary key",started(bad,{})["status"],"paused")
    eq("failed capture rolls back the parent",sql_one("select count(*) from appdata.journalbatch"),"1")

    def capture_many(name, notes):
        def field(role, index, expr):
            return P_(role+"_uuid_"+log["data"]["fields"][index]["uuid"].replace("-","_"),expr)
        pm = model(name,[],[step(0,"core.0","Start",[1]),
            step(1,"internal3.write_records_to_source","Add",[2],params=[
                P_("RecordType","'recordType!JournalBatch'"),P_("Records",'{a!map(title:"Red"),a!map(title:"Blue")}'),
                P_("CaptureEvents","true()"),field("AutomationType",2,"{3,4}"),
                field("Comment",3,notes),field("User",4,'"Jo"')]),
            step(2,"core.1","End",[])])
        return started(pm,{})["status"]
    eq("two events on each batch",capture_many("Pair events",'{"open","close"}'),"completed")
    eq("each generated key gets both events in order",sql_one("""
        select string_agg(b.title||l.method||l.note||l.author, ',' order by l.id)
        from appdata.journalline l join appdata.journalbatch b on b.id=l.batch where b.title <> 'Batch'"""),
        "Red3openJo,Red4closeJo,Blue3openJo,Blue4closeJo")
    eq("unequal lists pause the node",capture_many("Unequal events",'{"one","two","three"}'),"paused")
    assert sql("alter table appdata.journalline add constraint valid_note check (note <> 'blocked')")
    eq("second event fails",capture_many("Rejected event",'{"ok","blocked"}'),"paused")
    eq("neither failure leaves parents or partial events",sql_one("""
        select (select count(*) from appdata.journalbatch)||','||count(*) from appdata.journalline"""),"3,5")

    section("Image uploads into imported integer fields")
    journal_type("ImageCard",[dict(name="photo",type="Integer")])
    def save_photo(name, expr):
        pm = model(name,[],[step(0,"core.0","Start",[1]),
            step(1,"internal3.write_records_to_source","Save",[2],params=[
                P_("RecordType","'recordType!ImageCard'"),P_("Records",f"a!map(id:8,photo:{expr})")]),
            step(2,"core.1","End",[])])
        return started(pm,{})["status"]
    img = b"\x89PNG\r\n\x1a\nphoto"
    own_image = adm.upload("cover.png",img)
    other_image = ben.upload("private.png",img)
    eq("another uploader's image cannot be linked",save_photo("Wrong uploader",f'todocument("{other_image}")'),"paused")
    eq("link a typed upload",save_photo("Attach cover",f'todocument("{own_image}")'),"completed")
    number = sql_one("select photo from appdata.imagecard where id=8")
    assert number.isdigit(),number
    image_url = "/suite/api/record-images/"+number
    eq("retrieve the exact saved photo",adm.raw("GET",image_url)[1],img)
    eq("clear the image",save_photo("Clear cover","null"),"completed")
    eq("image link revoked",adm("GET",image_url)[0],404)
    eq("writing a number succeeds",save_photo("Numeric field",number),"completed")
    eq("a number alone cannot restore access",adm("GET",image_url)[0],404)
    # A second record type over the same table ends the link too
    c,twin = adm("POST",S+"objects",dict(kind="recordType",name="ImageCardTwin",table="imagecard",fields=[dict(name="id",type="Integer",key=True),dict(name="photo",type="Integer")])); assert c==200,twin
    def through_twin(name, expr):
        return started(model(name,[],[step(0,"core.0","Start",[1]),step(1,"internal3.write_records_to_source","Save",[2],params=[
            P_("RecordType","'recordType!ImageCardTwin'"),P_("Records",f"a!map(id:8,photo:{expr})")]),step(2,"core.1","End",[])]),{})["status"]
    eq("link a second upload",save_photo("Attach another cover",f'todocument("{adm.upload("cover2.png",img)}")'),"completed")
    number = sql_one("select photo from appdata.imagecard where id=8"); image_url = "/suite/api/record-images/"+number
    eq("retrieve the second photo",adm("GET",image_url)[0],200)
    eq("clear it through the other record type",through_twin("Clear through twin","null"),"completed")
    eq("write the old number back",save_photo("Old number",number),"completed")
    eq("the removed photo stays removed",adm("GET",image_url)[0],404)

    section("Event history that can't be read")
    history = lambda kind: Screen(adm,kind="preview",expression=f"""{{a!textField(label:"Still here",readOnly:true,value:"yes"),a!eventHistoryListField(eventData:{{a!eventData(
        recordType:'recordType!JournalLine',timestamp:now(),user:null,eventTypeName:{kind})}})}}""")
    shown = history('error("broken")')
    check("the rest of the screen stays","Still here" in json.dumps(shown.ui) and "unavailable" in json.dumps(shown.ui),shown.ui)

    exercise_imported_definitions(adm, dev)
    section("Table mappings from a customization file")
    xsd = """<xsd:schema xmlns:xsd="http://www.w3.org/2001/XMLSchema" targetNamespace="urn:test:shelf"><xsd:complexType name="Shelf_Item"><xsd:sequence><xsd:element name="id" nillable="true" type="xsd:int"/></xsd:sequence></xsd:complexType></xsd:schema>"""
    def ship(text, custom=None):
        buf = io.BytesIO()
        with zipfile.ZipFile(buf,"w") as z: z.writestr("datatype/shelf.xsd",text)
        files = [("p.zip",buf.getvalue())]+([("c.properties",custom.encode())] if custom else [])
        c,r = dev.form(DEP+"/deployments",{**meta,**({"customizationFileName":"c.properties"} if custom else {})},files); assert c==200,r
        return wait_for(dev,"deployments",r["uuid"])["status"]
    table = lambda: sql_one("select data->>'table' from pp_object where uuid='{urn:test:shelf}Shelf_Item'")
    setting = "datatype.{urn:test:shelf}Shelf_Item.TABLE="
    eq("import with a table mapping",ship(xsd,setting+"shelfitem\n"),"COMPLETED"); eq("the type is mapped",table(),"shelfitem")
    eq("import again without the file",ship(xsd),"COMPLETED"); eq("the mapping stays",table(),"shelfitem")
    exported = sql_one("select xml from pp_object where uuid='{urn:test:shelf}Shelf_Item'")
    eq("the same mapping on a mapped type",ship(exported,setting+"shelfitem\n"),"COMPLETED")
    check("a conflicting mapping is refused",ship(exported,setting+"other\n")!="COMPLETED"); eq("the old mapping stays",table(),"shelfitem")

    section("Preserve imported extensions on unchanged saves")
    for kind, props in [("datatype",dict(fields=[dict(name="id",type="Integer",key=True)])),
                        ("dataStore",{}),("portal",dict(url="empty-example"))]:
        code, made = adm("POST",S+"objects",dict(kind=kind,name="Sample_"+kind,app=app,**props))
        assert code==200,made
        uid = made["uuid"]
        # A vendor extension outside the model the editor understands.
        original = sql_one(f"select xml from pp_object where uuid='{uid}'")+"<!--keep me-->"
        original = re.sub(r"<versionUuid>[^<]+</versionUuid>", "<versionUuid>updated</versionUuid>",original)
        buf = io.BytesIO()
        with zipfile.ZipFile(buf,"w") as z:
            z.writestr(sql_one(f"select path from pp_object where uuid='{uid}'"),original)
        code, deployment = dev.form(DEP+"/deployments",meta,[("p.zip",buf.getvalue())])
        assert code==200,deployment
        wait_for(dev,"deployments",deployment["uuid"])
        url = S+"objects/"+enc(uid)
        obj = adm("GET",url)[1]
        before = sql_one(f"select xml from pp_object where uuid='{uid}'")
        check(kind+" extension imported","<!--keep me-->" in before)
        payload = dict(version=obj["version"],change=dict(name=obj["name"],description=obj["description"]))
        if kind=="portal": payload["portal"]=obj["data"]
        eq(kind+" saves",adm("PUT",url,payload)[0],200)
        eq(kind+" retains XML",sql_one(f"select xml from pp_object where uuid='{uid}'"),before)

    section("Incoming flows")
    for mode in ("all", "first", "each"):
        flow = model("JOIN " + mode, [], [
            step(0, "core.0", "Start", [1,2]), step(1, "internal.16", "Left", [3]), step(2, "internal.16", "Right", [3]),
            step(3, "core.3", "Join", [4], join=mode, defaultTo=4), step(4, "core.1", "End", [])])
        run = started(flow,{})
        eq("OR join " + mode, (run["status"],run["state"]["done"].get("4")), ("completed",2 if mode == "each" else 1))

    section("Message events")
    receiver = model("MSG Wait", [("ticket","Text"), ("answer","Text")], [
        step(0,"core.0","Start",[1]), step(1,"papillon.receive-message","Wait",[2],
            params=[P_("Correlation","pv!ticket")], outputs=[{"target":"answer","expr":"ac!Body"}]), step(2,"core.1","End",[])])
    sender = model("MSG Send", [("count","Integer")], [
        step(0,"core.0","Start",[1]), step(1,"papillon.send-message","Send",[2],
            params=[P_("ProcessModel",json.dumps(receiver)),P_("Correlation",'"A"'),P_("Body",'"from process"')],
            outputs=[{"target":"count","expr":"ac!Matched"}]), step(2,"core.1","End",[])])
    eq("no early delivery", started(sender,{})["variables"]["count"], 0)
    def listen(ticket):
        c, x = adm("POST", f"{S}objects/{receiver}/start", {"inputs":{"ticket":{"expr":json.dumps(ticket)}}})
        assert c == 200, x
        return lambda: adm("GET", f"{S}process/{x['id']}")[1]
    first, other, last = listen("A"), listen("B"), listen("A")
    eq("two matching listeners", started(sender,{})["variables"]["count"], 2)
    check("broadcast to active matches", until(lambda: first()["status"] == last()["status"] == "completed"))
    eq("message output", first()["variables"]["answer"], "from process")
    eq("different correlation still waiting", other()["status"], "active")
    expression = f'a!sendMessage(processModel: "{receiver}", correlation: "B", body: http!request.body, onSuccess: a!httpResponse(statusCode: 200, body: tostring(fv!matched)))'
    c, x = adm("POST", S+"objects", {"kind":"webApi", "app":app, "name":"MSG_Reply", "url":"msg-reply", "method":"POST", "expression":expression})
    assert c == 200, x
    eq("Web API queues reply", adm.raw("POST","/suite/webapi/msg-reply",b"from API")[:2], (200,b"1"))
    check("reply resumes the process", until(lambda: other()["variables"]["answer"] == "from API"))
    eq("completed listeners do not receive again", adm.raw("POST","/suite/webapi/msg-reply",b"again")[:2], (200,b"0"))
    incoming = model("MSG Incoming", [("answer","Text")], [
        step(0,"core.0","Start",[1],messageStart=True,messageFilter='and(ac!Correlation="B", ac!Body="take")',
             outputs=[{"target":"answer","expr":"ac!Body"}]), step(1,"core.1","End",[])])
    check("manual start cannot bypass filter", adm("POST", f"{S}objects/{incoming}/start", {"inputs":{}})[0] >= 400)
    def reply(model_id, name):
        c, x = adm("POST", S+"objects", {"kind":"webApi", "app":app, "name":"MSG_"+name, "url":"msg-"+name, "method":"POST", "expression":expression.replace(receiver, model_id)})
        assert c == 200, x
        return lambda body: adm.raw("POST","/suite/webapi/msg-"+name,body)[:2]
    send = reply(incoming, "incoming")
    eq("message start rejects a different body", send(b"skip"), (200,b"0"))
    eq("matching start", send(b"take"), (200,b"1"))
    eq("only matching message starts a process and maps body", sql_one(f"select status,pvs->>'answer' from pp_process where model='{incoming}'"), "completed|take")
    # One self-addressed model exercises depth and total fan-out independently.
    loop_id = model("MSG Loop", [], [step(0,"core.0","Start",[1]),step(1,"core.1","End",[])])
    path = S+"objects/"+loop_id
    obj = adm("GET",path)[1]
    def again(i, body, **opts):
        return step(i,"papillon.send-message","Send again",[i+1],params=[
            P_("ProcessModel",json.dumps(loop_id)),P_("Correlation",'"B"'),P_("Body",json.dumps(body))],**opts)
    obj["model"]["nodes"] = [
        step(0,"core.0","Deep",[1],messageStart=True,messageFilter='ac!Body="deep"'),
        again(1,"deep"),step(2,"core.1","End",[]),
        step(3,"core.0","Wide",[4],messageStart=True,messageFilter='ac!Body="wide"'),
        again(4,"leaf",multi={"kind":4,"expr":"200"}),step(5,"core.1","End",[]),
        step(6,"core.0","Leaf",[7],messageStart=True,messageFilter='ac!Body="leaf"'),step(7,"core.1","End",[])]
    c, saved = adm("PUT",path,dict(version=obj["version"],model=obj["model"]))
    assert c == 200, saved
    loop_send = reply(loop_id,"loop")
    for body, limit, reason in [(b"deep",10,"10 deep"),(b"wide",200,"200 processes")]:
        last_id = int(sql_one("select coalesce(max(id),0) from pp_process"))
        eq("accept first message "+reason,loop_send(body),(200,b"1"))
        created = f"from pp_process where model='{loop_id}' and id>{last_id}"
        eq("stop at "+reason,sql_one(f"select count(*),count(*) filter(where status='completed'),count(*) filter(where status='paused') {created}"),f"{limit}|{limit-1}|1")
        failure = sql_one(f"select state->'tokens'->0->>'message' {created} and status='paused'")
        check("report message limit "+reason,reason in failure,failure)
    eq("a fresh request can start again",loop_send(b"leaf"),(200,b"1"))
    eq("no queued self-deliveries",sql_one(f"select count(*) from pp_job j join pp_process p on p.id=(j.payload->>'process')::bigint where j.kind='message' and p.model='{loop_id}'"),"0")

    filtered = model("MSG Filtered", [("answer","Text")], [
        step(0,"core.0","Start",[1]),step(1,"papillon.receive-message","Wait",[2],
             params=[P_("Correlation",'"B"')],messageFilter='ac!Body=pv!answer'),step(2,"core.1","End",[])])
    started(filtered, {"answer":{"expr":'"yes"'}})
    send = reply(filtered, "filtered")
    eq("rejected message leaves subscription open", send(b"no"), (200,b"0"))
    eq("listener checks variables and body", send(b"yes"), (200,b"1"))
    rule = model("MSG Rule", [], [step(0,"core.0","Start",[1]), step(1,"core.7","Wait",[2],
        conditions=["false"], timers=[{"amounts":[["minutes","0.03"]],"to":None,"absolute":""}]), step(2,"core.1","End",[])])
    eq("false rule waits", started(rule,{})["status"], "active")
    check("timer can win against a rule", until(lambda: sql_one(f"select status from pp_process where model='{rule}'") == "completed"))
    section("Waiting to start, moving on early and priorities")
    later = model("PRI Later", [("ran","Text")], [step(0,"core.0","Start",[1]),step(1,"internal.16","Later",[2],
        timers=[{"amounts":[["hours","3"]],"to":None,"absolute":""}],outputs=[{"target":"ran","expr":'"yes"'}]),step(2,"core.1","End",[])])
    run = started(later,{}); eq("a step that starts later waits first",(run["status"],run["variables"]["ran"]),("active",None))
    late = f"kind='delay' and payload->>'process'=(select id::text from pp_process where model='{later}')"
    check("until its time",sql_one(f"select run_at > now()+interval '170 minutes' from pp_job where {late}")=="t")
    assert sql(f"update pp_job set run_at=now() where {late}")
    check("and then runs",until(lambda: sql_one(f"select status||(pvs->>'ran') from pp_process where model='{later}'")=="completedyes"))
    for fresh, want in [(False,"first"),(True,"second")]:
        ask = model("PRI Ask "+want, [("note","Text")], [step(0,"core.0","Start",[1]),step(1,"internal.17","PRI Ask "+want,[2],refresh=fresh,
            params=[dict(name="note",type="Text",expr="pv!note",value=None,saveTo="note",custom=True)],assignees=[{"kind":"user","value":"ben"}],
            form={"expression":'a!formLayout(contents:a!textField(label:"Note",value:ac!note,saveInto:ac!note),buttons:a!buttonLayout(primaryButtons:a!buttonWidget(label:"Done",submit:true)))',"interface":None,"inputs":[]}),
            step(2,"core.1","End",[])])
        started(ask,{"note":{"expr":'"first"'}})
        assert sql(f"""update pp_process set pvs='{{"note":"second"}}' where model='{ask}'""")
        s_ = Screen(ben,kind="task",id=next(t["id"] for t in ben("GET","/suite/api/tasks")[1] if t["name"]=="PRI Ask "+want))
        eq("starting values "+("follow the process" if fresh else "stay as they were"),find(s_.ui,labelled("Note"))["value"],want)
        s_.send("Note","typed"); eq("and typing stays",(s_.send("Done")[0],sql_one(f"select pvs->>'note' from pp_process where model='{ask}'")),(200,"typed"))
    votes = model("PRI Votes", [], [step(0,"core.0","Start",[1]),step(1,"internal.17","PRI Vote",[2],priority=0,
        form={"expression":'a!formLayout(label:tp!priority,instructions:pp!name & "/" & pp!priority & "/" & (year(pp!starttime) > 2000) & "/" & pm!name,buttons:a!buttonLayout(primaryButtons:a!buttonWidget(label:"Done",submit:true)))',"interface":None,"inputs":[]},
        multi={"kind":4,"expr":"3","after":"count","count":"2"},assignees=[{"kind":"user","value":"ben"}],
        escalations=[{"amounts":[["days","1"]],"reassign":[],"email":[],"message":"","priority":"low"}]),
        step(2,"internal.16","Count",[3]),step(3,"core.1","End",[])])
    started(votes,{})
    mine = lambda: [t for t in ben("GET","/suite/api/tasks")[1] if t["name"]=="PRI Vote"]
    eq("three high priority tasks",[t["priority"] for t in mine()],[0,0,0])
    passed_on = lambda: sql_one(f"select coalesce(state->'done'->>'2','0')||status from pp_process where model='{votes}'")
    first = Screen(ben,kind="task",id=mine()[0]["id"]); check("a form can show its priority","High" in first.text(),first.r)
    check("and its process", "PRI Votes/Normal/" in first.text() and "/PRI Votes" in first.text(), first.r)
    eq("one vote isn't enough",(first.send("Done")[0],passed_on()),(200,"0active"))
    eq("two are, and the third stays open",(Screen(ben,kind="task",id=mine()[0]["id"]).send("Done")[0],passed_on(),len(mine())),(200,"1active",1))
    assert sql(f"update pp_job set run_at=now() where kind='escalation' and payload->>'process'=(select id::text from pp_process where model='{votes}')")
    check("an escalation changes the priority",until(lambda: [t["priority"] for t in mine()]==[2]),mine())
    eq("the last one ends the process without moving on again",(Screen(ben,kind="task",id=mine()[0]["id"]).send("Done")[0],passed_on()),(200,"1completed"))
    poll = model("MSG Poll", [("approved","Boolean")], [step(0,"core.0","Start",[1]),
        step(1,"core.7","Rule",[2],conditions=["pv!approved"]),step(2,"core.1","End",[])])
    eq("rule event waits for a true condition", started(poll,{})["status"], "active")
    assert sql(f"""update pp_process set pvs='{{"approved":true}}' where model='{poll}';
        update pp_job set run_at=now() where kind='timer' and payload->>'process'=(select id::text from pp_process where model='{poll}')""")
    check("rule event rechecks on a later poll", until(lambda: sql_one(f"select status from pp_process where model='{poll}'") == "completed"))
    section("Absolute timers and synchronous subprocesses")
    start18 = step(0,"core.0","Start",[1])
    end18 = step(2,"core.1","End",[])
    def wait18(name, date):
        return model(name, [], [start18,step(1,"core.7","Wait",[2],timers=[dict(absolute=date,amounts=[],to=None)]),end18])
    c, rule18 = adm("POST",S+"objects",dict(kind="rule",name="A18_Tomorrow",app=app,expression="today()+1"))
    assert c == 200,rule18
    future = wait18("A18 Tomorrow","rule!A18_Tomorrow()")
    eq("date rule survives model save",adm("GET",S+"objects/"+future)[1]["model"]["nodes"][1]["timers"][0]["absolute"].lstrip("="),"rule!A18_Tomorrow()")
    started(future,{})
    pid18 = lambda m: sql_one(f"select max(id) from pp_process where model='{m}'")
    def cancel18(pid): return adm("POST",f"/suite/api/admin/processes/{pid}/cancel",{})[0]
    eq("date rule schedules midnight tomorrow",sql_one(f"select run_at at time zone 'UTC'=(now() at time zone 'UTC')::date+1 from pp_job where kind='timer' and payload->>'process'='{pid18(future)}'"),"t")
    eq("cancel a timer",cancel18(pid18(future)),200)
    eq("cancel removes pending timers",sql_one(f"select count(*) from pp_job where kind='timer' and payload->>'process'='{pid18(future)}'"),"0")
    eq("invalid timer pauses instead of firing immediately",started(wait18("A18 Bad date",'"bad date"'),{})["status"],"paused")
    child18 = model("A18 Child",[("input","Text"),("answer","Text")],[start18,
        step(1,"internal.17","A18 Review",[2],assignees=[dict(kind="user",value="ben")],
            outputs=[dict(target="answer",expr='upper(pv!input)')],
            escalations=[dict(amounts=[["days","1"]],reassign=[dict(kind="expression",value='"ana"')],email=[],message="")]),end18])
    parent18 = model("A18 Parent",[("result","Text")],[start18,step(1,"internal.38","Wait for child",[2],
        sub=dict(model=child18,asynchronous=False,inputs=[dict(target="input",expr='"mapped"')],outputs=[dict(target="result",expr="answer")])),end18])
    original = adm("GET",S+"objects/"+parent18)[1]
    original["model"]["nodes"][1]["sub"]["outputs"][0]["expr"] = "missing"
    c, error = adm("PUT",S+"objects/"+parent18,dict(version=original["version"],model=original["model"]))
    check("reject unknown child output before saving",c == 400 and "missing" in str(error),error)
    eq("parent waits for child",started(parent18,{})["status"],"active")
    def task18(who,label):
        return next(x["id"] for x in who("GET","/suite/api/tasks")[1] if x["name"]==label)
    stale18 = Screen(ben,kind="task",id=task18(ben,"A18 Review"))
    assert sql(f"update pp_job set run_at=now() where kind='escalation' and payload->>'process'='{pid18(child18)}'")
    check("expression escalation reassigns",until(lambda:any(x["name"]=="A18 Review" for x in ana("GET","/suite/api/tasks")[1])))
    check("original screen cannot submit after escalation",stale18.send("Done")[0] != 200)
    eq("new assignee finishes child",Screen(ana,kind="task",id=task18(ana,"A18 Review")).send("Done")[0],200)
    eq("output maps after a wait",sql_one(f"select status,pvs->>'result' from pp_process where id={pid18(parent18)}"),"completed|MAPPED")
    started(parent18,{})
    stale18 = Screen(ben,kind="task",id=task18(ben,"A18 Review"))
    eq("cancel waiting parent",cancel18(pid18(parent18)),200)
    eq("waiting child and task close together",sql_one(f"select p.status,t.status from pp_process p join pp_task t on t.process=p.id where p.id={pid18(child18)}"),"cancelled|cancelled")
    check("cancelled task screen cannot complete",stale18.send("Done")[0]!=200)
    started(parent18,{})
    racing = Screen(ben,kind="task",id=task18(ben,"A18 Review"))
    parent_id, child_id = pid18(parent18), pid18(child18)
    gate = Barrier(2)
    def race_cancel():
        gate.wait()
        return cancel18(parent_id)
    with ThreadPoolExecutor(2) as pool:
        pending = pool.submit(race_cancel)
        gate.wait()
        submitted = racing.send("Done")[0]
        cancelled = pending.result()
    states = sql_one(f"select p.status,c.status,t.status from pp_process p join pp_process c on c.parent=p.id join pp_task t on t.process=c.id where c.id={child_id}")
    check("cancel and child completion have one winner", (submitted,cancelled,states) in [
        (200,400,"completed|completed|completed"), (409,200,"cancelled|cancelled|cancelled")],(submitted,cancelled,states))
    started(parent18,{})
    parent_id, child_id = pid18(parent18), pid18(child18)
    eq("cancel only the child",cancel18(child_id),200)
    eq("its parent stops with an error instead of waiting for ever",sql_one(f"select status,state->'tokens'->0->>'state',state->'tokens'->0->>'message' from pp_process where id={parent_id}"),"paused|error|The subprocess A18 Child was cancelled")
    eq("and can start it again",adm("POST",f"/suite/api/admin/processes/{parent_id}/retry",{})[0],200)
    check("with a new child",pid18(child18)!=child_id and sql_one(f"select status from pp_process where id={parent_id}")=="active")
    cancel18(parent_id)
    exercise_activity_options(adm,ben,model,started,step,sql,sql_one,app)
    exercise_form_changes(adm,ben,app,model,started,step,sql,sql_one)
    exercise_process_races(adm,ben,b,model,started,step,P_)
    exercise_record_races(adm,b,model,step,P_)
    section("Waits that end")
    def sub18(**k): return dict(sub=dict(model=child18,asynchronous=False,inputs=[],outputs=[]),**k)
    soon = [dict(amounts=[["minutes","0.03"]],to=3,absolute="")]
    limited = model("A18 Limited",[("how","Text")],[start18,step(1,"internal.38","Child",[2],**sub18(exceptions=soon)),end18,
        step(3,"internal.16","Too late",[2],outputs=[dict(target="how",expr='"late"')])])
    started(limited,{}); late = pid18(child18)
    check("a subprocess that takes too long follows the exception flow",until(lambda:sql_one(f"select status,pvs->>'how' from pp_process where id={pid18(limited)}")=="completed|late"))
    eq("and is cancelled with its task",sql_one(f"select p.status,t.status from pp_process p join pp_task t on t.process=p.id where p.id={late}"),"cancelled|cancelled")
    unheard = model("A18 Unheard",[("how","Text")],[start18,step(1,"papillon.receive-message","Listen",[2],params=[P_("Correlation",'"never"')],exceptions=soon),end18,
        step(3,"internal.16","Too late",[2],outputs=[dict(target="how",expr='"late"')])])
    started(unheard,{})
    check("so does a message that never comes",until(lambda:sql_one(f"select status,pvs->>'how' from pp_process where id={pid18(unheard)}")=="completed|late"))
    stops = model("A18 Terminate",[],[step(0,"core.0","Start",[1,2]),step(1,"internal.38","Child",[3],**sub18()),
        step(2,"core.7","Soon",[3],timers=[dict(amounts=[["minutes","0.03"]],to=None,absolute="")]),step(3,"core.1","End",[],terminate=True)])
    started(stops,{}); left = pid18(child18)
    check("a terminating end closes the subprocess too",until(lambda:sql_one(f"select p.status||c.status||t.status from pp_process p join pp_process c on c.parent=p.id join pp_task t on t.process=c.id where c.id={left}")=="completedcancelledcancelled"))
    for how in ("Start Process","subprocess"):
        itself = model("A18 Itself "+how[0],[],[start18,end18]); at = S+"objects/"+itself; o = adm("GET",at)[1]
        again = step(1,"internal.38","Again",[2],sub=dict(model=itself,asynchronous=True,inputs=[],outputs=[])) if how=="subprocess" else step(1,"start-process-2","Again",[2],params=[P_("ProcessModel",json.dumps(itself))])
        o["model"]["nodes"] = [start18,again,end18]
        c, r = adm("PUT",at,dict(version=o["version"],model=o["model"])); assert c==200,r
        started(itself,{})
        eq("a process that starts itself stops: "+how,sql_one(f"select count(*),count(*) filter(where status='paused'),max(state->'tokens'->0->>'message') ~ 'starting itself' from pp_process where model='{itself}'"),"50|1|t")
    asker, answerer = (model("MSG "+n,[("answer","Text")],[start18,end18]) for n in ("Ask","Answer"))
    def rework(uid, nodes):
        o = adm("GET",S+"objects/"+uid)[1]; o["model"]["nodes"] = nodes
        c, r = adm("PUT",S+"objects/"+uid,dict(version=o["version"],model=o["model"])); assert c==200,r
    def send18(i, to, key, next_): return step(i,"papillon.send-message","Send",next_,params=[P_("ProcessModel",json.dumps(to)),P_("Correlation",json.dumps(key)),P_("Body",'"hello"')])
    hear = dict(params=[P_("Correlation",'"reply"')],outputs=[dict(target="answer",expr="ac!Body")])
    rework(answerer,[step(0,"core.0","Start",[1],messageStart=True,messageFilter='ac!Correlation="question"'),send18(1,asker,"reply",[2]),end18])
    rework(asker,[start18,send18(1,answerer,"question",[3]),end18,step(3,"papillon.receive-message","Hear",[2],**hear)])
    started(asker,{})
    check("an answer sent before the asker listens still arrives",until(lambda:sql_one(f"select status,pvs->>'answer' from pp_process where id={pid18(asker)}")=="completed|hello"))
    both = model("MSG Both",[("answer","Text")],[start18,end18])
    rework(both,[step(0,"core.0","Start",[3,1]),send18(1,both,"reply",[2]),end18,step(3,"papillon.receive-message","Hear",[2],**hear)])
    started(both,{})
    check("a message sent in the run that began the wait arrives",until(lambda:sql_one(f"select status,pvs->>'answer' from pp_process where id={pid18(both)}")=="completed|hello"))
    left = listen("LEFT"); assert sql(f"update pp_process set initiator='nobody-now' where id=(select max(id) from pp_process where model='{receiver}')")
    assert adm("POST",S+"test",{"expression":"1"})[0]==200
    assert adm.raw("POST","/suite/webapi/msg-reply",b"x")[0]==200
    to_left = model("MSG To left",[],[start18,send18(1,receiver,"LEFT",[2]),end18]); started(to_left,{})
    check("a message reaches a process whose starter has left",until(lambda:left()["status"]=="completed"))
    for m_, sync, heard in [(child18,"true","waits"),(child18,"false","done"),(answerer,"true","failed"),(stops,"true","waits")]:
        s_ = Screen(adm,kind="preview",expression=f"""a!localVariables(local!out,{{a!textField(label:"Out",value:local!out,readOnly:true),a!buttonWidget(label:"Go",saveInto:
            a!startProcess(processModel:"{m_}",processParameters:a!map(),isSynchronous:{sync},onSuccess:a!save(local!out,"done"),onIncomplete:a!save(local!out,"waits"),onError:a!save(local!out,"failed")))}})""")
        s_.send("Go"); eq(f"a synchronous start tells whether the process finished ({sync})",find(s_.ui,labelled("Out"))["value"],heard)
    for p_ in sql_one("select string_agg(id::text,',') from pp_process where parent is null and status='active' and model in ('%s','%s')"%(child18,stops)).split(","): cancel18(p_)
    section("Held email")
    assert sql("insert into pp_outbox(recipients,subject,body,status) values ('someone@example.org','Kept','x','held')")
    c, r = adm("POST","/suite/api/admin/outbox/send",{}); check("held mail needs a mail server first",c==409 and "smtp.host" in str(r),r)
    eq("only administrators send held mail",ben("POST","/suite/api/admin/outbox/send",{})[0],403)
    assert sql("insert into pp_job(kind,payload,run_at,attempts,error) values ('timer','{\"process\":0}','infinity',5,'gone')")
    check("run every job that gave up",adm("POST","/suite/api/admin/jobs/retry",{})[1].get("retried",0)>=1)
    check("and they run",until(lambda:sql_one("select count(*) from pp_job where run_at='infinity'")=="0"))
    assert sql("insert into pp_job(kind,payload,run_at,attempts,error) select 'message','{\"process\":0,\"token\":7}','infinity',5,'gone' from generate_series(1,2)")
    c, r = adm("POST","/suite/api/admin/jobs/retry",{}); check("two parked messages for one step go out as one",c==200 and r["retried"]==1,r)
    repeated18 = model("A18 Parallel",[],[start18,step(1,"internal.17","A18 Vote",[2],
        form=dict(expression='a!formLayout(label:"Vote for " & tp!instanceItem,buttons:a!buttonLayout(primaryButtons:a!buttonWidget(label:"Done",submit:true)))',interface=None,inputs=[]),
        multi=dict(kind=2,expr='a!groupMembers(getgroupbyname("EQ Approvers"))'),assignees=[dict(kind="expression",value="tp!instanceItem")]),end18])
    eq("one task per group member",started(repeated18,{})["status"],"active")
    eq("parallel assignments are separate",sql_one(f"select string_agg(a.id,',' order by a.id),count(distinct t.id) from pp_task t join pp_task_assignee a on a.task=t.id where t.process={pid18(repeated18)}"),"ben,zed|2")
    for who,status in [(ben,"active"),(zed,"completed")]:
        vote = Screen(who,kind="task",id=task18(who,"A18 Vote"))
        check("form sees its own group member","Vote for "+("ben" if who is ben else "zed") in vote.text(),vote.r)
        eq("complete independent vote",vote.send("Done")[0],200)
        eq("only last vote advances",sql_one(f"select status from pp_process where id={pid18(repeated18)}"),status)

    serial20 = model("A20 Sequential",[],[start18,step(1,"internal.17","A20 Serial",[2],
        multi=dict(kind=2,sequential=True,expr='{"ben","ana"}'),assignees=[dict(kind="expression",value="tp!instanceItem")]),end18])
    eq("sequential activity waits",started(serial20,{})["status"],"active")
    for who, expected in [(ben,"ben"),(ana,"ana")]:
        eq("only the current task is open",sql_one(f"select a.id from pp_task t join pp_task_assignee a on a.task=t.id where t.process={pid18(serial20)} and t.status='assigned'"),expected)
        eq("submit sequential task", Screen(who,kind="task",id=task18(who,"A20 Serial")).send("Done",node=b)[0],200)
    eq("sequential task batch ends once",sql_one(f"select status from pp_process where id={pid18(serial20)}"),"completed")

    def chain20(user):
        first = step(1,"internal.17","A20 First",[2],assignees=[dict(kind="user",value="ben")])
        script = step(2,"internal.16","Continue",[3])
        first["to"][0]["chained"] = script["to"][0]["chained"] = True
        mid = model("A20 Chain "+user,[],[start18,first,script,step(3,"internal.17","A20 Next",[4],assignees=[dict(kind="user",value=user)]),step(4,"core.1","End",[])])
        started(mid,{})
        code, response = Screen(ben,kind="task",id=task18(ben,"A20 First")).send("Done")
        assert code == 200 and response["done"],response
        who = ben if user == "ben" else ana
        task_id = task18(who,"A20 Next")
        eq("chain only to the submitter "+user,response.get("nextTask"),task_id if user == "ben" else None)
        eq("chained task remains a regular task",Screen(who,kind="task",id=task_id).send("Done")[0],200)
    chain20("ben")
    chain20("ana")

    ask = lambda label: {"expression":f'a!formLayout(contents:a!textField(label:"{label}",value:ac!note,saveInto:ac!note),buttons:a!buttonLayout(primaryButtons:a!buttonWidget(label:"Done",submit:true)))',"interface":None,"inputs":[]}
    def wizard(name, **first):
        note = lambda v: dict(params=[dict(name="note",type="Text",expr="",value=None,saveTo=v,custom=True)],assignees=[dict(kind="user",value="ben")])
        nodes = [step(0,"core.0","Start",[1]),step(1,"internal.17",name+" one",[2],form=ask("One"),**note("one"),**first),
            step(2,"internal.16","Count",[3],outputs=[dict(target="runs",expr="pv!runs + 1")]),step(3,"internal.17",name+" two",[4],form=ask("Two"),**note("two")),step(4,"core.1","End",[])]
        for x in nodes[:3]: x["to"][0]["chained"] = True
        mid = model(name,[("one","Text"),("two","Text"),("runs","Integer")],nodes)
        started(mid,{"runs":{"expr":"0"}})
        s = Screen(ben,kind="task",id=task18(ben,name+" one"))
        s.send("One","typed first")
        code, r = s.send("Done")
        assert code == 200 and r.get("nextTask"), r
        return mid, r["nextTask"]
    mid, two = wizard("Back Wizard",allowsBack=True)
    s = Screen(ben,kind="task",id=two)
    eq("the second form offers to go back", s.r["task"]["back"], True)
    check("not for someone else", ana("POST",f"/suite/api/tasks/{two}/back")[0] != 200)
    s.send("Two","left behind")
    codes = race(a,b,lambda node: ben("POST",f"/suite/api/tasks/{two}/back",node=node)[0])
    eq("going back works once", sorted(codes)[0], 200); check("and only once", sorted(codes)[1] != 200, codes)
    check("the form left behind is closed", s.send("Done")[0] != 200)
    one = task18(ben,"Back Wizard one"); s = Screen(ben,kind="task",id=one)
    eq("the first form is back with what was typed", (find(s.ui,labelled("One"))["value"],s.r["task"]["back"]), ("typed first",False))
    s.send("One","typed again"); code, r = s.send("Done"); eq("and leads on again", (code,bool(r.get("nextTask"))), (200,True))
    s = Screen(ben,kind="task",id=r["nextTask"]); s.send("Two","end"); eq("finish the wizard", s.send("Done")[0], 200)
    eq("the steps between ran again", sql_one(f"select status||' '||(pvs->>'one')||' '||(pvs->>'two')||' '||(pvs->>'runs') from pp_process where model='{mid}'"), "completed typed again end 2")
    mid, two = wizard("Forward Wizard")
    eq("no way back unless the step allows it", (Screen(ben,kind="task",id=two).r["task"]["back"],ben("POST",f"/suite/api/tasks/{two}/back")[0]), (False,409))

    # Three forms: the first for a group and after a wait, the second works its starting value out again each time
    note = lambda v, e="": dict(params=[dict(name="note",type="Text",expr=e,value=None,saveTo=v,custom=True)])
    nodes = [step(0,"core.0","Start",[1]),
        step(1,"internal.17","Trio one",[2],form=ask("One"),assignees=[dict(kind="group",value=groups["EQ Approvers"])],allowsBack=True,timers=[dict(amounts=[["minutes","0.01"]],to=None,absolute="")],**note("one")),
        step(2,"internal.17","Trio two",[3],form=ask("Two"),assignees=[dict(kind="user",value="ben")],allowsBack=True,refresh=True,**note("two",'"worked out"')),
        step(3,"internal.17","Trio three",[4],form=ask("Three"),assignees=[dict(kind="user",value="ben")],**note("three")),step(4,"core.1","End",[])]
    for x in nodes[:4]: x["to"][0]["chained"] = True
    mid = model("Trio",[("one","Text"),("two","Text"),("three","Text")],nodes); started(mid,{})
    first = until(lambda: next((x["id"] for x in ben("GET","/suite/api/tasks")[1] if x["name"]=="Trio one"),None))
    assert ben("POST",f"/suite/api/tasks/{first}/accept",{})[0] == 200
    def fill_in(id_,label,text):
        s = Screen(ben,kind="task",id=id_); s.send(label,text); code, r = s.send("Done"); assert code == 200, r; return r.get("nextTask")
    def step_back(id_,label):
        offered = Screen(ben,kind="task",id=id_).r["task"]["back"]; code, r = ben("POST",f"/suite/api/tasks/{id_}/back")
        assert offered and code == 200, (offered,code,r)
        return r["task"], find(Screen(ben,kind="task",id=r["task"]).ui,labelled(label))["value"]
    two = fill_in(first,"One","a"); three = fill_in(two,"Two","b")
    two, was = step_back(three,"Two"); eq("a value typed before isn't worked out again", was, "b")
    one, was = step_back(two,"One"); eq("two steps back, to a group's task that waited before it opened", was, "a")
    eq("which is theirs already", [x["name"] for x in ana("GET","/suite/api/tasks")[1] if x["name"].startswith("Trio")], [])
    three = fill_in(fill_in(one,"One","a2"),"Two","b2")
    two, was = step_back(three,"Two"); eq("and back again after going on", was, "b2")
    three = fill_in(two,"Two","b3")
    eq("somebody else's task offers no way back", (ben("POST",f"/suite/api/tasks/{three}/reassign",{"username":"ana"})[0],Screen(ana,kind="task",id=three).r["task"]["back"]), (200,False))
    s = Screen(ana,kind="task",id=three); s.send("Three","c"); eq("the last form ends it", s.send("Done")[0], 200)
    eq("with what was typed last", sql_one(f"select status||' '||(pvs->>'one')||' '||(pvs->>'two')||' '||(pvs->>'three') from pp_process where model='{mid}'"), "completed a2 b3 c")

    def gateway_chain(title,kind,take_left,mark_right,fork=False):
        def task(i,name,to):
            return step(i,"internal.17",name,to,assignees=[dict(kind="user",value="admin")])
        first = task(1,"Begin "+title,[2])
        gate = step(2,kind,"Choose",[3,4],rules=[dict(expr=json.dumps(take_left),to=3)],defaultTo=4)
        if fork: gate["rules"].append(dict(expr="true",to=4))
        left = step(3,"internal.16","Left",[5])
        right = step(4,"internal.16","Right",[5])
        for n in [first,gate,left,right]:
            for edge in n["to"]: edge["chained"] = edge["to"] != 4 or mark_right
        mid = model("Gateway "+title,[],[step(0,"core.0","Start",[1]),first,gate,left,right,task(5,"Finish "+title,[6]),step(6,"core.1","End",[])])
        started(mid,{})
        code, response = Screen(adm,kind="task",id=task18(adm,"Begin "+title)).send("Done")
        assert code == 200 and response["done"],response
        tasks = [x["id"] for x in adm("GET","/suite/api/tasks")[1] if x["name"]=="Finish "+title]
        eq(title+" task count",len(tasks),2 if fork else 1)
        eq(title+" next task",response.get("nextTask"),tasks[0] if not fork and (take_left or mark_right) else None)
        for task_id in tasks: assert Screen(adm,kind="task",id=task_id).send("Done")[0] == 200
    gateway_chain("XOR selected","core.4",True,False)
    gateway_chain("OR default","core.3",False,True)
    gateway_chain("XOR unmarked","core.4",False,False)
    gateway_chain("OR fork","core.3",True,True,True)

    def join_run(title, reachable):
        mid = model("Join "+title,[],[step(0,"core.0","Start",[1,2] if reachable else [1]),
            step(1,"internal.16","Ready",[3]),step(2,"internal.17","Second opinion",[3],assignees=[dict(kind="user",value="admin")]),
            step(3,"internal.16","Gather reviews",[4],join="all"),step(4,"core.1","End",[])])
        started(mid,{})
        return next(p for p in adm("GET",S+"monitor")[1]["processes"] if p["model"]==mid)
    waiting = join_run("possible",True)
    eq("a live task can still satisfy the join",waiting.get("stuck"),None)
    assert Screen(adm,kind="task",id=task18(adm,"Second opinion")).send("Done")[0] == 200
    blocked = join_run("impossible",False)
    check("monitor names the join and missing input","Gather reviews is waiting for Second opinion" in (blocked.get("stuck") or ""),blocked)
    eq("diagnosis keeps repair available",blocked["status"],"active")
    endpoint = f'/suite/api/processes/{blocked["id"]}/repair'
    revision = adm("GET",endpoint)[1]["revision"]
    eq("release blocked join",adm("POST",endpoint,dict(revision=revision,variables={},action="skip",joinNode=3))[0],200)
    released = next(p for p in adm("GET",S+"monitor")[1]["processes"] if p["id"]==blocked["id"])
    eq("clears warning after repair",(released["status"],released.get("stuck")),("completed",None))

    section("Upgrade running processes")
    flow = model("REV Waiting", [("result", "Text")], [step(0, "core.0", "Start", [1]),
        step(1, "internal.17", "Review revision", [2], assignees=[{"kind": "user", "value": "ben"}]), step(2, "core.1", "End", [])])
    def waiting():
        c, x = adm("POST", f"{S}objects/{flow}/start", {"inputs": {"result": {"expr": '"Original"'}}}); assert c == 200, x
        return x["id"], int(sql_one(f"select id from pp_task where process={x['id']}"))
    pid_new, task_new = waiting()
    pid_old, task_old = waiting()
    stale = Screen(ben, kind="task", id=task_new)
    path = S + "objects/" + flow
    rev = adm("GET", path)[1]
    v1, graph = rev["version"], rev["model"]
    def publish(graph, version):
        c, x = adm("PUT", path, {"version": version, "model": graph}); assert c == 200, x
        return adm("GET", path)[1]["version"]
    missing = json.loads(json.dumps(graph))
    missing["nodes"].pop(1)
    missing["nodes"][0]["to"][0]["to"] = 2
    v2 = publish(missing, v1)
    upgrade = f"/suite/api/admin/processes/{pid_new}/upgrade"
    eq("only admins upgrade", dee("POST", upgrade, {})[0], 403)
    c, x = adm("POST", upgrade, {})
    check("a missing waiting step is explained", c == 400 and "Review revision" in str(x), x)
    eq("failure leaves the version alone", sql_one(f"select model_version from pp_process where id={pid_new}"), str(v1))
    graph["nodes"][1]["to"][0]["to"] = 3
    graph["nodes"].append(step(3, "internal.16", "New path", [2], outputs=[{"target": "result", "expr": 'pv!result & " changed"'}]))
    v3 = publish(graph, v2)
    eq("a newer publication requires reconfirmation", adm("POST", upgrade + f"?version={v2}", {})[0], 409)
    for endpoint in ("admin/processes", "studio/monitor"):
        data = adm("GET", "/suite/api/" + endpoint)[1]
        row_ = next(x for x in (data if isinstance(data, list) else data["processes"]) if x["id"] == pid_new)
        eq(endpoint + " offers the upgrade", (row_["version"], row_["latest"]), (v1, v3))
    c, x = adm("POST", upgrade + f"?version={v3}", {}); eq("upgrade while waiting", (c, x.get("ok")), (200, True))
    eq("stale form must be reopened", stale.send("Done")[0], 409)
    for pid_, task_, result_ in [(pid_new, task_new, "Original changed"), (pid_old, task_old, "Original")]:
        eq("finish the existing task", Screen(ben, kind="task", id=task_).send("Done")[0], 200)
        run_ = adm("GET", f"{S}process/{pid_}")[1]
        eq("only the chosen process follows the new path", (run_["status"], run_["variables"]["result"]), ("completed", result_))
    eq("ended processes cannot upgrade", adm("POST", upgrade, {})[0], 400)

    section("Smart service outputs")
    worker = model("DOC Double", [("n","Integer")], [step(0,"core.0","Start",[1]),
        step(1,"internal.16","Double",[2],outputs=[dict(target="n",expr="pv!n*2")]),step(2,"core.1","End",[])])
    launch = model("DOC Launch", [("result","Integer"),("child","Integer")], [step(0,"core.0","Start",[1]),
        step(1,"appian.system.smart-services.start-process-2","Launch",[2],
             params=[P_("ProcessModel",f'"{worker}"'),P_("ProcessParameters","a!map(n:21)")],
             outputs=[dict(target="result",expr="ac!ProcessInfo.pv.n"),dict(target="child",expr="ac!ProcessId")]),
        step(2,"core.1","End",[])])
    launched = started(launch,{})["variables"]
    eq("start maps finished outputs",launched.get("result"),42)
    eq("start returns launched id",sql_one(f"select model from pp_process where id={launched.get('child') or 0}"),worker)
    notify = model("DOC Notify", [], [step(0,"core.0","Start",[1]),
        step(1,"internal3.sendemail3","Notify",[2],params=[P_("To",'"a@example.com"'),P_("CC",'{"b@example.com","A@example.com"}'),
            P_("Bcc",'{"b@example.com","hidden@example.com"}'),P_("Subject",'"DOC notice"'),P_("IsHTML","false"),P_("BodyText",'"Hello"')]),
        step(2,"core.1","End",[])])
    eq("enqueue email with copies",started(notify,{})["status"],"completed")
    eq("copies are separate and deduplicated",sql_one("select recipients||'/'||cc||'/'||bcc||'/'||html from pp_outbox where subject='DOC notice'"),
       "a@example.com/b@example.com/hidden@example.com/false")
    smuggled = model("DOC Smuggle", [], [step(0,"core.0","Start",[1]),
        step(1,"internal3.sendemail3","Notify",[2],params=[P_("To",'"a@example.com"'),P_("Bcc",'"x@example.com, y@example.com"'),
            P_("Subject",'"DOC smuggle"'),P_("IsHTML","false"),P_("BodyText",'"Hello"')]),
        step(2,"core.1","End",[])])
    started(smuggled,{})
    eq("one text address can't carry a list of recipients",sql_one("select count(*) from pp_outbox where subject='DOC smuggle'"),'0')
    center = model("DOC Repository", [("root","Folder")], [step(0,"core.0","Start",[1]),
        step(1,"papillon.create-knowledge-center","Repository",[2],params=[P_("Name",'"Reference"')],outputs=[dict(target="root",expr="ac!NewKnowledgeCenter")]),
        step(2,"internal.9","Child",[3],params=[P_("KnowledgeCenter","pv!root"),P_("FolderName",'"Guides"')]),step(3,"core.1","End",[])])
    eq("create knowledge center",started(center,{})["status"],"completed")
    eq("use knowledge center as parent",sql_one("select p.name from pp_folder f join pp_folder p on f.parent=p.id where f.name='Guides' and p.parent is null"),"Reference")

    filing = model("DOC File a report", [("doc", "Document"), ("f", "Folder")], [step(0, "core.0", "Start", [1]),
        step(1, "internal.9", "Make folder", [2], params=[P_("FolderName", '"Reports " & 2026')], outputs=[{"target": "f", "expr": "ac!NewFolder"}]),
        step(2, "internal2.movedocument", "File it", [3], params=[P_("Content", "pv!doc"), P_("Destination", "pv!f")]), step(3, "core.1", "End", [])])
    p_ = started(filing, {"doc": {"expr": f'todocument("{doc}")'}})
    check("a process makes a folder and moves a document into it", p_["status"] == "completed", p_)
    folder = sql_one(f"select folder from pp_document where id='{doc}'")
    check("the document is in the new folder", folder.startswith("f-") and sql_one(f"select name from pp_folder where id='{folder}'") == "Reports 2026", folder)
    listing = {"expression": f'getdocumentinternalidsfromfolder(tofolder("{folder}"))'}
    eq("Content Tools returns the filed document", adm("POST", S+"test", listing)[1]["value"], [doc])
    eq("Content Tools hides another user's folder", dee("POST", S+"test", listing)[1]["value"], [])
    eq("folder search ignores case",adm("POST",S+"test",{"expression":f'length(finddocumentsbyname(tofolder("{folder}"),"REPORT"))'})[1]["value"],1)
    eq("a non-matching document is omitted",adm("POST",S+"test",{"expression":f'length(finddocumentsbyname(tofolder("{folder}"),"other"))'})[1]["value"],0)
    assert sql(f"insert into pp_folder(id,name,parent,created_by) values ('stars-child','Year end','{folder}','admin'),('stars-deep','Archive','stars-child','admin')")
    eq("only direct child folders by default",adm("POST",S+"test",{"expression":f'length(getsubfoldersfromfolder(tofolder("{folder}")))'})[1]["value"],1)
    eq("recursive folder search",adm("POST",S+"test",{"expression":f'folder(findfoldersbyname(tofolder("{folder}"),"arch",true)[1],"name")'})[1]["value"],"Archive")
    assert sql(f"insert into pp_folder(id,name,created_by) values ('stars-shared','Shared','dee'); update pp_document set folder='stars-shared' where id='{doc}'")
    assert sql("insert into pp_folder(id,name,parent,created_by) values ('stars-public','Visible','stars-shared','admin'),('stars-nested','Nested','stars-public','admin')")
    for root,count in [("stars-shared",2),("stars-public",1),(folder,0)]:
        eq("runtime folders follow readable ancestors "+root,dee("POST",S+"test",{"expression":f'length(getsubfoldersfromfolder(tofolder("{root}"),true))'})[1]["value"],count)
    eq("owning a folder does not grant download access",dee("POST",S+"test",{"expression":'getdocumentsfromfolder(tofolder("stars-shared"))'})[1]["value"],[])
    assert sql(f"update pp_document set folder='{folder}' where id='{doc}'")
    tidy = model("DOC Tidy up", [("f", "Folder")], [step(0, "core.0", "Start", [1]), step(1, "internal2.deletefolder", "Delete it", [2], params=[P_("Content", "pv!f")]), step(2, "core.1", "End", [])])
    eq("a folder that isn't empty isn't deleted", started(tidy, {"f": {"expr": f'tofolder("{folder}")'}})["status"], "paused")
    tidy2 = model("DOC Tidy up fully", [("f", "Folder")], [step(0, "core.0", "Start", [1]), step(1, "internal2.deletefolder", "Delete it all", [2], params=[P_("Content", "pv!f"), P_("DeleteChildren", "true")]), step(2, "core.1", "End", [])])
    eq("with DeleteChildren it goes, with its documents", started(tidy2, {"f": {"expr": f'tofolder("{folder}")'}})["status"], "completed")
    eq("so the document is gone", adm.raw("GET", "/suite/api/documents/" + doc)[0], 404)

    section("Document generation")
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w") as z:
        z.writestr("word/document.xml", '<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>Hello {{na</w:t></w:r><w:r><w:t>me}}</w:t></w:r><w:r><w:txbxContent><w:p><w:r><w:t>Box ###name###</w:t></w:r></w:p></w:txbxContent></w:r></w:p></w:body></w:document>')
        z.writestr("word/header1.xml", '<w:hdr xmlns:w="urn:w"><w:p><w:r><w:t>{{na</w:t></w:r><w:r><w:t>me}}</w:t></w:r></w:p></w:hdr>')
        z.writestr("word/footer2.xml", '<w:ftr xmlns:w="urn:w"><w:p><w:r><w:t>###name###</w:t></w:r></w:p></w:ftr>')
        z.writestr("word/media/picture.png", b"image")
    template = adm.upload("letter.docx", buf.getvalue())
    def generate(ext, title, args):
        make = model("DOC "+title, [("file","Document")], [step(0,"core.0","Start",[1]),
            step(1,"papillon.generate-"+ext,"Generate",[2], params=[P_("Name", '"'+title+'"')]+args,
                outputs=[{"target":"file","expr":"ac!NewDocument"}]), step(2,"core.1","End",[])])
        return started(make,{})
    def generated(run):
        assert run["status"] == "completed", run
        file = run["variables"]["file"]
        eq("typed document output", file["$obj"], "document")
        path = "/suite/api/documents/"+file["id"]
        eq("generated file is private", ana2.raw("GET",path)[0],403)
        return adm.raw("GET",path,node=b)[1]
    args = [P_("Template", f'todocument("{template}")'), P_("Data", 'a!map(name: "A & <B>")')]
    import xml.etree.ElementTree as ET
    with zipfile.ZipFile(io.BytesIO(generated(generate("docx","Letter",args)))) as z:
        eq("Word merges runs and fills text boxes", "".join(ET.fromstring(z.read("word/document.xml")).itertext()), "Hello A & <B>Box A & <B>")
        for part in ["header1","footer2"]:
            eq("Word fills "+part, "".join(ET.fromstring(z.read("word/"+part+".xml")).itertext()), "A & <B>")
        eq("other Word parts survive", z.read("word/media/picture.png"), b"image")
    for title, params, want in [("Printed",args,"Hello A & <B>"), ("Snapshot",[P_("Interface",'a!formLayout(label: "Status", contents: {a!textField(value: "Sent"), a!textField(value: "Hidden", showWhen: false)})')],"Sent")]:
        pdf = generated(generate("pdf",title,params))
        check("PDF text "+title, pdf.startswith(b"%PDF-") and want.encode().hex().upper().encode() in pdf and b"48696464656E" not in pdf)
        if title == "Printed": check("Word PDF includes merged box text", b"Box A & <B>".hex().upper().encode() in pdf)
    text_id = adm.upload("letter.txt","For ###name### — €5".encode())
    text_pdf = generated(generate("pdf","Text letter",[P_("Template",f'todocument("{text_id}")'),args[1]]))
    assert adm("PUT","/suite/api/admin/settings/marking.text",{"value":"CUI"})[0]==200
    try:
        marked = generated(generate("pdf","Marked letter",[P_("Template",f'todocument("{text_id}")'),args[1]]))
        eq("a PDF prints the system marking at the top and bottom",(marked.count(b"<435549> Tj"),text_pdf.count(b"<435549> Tj")),(2,0))
    finally: adm("DELETE","/suite/api/admin/settings/marking.text")
    check("text template prints punctuation", "For A & <B> — €5".encode("cp1252").hex().upper().encode() in text_pdf)
    page_id = adm.upload("letter.html",b"<p>For {{name}}</p>")
    eq("text documents keep the template's words", generated(generate("text","Plain letter",[P_("Template",f'todocument("{text_id}")'),args[1]])), "For A & <B> — €5".encode())
    eq("HTML documents show data as text", generated(generate("text","Web letter",[P_("Template",f'todocument("{page_id}")'),args[1]])), b"<p>For A &amp; &lt;B&gt;</p>")
    before = sql_one("select count(*) from pp_document")
    eq("missing marker pauses",generate("docx","Incomplete",args[:1])["status"],"paused")
    eq("no partial document", sql_one("select count(*) from pp_document"), before)

    section("Incoming mail")
    from imap_fixture import inbox
    incoming = model("Mail Intake", [(k, "Text") for k in ("sender", "subject", "body")] + [("attachments", "Document?list")],
                     [step(0, "core.0", "Start", [1]), step(1, "core.1", "End", [])])
    o = adm("GET", S + "objects/" + incoming)[1]
    assert adm("PUT", S + "objects/" + incoming, {"version": o["version"], "roles": {"INITIATOR": {"users": ["ben"]}}})[0] == 200
    boxes = "/suite/api/admin/mailboxes"
    c, error = adm("POST",boxes,{})
    check("missing mailbox user names Run as",c==400 and "Run as" in str(error),error)
    eq("mailboxes are for administrators", dee("GET", boxes)[0], 403)
    cfg = dict(host="127.0.0.1", port=port(), username="testuser", password="wrong", tls=False,
               enabled=True, model=incoming, runAs="ben")
    eq("an administrator or designer can't be the mailbox's account", [adm("POST", boxes, dict(cfg, runAs=x))[0] for x in ("admin", "dee")], [400, 400])
    eq("remote mailboxes require TLS", adm("POST", boxes, dict(cfg, host="mail.example.org"))[0], 400)
    eq("reject a model missing mail parameters", adm("POST", boxes, dict(cfg, model=filing))[0], 400)
    with inbox(ENGINE, cfg["port"]) as send_mail:
        send_mail("Réparation", [("../report.bin", b"\x00\xff\n"), ("memo.txt", b"two")])
        c, out = adm("POST", boxes, cfg); assert c == 200, out
        box = boxes + "/" + out["id"]
        def status(): return adm("GET", boxes, node=b)[1]["mailboxes"][0]
        assert until(lambda: status()["error"]), status()
        check("wrong password reported without disclosing it", "sign-in" in status()["error"] and "wrong" not in str(status()), status())
        # Fail the actual process insert after storing the attachments, then request a retry from the other node.
        before_docs = sql_one("select count(*) from pp_document")
        assert sql(f"""create function mail_test() returns trigger language plpgsql as $$ begin
            if new.model='{incoming}' then raise exception 'full' using errcode='53100'; end if; return new; end $$;
            create trigger mail_test before insert on pp_process for each row execute function mail_test()""")
        assert adm("PUT", box, dict(cfg, password="testpass"))[0] == 200
        assert until(lambda: status()["error"]), status()
        eq("failed delivery leaves no documents or cursor", (sql_one("select count(*) from pp_document"), status()["lastUid"]), (before_docs, 0))
        assert sql("drop trigger mail_test on pp_process; drop function mail_test()")
        assert adm("PUT", box, dict(cfg, password=""), node=b)[0] == 200
        assert until(lambda: status()["checked"]), status()
        assert status()["lastUid"] and not status()["error"], status()
        check("the password is never returned", "testpass" not in str(status()) and "secret" not in status())
        def deliveries():
            return json.loads(sql_one(f"select coalesce(json_agg(pvs order by id),'[]') from pp_process where model='{incoming}' and status='completed' and initiator='ben'"))
        first, = deliveries()
        eq("decoded IMAP fields", (first["sender"], first["subject"], first["body"].splitlines()), ("ada@example.org", "Réparation", ["First line", "Résumé"]))
        docs = first["attachments"]
        eq("attachments are typed documents", [d["$obj"] for d in docs], ["document", "document"])
        eq("original attachment bytes", [adm.raw("GET", "/suite/api/documents/"+d["id"])[1] for d in docs], [b"\x00\xff\n", b"two"])
        eq("another user cannot read the mail", ana2.raw("GET", "/suite/api/documents/"+docs[0]["id"])[0], 403)
        send_mail("Next")
        assert adm("PUT", box, dict(cfg, password=""))[0] == 200
        assert until(lambda: status()["checked"]), status()
        eq("two engine nodes and a repoll keep one process per UID", [(p["subject"], len(p["attachments"])) for p in deliveries()], [("Réparation", 2), ("Next", 0)])
        eq("a sender list takes addresses and domains only", adm("PUT", box, dict(cfg, password="", senders="not an address"))[0], 400)
        send_mail("Third")
        seen = status()["lastUid"]
        assert adm("PUT", box, dict(cfg, password="", senders="other.org"))[0] == 200
        assert until(lambda: status()["checked"] and status()["lastUid"] > seen), status()
        eq("mail from senders not on the list is skipped", (status()["senders"], len(deliveries())), ("other.org", 2))
        assert adm("PUT", box, dict(cfg, password="", senders=""))[0] == 200
        assert sql("update pp_user set active=false where username='ben'")
        send_mail("Fourth"); seen = status()["lastUid"]
        assert until(lambda: status()["error"], 60), status()
        eq("with its account turned off, mail waits and the mailbox says so", (status()["lastUid"], len(deliveries())), (seen, 2))
        assert sql("update pp_user set active=true where username='ben'")
        check("and arrives once the account is back", until(lambda: [p["subject"] for p in deliveries()][2:] == ["Fourth"], 90), deliveries())
        eq("delete the mailbox", adm("DELETE", box)[0], 200)
        eq("no more polls", adm("GET", boxes)[1]["mailboxes"], [])

    section("User and group steps")
    people = model("USR Onboard", [("who", "User"), ("team", "Group")], [step(0, "core.0", "Start", [1]),
        step(1, "internal3.createGroup", "Make team", [5], params=[P_("Name", '"Night Shift"'), P_("Description", '"Made by a process"')], outputs=[{"target": "team", "expr": "ac!Group"}]),
        step(5, "internal3.createGroup", "Make leads", [2], params=[P_("Name", '"Night Shift Leads"'), P_("Description", '""'), P_("Parent_Group", "pv!team")]),
        step(2, "internal.adduser", "Add Zoe", [3], params=[P_("UserName", '"zoe"'), P_("FirstName", '"Zoe"'), P_("LastName", '"Kim"'), P_("Email", '"zoe@example.com"'), P_("Password", '"a long password 9"')], outputs=[{"target": "who", "expr": "ac!NewUsername"}]),
        step(3, "internal2.changeusertype", "Make admin", [4], params=[P_("User", "pv!who"), P_("UserType", "2")]),
        step(4, "core.1", "End", [])])
    p_ = started(people, {}); check("a process makes a group and a user, and changes the user's type", p_["status"] == "completed", p_)
    check("the group exists", any(g["name"] == "Night Shift" for g in adm("GET", "/suite/api/admin/groups")[1]))
    c, r = adm("POST", S + "objects", {"kind": "group", "name": "Night Shift Medics", "parent": next(g["uuid"] for g in adm("GET", "/suite/api/admin/groups")[1] if g["name"] == "Night Shift")}); check("Designer makes a group inside another", c == 200, r)
    check("so its members are members of the parent", "<parentUuid>" in adm.raw("GET", f"{S}objects/{r.get('uuid')}/xml")[1].decode() and any(m.get("group") and m.get("id") == r.get("uuid") for g in adm("GET", "/suite/api/admin/groups")[1] if g["name"] == "Night Shift" for m in g.get("members", [])), adm("GET", "/suite/api/admin/groups")[1][:3])
    eq("a group's parent must be a group", adm("POST", S + "objects", {"kind": "group", "name": "Odd Group", "parent": app})[0], 400)
    eq("only administrators make group types", dee("POST", S + "objects", {"kind": "groupType", "name": "Regions"})[0], 403)
    c, gt = adm("POST", S + "objects", {"kind": "groupType", "name": "Regions"}); check("an administrator makes a group type", c == 200, gt); gt = gt.get("uuid")
    v = adm("GET", S + "objects/" + gt)[1]["version"]
    adm("PUT", S + "objects/" + gt, {"version": v, "config": {"attributes": [{"name": "Manager", "type": "User"}, {"name": "Head count", "type": "Number (Integer)"}]}})
    eq("and gives it attributes", [a["name"] for a in adm("GET", S + "objects/" + gt)[1]["data"]["attributes"]], ["Manager", "Head count"])
    eq("attribute names are unique", adm("PUT", S + "objects/" + gt, {"version": v + 1, "config": {"attributes": [{"name": "A"}, {"name": "a"}]}})[0], 400)
    c, north = adm("POST", S + "objects", {"kind": "group", "name": "North Region", "groupType": gt}); check("a group is made with a type", c == 200 and adm("GET", S + "objects/" + north["uuid"])[1]["data"]["groupType"] == gt, north)
    north = north.get("uuid"); v = adm("GET", S + "objects/" + north)[1]["version"]
    eq("a number attribute must be a number", adm("PUT", S + "objects/" + north, {"version": v, "config": {"attributes": {"Head count": "many"}}})[0], 400)
    eq("an attribute the type lacks is refused", adm("PUT", S + "objects/" + north, {"version": v, "config": {"attributes": {"Colour": "red"}}})[0], 400)
    eq("the group's attributes are set", adm("PUT", S + "objects/" + north, {"version": v, "config": {"attributes": {"Manager": "admin", "Head count": "12"}}})[0], 200)
    eq("getgroupattribute() reads them", adm("POST", "/suite/api/studio/test", {"expression": f'getgroupattribute(togroup("{north}"), "head count") & "/" & getgroupattribute(togroup("{north}"), "Manager")'})[1].get("value"), "12/admin")
    eq("and is null for a missing one", adm("POST", "/suite/api/studio/test", {"expression": f'isnull(getgroupattribute(togroup("{north}"), "Colour"))'})[1].get("value"), True)
    xml = adm.raw("GET", f"{S}objects/{north}/xml")[1].decode()
    check("they are saved in the group's XML", f"<groupTypeUuid>{gt}</groupTypeUuid>" in xml and "<name>Head count</name>" in xml and "<value>12</value>" in xml, xml[:600])
    def attributes_step(title, attrs):
        group_ref = f'togroup("{north}")'
        return model("Region "+title,[("manager","Text")],[step(0,"core.0","Start",[1]),
            step(1,"internal2.setgroupattributes",title,[2],params=[P_("Group",group_ref),P_("Attributes",attrs)]),
            step(2,"internal.16","Read back",[3],outputs=[dict(target="manager",expr=f'getgroupattribute({group_ref},"Manager")')]),
            step(3,"core.1","End",[])])
    changed_group = started(attributes_step("Transfer",'a!map(manager:touser("dee"))'),{})
    eq("next step sees changed manager",changed_group["variables"].get("manager"),"dee")
    eq("unknown attribute fails the whole step",started(attributes_step("Invalid",'a!map(Manager:"admin",Colour:"red")'),{})["status"],"paused")
    eq("unmentioned attributes survive",adm("GET",S+"objects/"+north)[1]["data"]["attributes"],{"Manager":"dee","Head count":"12"})
    eq("restore manager",started(attributes_step("Restore",'a!map(Manager:"admin")'),{})["status"],"completed")
    eq("group XML round trip preserves settings",adm.raw("GET",f"{S}objects/{north}/xml")[1].decode(),xml)
    exercise_imported_tables(adm, dev)
    exercise_packaged_groups(adm, dee, pr, sql_one)
    child = adm("POST", S+"objects", {"kind":"group","name":"Field Survey"})[1]["uuid"]
    def include_group(parent, member):
        path = S+"objects/"+parent
        return adm("PUT", path, {"version":adm("GET", path)[1]["version"], "config":{"addSubgroup":member}})[0]
    eq("package an explicit subgroup", include_group(north, child), 200)
    changed = adm.raw("GET", f"{S}objects/{north}/xml")[1].decode()
    eq("a subgroup preserves the other group settings", changed.replace(f"<groups><groupUuid>{child}</groupUuid></groups>", "<groups/>"), xml)
    eq("no subgroup cycles", include_group(child, north), 400)
    eq("a subgroup can't be added twice", include_group(north, child), 400)
    assert sql(f"delete from pp_group_member where grp='{north}' and member='{child}'")
    eq("save an unrelated change", adm("PUT", S+"objects/"+north, {"version":adm("GET", S+"objects/"+north)[1]["version"], "change":{"description":"Everyone up north"}})[0], 200)
    eq("a member removed here stays removed", sql_one(f"select count(*) from pp_group_member where grp='{north}' and member='{child}'"), "0")
    eq("a group made with a parent is one of the parent's members", sql_one("select count(*) from pp_group_member m join pp_object p on p.uuid=m.grp join pp_object k on k.uuid=m.member where p.name='Night Shift' and k.name='Night Shift Leads' and m.is_group"), "1")
    zoe = next((u for u in adm("GET", "/suite/api/admin/users")[1] if u["username"] == "zoe"), None)
    check("the user exists as an administrator", zoe and zoe["role"] == "admin" and zoe["email"] == "zoe@example.com", zoe)
    check("and can sign in with the password", Client(a, "zoe", "a long password 9")("GET", "/suite/api/home")[0] == 200)
    def edit_zoe(kind, title, params):
        change = model("USR "+title, [], [step(0,"core.0","Start",[1]),
            step(1,"papillon."+kind,title,[2], params=[P_("User",'touser("zoe")')]+params), step(2,"core.1","End",[])])
        return started(change,{})["status"]
    team = P_("AddGroups",f'togroup("{r["uuid"]}")')
    membership = f"select count(*) from pp_group_member where member='zoe' and grp='{r['uuid']}'"
    eq("cannot edit another administrator",edit_zoe("update-user-profile","Administrator",[P_("Email",'"new@example.com"')]),"paused")
    eq("cannot change admin groups",edit_zoe("change-user-groups","Admin join",[team]),"paused")
    def account_step(title,kind,params,expected="paused"):
        mid = model("USR "+title,[],[step(0,"core.0","Start",[1]), step(1,kind,title,[2],params=params),step(2,"core.1","End",[])])
        eq(title,started(mid,{})["status"],expected)
    target = P_("User",'touser("ZOE")')
    account_step("cannot demote admin","internal2.changeusertype",[target,P_("UserType","1")])
    account_step("cannot disable admin","internal2.deactivateuser",[target])
    grp = P_("Group",team["expr"])
    account_step("cannot add admin in a batch","internal.19",[grp,P_("UsersAndGroups",'{touser("ben"),touser("ZOE")}')])
    eq("failed batch rolled back",sql_one(f"select count(*) from pp_group_member where grp='{r['uuid']}'"),"0")
    assert adm("POST",f"/suite/api/admin/groups/{r['uuid']}/members",{"id":"zoe"})[0] == 200
    account_step("cannot remove admin","papillon.remove-group-members",[grp,P_("UsersAndGroups",'touser("ZOE")')])
    parent = "SYSTEM_GROUP_ROLE_APPLICATION_USERS"
    nest = [P_("Group",f'togroup("{parent}")'),P_("UsersAndGroups",team["expr"])]
    edge = f"select count(*) from pp_group_member where grp='{parent}' and member='{r['uuid']}' and is_group"
    account_step("nest a group containing admin","internal.19",nest,"completed")
    eq("subgroup attached",sql_one(edge),"1")
    account_step("cannot nest groups in a cycle","internal.19",[grp,P_("UsersAndGroups",f'togroup("{parent}")')])
    account_step("cannot nest an unknown group","internal.19",[grp,P_("UsersAndGroups",'togroup("missing")')])
    account_step("detach a group containing admin","papillon.remove-group-members",nest,"completed")
    eq("subgroup detached",sql_one(edge),"0")
    account_step("cannot add missing user","internal.19",[grp,P_("UsersAndGroups",'touser("departed")')])
    assert sql(f"insert into pp_group_member values ('{r['uuid']}','departed',false)")
    stale = f"select count(*) from pp_group_member where grp='{r['uuid']}' and member='departed'"
    account_step("protect direct admin in mixed removal","papillon.remove-group-members",
        [grp,P_("UsersAndGroups",'{touser("departed"),touser("ZOE")}')])
    eq("rejected removal keeps stale member too",sql_one(stale),"1")
    account_step("remove member without account","papillon.remove-group-members",
        [grp,P_("UsersAndGroups",'touser("DEPARTED")')],"completed")
    eq("stale membership removed",sql_one(stale),"0")
    eq("admin membership kept",sql_one(membership),"1")
    eq("admin account kept",sql_one("select email,active,role from pp_user where username='zoe'"),"zoe@example.com|t|admin")
    assert adm("PUT","/suite/api/admin/users/zoe",{"role":"user"})[0] == 200
    eq("remove former admin",edit_zoe("change-user-groups","Remove former admin",[dict(team,name="RemoveGroups")]),"completed")
    eq("update a profile",edit_zoe("update-user-profile","Transfer",[P_("Email",'" "'),P_("Department",'"Dispatch"'),P_("Supervisor",'touser("admin")')]),"completed")
    eq("blank and omitted fields stay unchanged",sql_one("select department,supervisor,email,role from pp_user where username='zoe'"),"Dispatch|admin|zoe@example.com|user")
    eq("supervisor loop refused",edit_zoe("update-user-profile","Loop",[P_("Supervisor",'touser("zoe")')]),"paused")
    eq("bad group pauses the whole change",edit_zoe("change-user-groups","Unknown",[team,P_("RemoveGroups",'"missing"')]),"paused")
    eq("no partial membership",sql_one(membership),"0")
    eq("add membership",edit_zoe("change-user-groups","Join",[team]),"completed")
    eq("membership saved",sql_one(membership),"1")
    eq("remove membership",edit_zoe("change-user-groups","Leave",[dict(team,name="RemoveGroups")]),"completed")
    eq("membership removed",sql_one(membership),"0")
    eq("other memberships stay intact",sql_one("select grp from pp_group_member where member='zoe'"),"SYSTEM_GROUP_ROLE_APPLICATION_USERS")
    off = model("USR Offboard", [("who", "User")], [step(0, "core.0", "Start", [1]), step(1, "internal2.deactivateuser", "Deactivate", [2], params=[P_("User", "pv!who")]), step(2, "core.1", "End", [])])
    eq("a process deactivates a user", started(off, {"who": {"expr": 'touser("zoe")'}})["status"], "completed")
    check("who then can't sign in", next(u for u in adm("GET", "/suite/api/admin/users")[1] if u["username"] == "zoe")["active"] is False)
    eq("it can't deactivate whoever runs it", started(off, {"who": {"expr": 'touser("admin")'}})["status"], "paused")

    # SCIM below tests reactivation of a disabled administrator.
    assert adm("PUT","/suite/api/admin/users/zoe",{"role":"admin"})[0] == 200

    section("Group membership rules")
    users_url = "/suite/api/admin/users"
    groups_url = "/suite/api/admin/groups"
    medics = groups_url + "/" + r["uuid"]
    def rule(field, value): return adm("PUT", medics + "/rules", {"rules": [{"field": field, "value": value}]})[0]
    def roster(): return next(g for g in adm("GET", groups_url, node=b)[1] if g["name"] == "Night Shift Medics")["members"]
    eq("unknown fields are refused", rule("unknown", "sales"), 400)
    eq("rules on fields an identity provider may set are refused", rule("email", "kelly@example.com"), 400)
    eq("a department rule", rule("department", " Sales "), 200)
    eq("create a matching person", adm("POST", users_url, dict(username="kelly", department="sales", role="user"))[0], 200)
    eq("joins automatically", [(x["id"], x["byRule"]) for x in roster()], [("kelly", True)])
    eq("edit the profile", adm("PUT", users_url + "/kelly", {"department": "Delivery"})[0], 200)
    eq("no longer a match", roster(), [])
    eq("edit the rule", rule("department", "delivery"), 200)
    eq("matches again", [x["id"] for x in roster()], ["kelly"])
    eq("also add by hand", adm("POST", medics + "/members", {"id": "kelly"})[0], 200)
    eq("one person with both sources", [(x["direct"], x["byRule"]) for x in roster()], [(True, True)])
    eq("clear rules", adm("PUT", medics + "/rules", {"rules": []})[0], 200)
    eq("the direct assignment survives", [(x["id"], x["byRule"]) for x in roster()], [("kelly", False)])

    section("Remove Group Members")
    def group_members(gid):
        return sorted(m["id"] for g in adm("GET", "/suite/api/admin/groups")[1] if g["uuid"] == gid for m in g["members"])
    group, subgroup = [adm("POST", S+"objects", {"kind":"group", "name":n})[1]["uuid"] for n in ("Dispatch", "Runners")]
    roster_spec = dict(kind="group", name="Dispatch trainees", parent=group,
                       members=[dict(id="ben", group=False), dict(id=subgroup, group=True)])
    eq("designers cannot create a populated group", dee("POST", S+"objects", roster_spec)[0], 403)
    before = group_members(group)
    for bad in [dict(id="missing-person", group=False), dict(id="ben", group=True), dict(id=group, group=True)]:
        status, _ = adm("POST", S+"objects", dict(roster_spec, members=roster_spec["members"]+[bad]))
        check("reject invalid member", 400 <= status < 500, status)
        eq("failed creation leaves the parent unchanged", group_members(group), before)
    status, created = adm("POST", S+"objects", roster_spec)
    eq("retry the same group name", status, 200)
    eq("initial roster includes a user and a group", group_members(created["uuid"]), sorted(["ben", subgroup]))
    eq("parent contains the new group", group_members(group), [created["uuid"]])
    eq("admin console can still remove it", adm("POST", f"/suite/api/admin/groups/{group}/members",
       dict(id=created["uuid"], group=True, remove=True))[0], 200)
    for g, who_, is_group in [(group, "ana", False), (group, "ben", False), (group, subgroup, True), (subgroup, "ana", False)]:
        assert adm("POST", f"/suite/api/admin/groups/{g}/members", {"id":who_, "group":is_group})[0] == 200
    def remove_steps(members, target=group):
        return [step(0, "core.0", "Start", [1]), step(1, "papillon.remove-group-members", "Remove", [2], params=[
            dict(P_("UsersAndGroups", members), type="UserOrGroup?list"), dict(P_("Group", f'togroup("{target}")'), type="Group")]), step(2, "core.1", "End", [])]
    remove = model("USR Remove", [], remove_steps(f'{{touser("ana"),togroup("{subgroup}")}}'))
    eq("remove users and groups in one step", started(remove, {})["status"], "completed")
    eq("other direct memberships survive", group_members(group), ["ben"])
    eq("the nested group keeps its own members", group_members(subgroup), ["ana"])
    eq("removing absent members is safe", started(remove, {})["status"], "completed")
    assert rule("department", "delivery") == 200
    steps = remove_steps('touser("kelly")', medics.split("/")[-1])
    steps[1]["outputs"] = [{"target":"warning","expr":"ac!Warning"}, {"target":"remaining","expr":"length(ac!StillMembers)"}]
    direct = model("USR Remove direct assignment", [("warning","Text"),("remaining","Integer")], steps)
    run = started(direct, {})
    eq("remove a direct assignment that also matches a rule", run["status"], "completed")
    eq("step warns who remains through a rule", (run["variables"]["warning"],run["variables"]["remaining"]), ("Still in the group through a membership rule: kelly",1))
    eq("the rule still grants membership", [(x["id"], x["direct"], x["byRule"]) for x in roster()], [("kelly", False, True)])
    assert adm("PUT", medics + "/rules", {"rules":[]})[0] == 200

    eq("no warning after rule removal", started(direct, {})["variables"]["remaining"], 0)

    section("Feeds and News")
    c, r = adm("POST", S + "objects", {"kind": "tempoFeed", "name": "Request News", "app": app}); check("a feed is made", c == 200, r); fd = r.get("uuid")
    c, staff = adm("POST", S + "objects", {"kind": "group", "name": "News Readers"}); assert c == 200, staff
    for who_ in ("ana", "ben"): assert adm("POST", f"/suite/api/admin/groups/{staff['uuid']}/members", {"id": who_})[0] == 200
    o = adm("GET", S + "objects/" + fd)[1]; eq("its viewers are chosen", adm("PUT", S + "objects/" + fd, {"version": o["version"], "roles": {"viewer": {"groups": [staff["uuid"]]}}})[0], 200)
    c, r = adm("POST", S + "objects", {"kind": "constant", "name": "EQ_NEWS_FEED", "app": app, "type": "TempoFeed", "value": [fd]}); check("and a constant for it", c == 200, r)
    check("written the way Appian writes it", f'a:id="{fd}"' in adm.raw("GET", f"{S}objects/{r['uuid']}/xml")[1].decode())
    poster = model("EQ Announce", [("entry", "Text")], [step(0, "core.0", "Start", [1]),
        step(1, "appian.system.smart-services.post-custom-event-to-feed-5", "Announce", [2], params=[P_("FeedId", "cons!EQ_NEWS_FEED"), P_("Message", '"A new request came in: " & 42')], outputs=[{"target": "entry", "expr": "ac!EntryId"}]),
        step(2, "appian.system.smart-services.post-comment-to-feed-2", "Follow up", [3], params=[P_("EntryId", "pv!entry"), P_("Message", '"Approved"')]), step(3, "core.1", "End", [])])
    eq("a process posts an entry and a comment", started(poster, {})["status"], "completed")
    quiet = model("EQ Whisper", [], [step(0, "core.0", "Start", [1]), step(1, "appian.system.smart-services.post-custom-event-to-feed-5", "Whisper", [2], params=[P_("FeedId", "cons!EQ_NEWS_FEED"), P_("Message", '"Only for Ben"'), P_("Viewers", 'touser("ben")')]), step(2, "core.1", "End", [])])
    eq("and one only Ben should see", started(quiet, {})["status"], "completed")
    seen = lambda who: [e["message"] for e in who("GET", "/suite/api/news")[1]["entries"]]
    n = ben("GET", "/suite/api/news")[1]
    check("people who can see the feed see its news, newest first", seen(ben)[:2] == ["Only for Ben", "A new request came in: 42"], n)
    e1 = next(e for e in n["entries"] if e["message"].startswith("A new request"))
    check("with its comments", [c_["message"] for c_ in e1["comments"]] == ["Approved"], e1)
    check("an entry that names its viewers is hidden from others", "Only for Ben" not in seen(ana2) and "A new request came in: 42" in seen(ana2))
    check("someone who can't see the feed sees none of it", not any("request came in" in m_ for m_ in seen(zed)))
    eq("people comment", ana2("POST", f"/suite/api/news/{e1['id']}/comments", {"message": "Thanks!"})[0], 200)
    pid_ = next(e["id"] for e in n["entries"] if e["message"] == "Only for Ben")
    eq("but not on what they can't see", ana2("POST", f"/suite/api/news/{pid_}/comments", {"message": "hi"})[0], 404)
    rt_news = next(o["uuid"] for o in adm("GET", S + "objects")[1] if o["name"] == "EQ Request")
    key_news = sql_one("select min(id) from appdata.eq_request")
    post = dict(feed=fd, message="@BEN, @ben. @zed please check", tags=[dict(recordType=rt_news, identifier=key_news)])
    eq("people cannot post to hidden feeds", zed("POST", "/suite/api/news", post)[0], 404)
    eq("empty post rejected", ana2("POST", "/suite/api/news", dict(post, message="  "))[0], 400)
    eq("unknown record rejected", adm("POST", "/suite/api/news", dict(post, tags=[dict(recordType=rt_news, identifier=-1)]))[0], 400)
    c, posted = ana2("POST", "/suite/api/news", post)
    check("people post about a record", c == 200, posted)
    alerts = lambda who: who("GET", "/suite/api/home")[1]["mentions"]
    eq("hidden feed sends no visible notification", alerts(zed), [])
    eq("duplicate mentions notify once", len(alerts(ben)), 1)
    tagged = "/suite/api/news?type=" + rt_news + "&id="
    eq("tagged record has the post", [x["message"] for x in ben("GET", tagged + key_news)[1]["entries"]], [post["message"]])
    eq("other records do not", ben("GET", tagged + "0")[1]["entries"], [])
    tagger = model("EQ Tag", [], [step(0,"core.0","Start",[1]),
        step(1,"appian.system.smart-services.post-custom-event-to-feed-5","Post",[2],params=[
            P_("FeedId","cons!EQ_NEWS_FEED"), P_("Message",'"Process tag"'),
            P_("RecordTags", f"a!toRecordIdentifier(identifier: {key_news}, recordType: 'recordType!EQ Request')")]),
        step(2,"core.1","End",[])])
    eq("a process tags a record", started(tagger, {})["status"], "completed")
    eq("the process post joins the person’s post", [x["message"] for x in ben("GET", tagged + key_news)[1]["entries"]], ["Process tag",post["message"]])
    if alerts(ben):
        alert = alerts(ben)[0]
        ben("POST", f"/suite/api/mentions/{alert['id']}/dismiss", {})
        eq("dismissed across sessions", alerts(ben), [])
        ben("POST", f"/suite/api/news/{alert['entry']}/comments", {"message":"mail@ben @ana!"})
        eq("a comment notifies the author it mentions", len(alerts(ana2)), 1)
        eq("email is not a mention", alerts(ben), [])
    eq("nor on a feed hidden from them", zed("POST", f"/suite/api/news/{e1['id']}/comments", {"message": "hi"})[0], 404)
    o = adm("GET", S + "objects/" + fd)[1]
    c, r = adm("PUT", S + "objects/" + fd, {"version": o["version"], "change": {"fields": {"showInCatalog": "false"}}}); check("a feed can be left out of the list", c == 200 and not any(f["uuid"] == fd for f in ben("GET", "/suite/api/news")[1]["feeds"]), r)

    section("A designer's process can't borrow an administrator's rights")
    c, sand = dee("POST", "/suite/api/studio/apps", {"name": "Sandbox", "prefix": "SBX", "description": ""}); assert c == 200, sand
    section("Step run as")
    actor_id = dee("POST", S+"objects", {"kind":"processModel", "name":"SBX Actors", "app":sand["uuid"]})[1]["uuid"]
    actor_path = S+"objects/"+actor_id
    obj = dee("GET", actor_path)[1]
    graph = obj["model"]
    graph["pvs"] = [{"name":"actors", "type":"Text", "parameter":False, "required":False, "hidden":False, "value":None}]
    graph["nodes"] = [step(0,"core.0","Start",[1]),
        step(1,"internal.16","Designer",[2],runAsDesigner=True,outputs=[{"target":"actors", "expr":'loggedInUser() & "/" & pp!initiator'}]),
        step(2,"internal.16","Default",[3],outputs=[{"target":"actors", "expr":'pv!actors & "/" & loggedInUser()'}]),
        step(3,"core.1","End",[])]
    assert dee("PUT", actor_path, {"version":obj["version"], "model":graph})[0] == 200
    check("run as survives publication", adm("GET", actor_path)[1]["model"]["nodes"][1]["runAsDesigner"])
    actor_pid = adm("POST", actor_path+"/start", {"inputs":{}})[1]["id"]
    eq("step history shows who ran each script", [e["actor"] for e in adm("GET",S+"process/"+str(actor_pid))[1]["steps"] if e["node"] in (1,2)], ["dee","admin"])
    eq("designer affects one step and leaves the initiator alone", adm("GET", S+"process/"+str(actor_pid))[1]["variables"]["actors"], "dee/admin/admin")
    c, r = dee("POST", S+"objects", {"kind":"processModel", "name":"SBX Heard", "app":sand["uuid"]}); assert c == 200, r
    heard_id = r["uuid"]; o = adm("GET", S+"objects/"+heard_id)[1]
    o["model"]["nodes"] = [step(0,"core.0","Start",[1],messageStart=True,messageFilter='ac!Correlation="sbx"'),step(1,"core.1","End",[])]
    c, r = adm("PUT", S+"objects/"+heard_id, {"version":o["version"],"model":o["model"]}); assert c == 200, r
    o = dee("GET", actor_path)[1]; o["model"]["nodes"][1] = step(1,"papillon.send-message","Send",[2],runAsDesigner=True,params=[P_("ProcessModel",json.dumps(heard_id)),P_("Correlation",'"sbx"'),P_("Body",'"x"')])
    c, r = dee("PUT", actor_path, {"version":o["version"],"model":o["model"]}); assert c == 200, r
    assert adm("POST", actor_path+"/start", {"inputs":{}})[0] == 200
    eq("a message sent as the designer starts a process for whoever ran the step", sql_one(f"select initiator from pp_process where model='{heard_id}'"), "admin")
    c, r = dee("POST", S+"objects", dict(kind="recordType",name="SBX Badge",app=sand["uuid"],table="sbx_badge",fields=[dict(name="id",type="Integer",key=True),dict(name="photo",type="Integer")])); assert c==200, r
    def badge(doc):
        obj = dee("GET", actor_path)[1]; graph = obj["model"]
        graph["pvs"] = [{"name":"photo", "type":"Document", "parameter":True, "required":False, "hidden":False, "value":None}]
        graph["nodes"] = [step(0,"core.0","Start",[1]),step(1,"internal3.write_records_to_source","Save",[2],runAsDesigner=True,params=[
            P_("RecordType","'recordType!SBX Badge'"),P_("Records","a!map(id:1,photo:pv!photo)")]),step(2,"core.1","End",[])]
        c, x = dee("PUT", actor_path, {"version":obj["version"], "model":graph}); assert c==200, x
        c, x = adm("POST", actor_path+"/start", {"inputs":{"photo":doc}}); assert c==200, x
        return adm("GET", S+"process/"+str(x["id"]))[1]["status"]
    photo = b"\x89PNG\r\n\x1a\nbadge"
    eq("a step run as the designer saves the initiator's photo", badge(adm.upload("badge.png",photo)), "completed")
    badge(ben.upload("bens.png",photo))
    eq("but nobody else's", sql_one("select coalesce(photo::text,'none') from appdata.sbx_badge"), "none")

    def dee_model(name, nodes, saved_by=dee):
        c, r = dee("POST", S + "objects", {"kind": "processModel", "name": name, "app": sand["uuid"]}); assert c == 200, r
        o = dee("GET", S + "objects/" + r["uuid"])[1]; m = o["model"]; m["pvs"] = []; m["nodes"] = nodes
        c, x = saved_by("PUT", S + "objects/" + r["uuid"], {"version": o["version"], "model": m}); assert c == 200, x
        c, r2 = dee("POST", f"{S}objects/{r['uuid']}/start", {"inputs": {}}); assert c == 200, r2
        return r2["id"]
    admins = next(g for g in adm("GET", "/suite/api/admin/groups")[1] if "Administrators" in g["name"])
    pid = dee_model("SBX Promote", [step(0, "core.0", "Start", [1]), step(1, "internal2.changeusertype", "Promote", [2], params=[P_("User", 'touser("ben")'), P_("UserType", "2")]), step(2, "core.1", "End", [])])
    eq("a designer's process can't make someone an administrator", adm("GET", f"{S}process/{pid}")[1]["status"], "paused")
    adm("POST", f"/suite/api/admin/processes/{pid}/retry", {})
    check("not even when an administrator retries it", adm("GET", f"{S}process/{pid}")[1]["status"] == "paused" and next(u for u in adm("GET", "/suite/api/admin/users")[1] if u["username"] == "ben")["role"] == "user")
    pid = dee_model("SBX Remove", remove_steps('touser("ben")'))
    adm("POST", f"/suite/api/admin/processes/{pid}/retry", {})
    check("a designer cannot remove members even on admin retry", adm("GET", f"{S}process/{pid}")[1]["status"] == "paused" and group_members(group) == ["ben"])
    pid = dee_model("SBX Join", [step(0, "core.0", "Start", [1]), step(1, "internal.19", "Join", [2], params=[P_("Group", f'togroup("{admins["uuid"]}")'), P_("UsersAndGroups", 'touser("dee")')]), step(2, "core.1", "End", [])])
    adm("POST", f"/suite/api/admin/processes/{pid}/retry", {})
    check("nor add its designer to an administrators group", "dee" not in [m["id"] for m in next(g for g in adm("GET", "/suite/api/admin/groups")[1] if g["uuid"] == admins["uuid"])["members"]])
    c, up = adm("POST", "/suite/api/documents", b'--up\r\nContent-Disposition: form-data; name="file"; filename="pay.txt"\r\n\r\nsalaries\r\n--up--\r\n', content_type="multipart/form-data; boundary=up"); assert c == 200, up
    pid = dee_model("SBX Print", [step(0,"core.0","Start",[1]),step(1,"papillon.generate-pdf","Print",[2],
        params=[P_("Template",f'todocument("{up[0]["id"]}")'),P_("Name",'"Pay report"')]), step(2,"core.1","End",[])])
    eq("private template refused",adm("GET",f"{S}process/{pid}")[1]["status"],"paused")
    own_doc = dee.upload("own.txt",b"Mine")
    pid = dee_model("SBX Change region",[step(0,"core.0","Start",[1]),
        step(1,"internal2.setgroupattributes","Transfer",[2],params=[P_("Group",f'togroup("{north}")'),P_("Attributes",'a!map(Manager:"dee")')]),
        step(2,"core.1","End",[])])
    eq("designer cannot set group attributes",adm("GET",f"{S}process/{pid}")[1]["status"],"paused")
    def send_files(title, documents, reply='"help@example.org"'):
        pid = dee_model("SBX "+title, [step(0,"core.0","Start",[1]),
            step(1,"internal3.sendemail3","Send",[2],params=[P_("To",'"one@example.org"'),P_("Subject",f'"{title}"'),
                P_("ReplyTo",reply),P_("Attachments",documents)]),step(2,"core.1","End",[])])
        return adm("GET",f"{S}process/{pid}")[1]["status"]
    mine = f'todocument("{own_doc}")'
    extra = dee.upload("second.txt",b"Two")
    eq("one attached document",send_files("One file",mine),"completed")
    eq("two attached documents",send_files("Two files",f'{{{mine},todocument("{extra}")}}'),"completed")
    eq("private second attachment blocks delivery",send_files("Denied file",f'{{{mine},todocument("{up[0]["id"]}")}}'),"paused")
    eq("line break in Reply-To blocks delivery",send_files("Bad reply",mine,'"me@example.org" & char(10)'),"paused")
    eq("no partial mail",sql_one("select count(*) from pp_outbox where subject in ('Denied file','Bad reply')"),"0")
    eq("reply and ordered snapshots",sql_one("""select reply_to||'/'||string_agg(a.name||'='||convert_from(a.bytes,'UTF8'),',' order by position)
        from pp_outbox o join pp_mail_attachment a on o.id=a.mail where subject='Two files' group by reply_to"""),"help@example.org/own.txt=Mine,second.txt=Two")
    def document_step(title, action, key):
        param = "Content" if action == "delete" else "Document"
        pid = dee_model("SBX "+title, [step(0,"core.0","Start",[1]),
            step(1,"internal2."+action+"document",title,[2],params=[P_(param,f'todocument("{key}")')]),step(2,"core.1","End",[])])
        return adm("GET",f"{S}process/{pid}")[1]["status"]
    def package_lock(action):
        mid = model("Package "+action,[],[step(0,"core.0","Start",[1]),
            step(1,"internal2."+action+"document",action,[2],params=[P_("Document",f'todocument("{logo}")')]),
            step(2,"core.1","End",[])])
        return started(mid,{})["status"]
    eq("lock a package document",package_lock("lock"),"completed")
    eq("another designer cannot unlock",document_step("Foreign release","unlock",logo),"paused")
    eq("package lock prevents replacement",version(adm,logo_url,"logo.png",b"new",3)[0],409)
    eq("package lock prevents forced deletion",adm("DELETE",S+"objects/"+logo+"?force=1")[0],409)
    eq("release package document",package_lock("unlock"),"completed")
    file_path = "/suite/api/documents/"+extra
    eq("cannot lock another upload",document_step("Foreign lock","lock",up[0]["id"]),"paused")
    eq("uploader locks document",document_step("Hold","lock",extra),"completed")
    eq("admin replacement blocked",version(adm,file_path,"second.txt",b"Changed")[0],409)
    eq("owner deletion blocked",document_step("Delete held","delete",extra),"paused")
    eq("locked bytes stay readable",dee.raw("GET",file_path)[1],b"Two")
    eq("a locked file can still move to other storage",sql_one(f"with moved as (update pp_document set bytes=bytes,object_key=object_key where id='{extra}' returning 1) select count(*) from moved"),"1")
    eq("owner releases lock",document_step("Release","unlock",extra),"completed")
    eq("replacement after release",version(adm,file_path,"second.txt",b"Changed")[0],200)
    eq("deletion after release",document_step("Delete released","delete",extra),"completed")
    eq("queued attachment survives changes",sql_one("""select convert_from(a.bytes,'UTF8') from pp_outbox o
        join pp_mail_attachment a on o.id=a.mail where subject='Two files' and position=1"""),"Two")
    make = model("DOC Private folder", [], [step(0,"core.0","Start",[1]),
        step(1,"internal.9","Folder",[2],params=[P_("FolderName",'"A9 private"')]),step(2,"core.1","End",[])])
    eq("runtime destination created",started(make,{})["status"],"completed")
    runtime = sql_one("select id from pp_folder where name='A9 private'")
    assert runtime
    moved = adm.upload("move.txt", b"move me")
    def service20(who, expr):
        return Screen(who, kind="preview", expression=f'a!buttonWidget(label:"Apply",saveInto:{expr})').send("Apply")[0]
    section("Changes whose answer was lost")
    lost = Screen(adm, kind="preview", expression='a!localVariables(local!n:0,{a!textField(label:"Count",value:local!n,readOnly:true()),a!buttonWidget(label:"Add",saveInto:a!save(local!n,local!n+1))})')
    press = {"screen": lost.r["screen"], "revision": 0, "id": find(lost.ui, labelled("Add"))["#id"], "value": None}
    count = lambda r: find(r["ui"], labelled("Count"))["value"]
    eq("a press the server never got isn't made by asking about it", adm("POST", "/suite/api/event", {**press, "key": "k1", "replay": True}), (200, {"unseen": True}))
    c, one = adm("POST", "/suite/api/event", {**press, "key": "k1"}); eq("the first press counts", (c, count(one), one["revision"]), (200, 1, 1))
    c, again = adm("POST", "/suite/api/event", {**press, "key": "k1"}); eq("sent again, it counts once and shows the screen as it is", (c, count(again), again["revision"]), (200, 1, 1))
    eq("asking about it says the same", adm("POST", "/suite/api/event", {**press, "key": "k1", "replay": True})[1]["revision"], 1)
    eq("another press based on the old screen is refused", adm("POST", "/suite/api/event", {**press, "key": "k2"})[0], 409)
    c, two = adm("POST", "/suite/api/event", {**press, "key": "k2", "revision": 1}); eq("and one based on the new screen counts", (c, count(two)), (200, 2))
    eq("a key has a limit", adm("POST", "/suite/api/event", {**press, "key": "k" * 65, "revision": 2})[0], 400)
    def expression20(who, expr):
        return who("POST", S+"test", {"expression":expr})[1]["value"]
    eq("user exists ignoring case",expression20(adm,'a!doesUserExist(username:"BEN")'),True)
    eq("missing user is inactive",expression20(adm,'a!isUserActive("no_such_a20_user")'),False)
    eq("missing document even for admin",expression20(adm,'a!doesDocumentExist("missing-a20")'),False)
    eq("private document stays invisible",expression20(dee,f'a!doesDocumentExist("{moved}")'),False)
    eq("owner sees document",expression20(adm,f'a!doesDocumentExist(document:todocument("{moved}"))'),True)
    create20 = f'a!createFolder(name:"A20 destination",parentFolder:tofolder("{runtime}"))'
    check("designer cannot create in a private folder",service20(dee,create20)!=200)
    eq("create folder in saveInto",service20(adm,create20),200)
    dest20 = sql_one(f"select id from pp_folder where name='A20 destination' and parent='{runtime}'")
    assert dest20
    move20 = f'a!moveDocument(document:todocument("{moved}"),destination:tofolder("{dest20}"))'
    check("another designer cannot move a private file",service20(dee,move20) != 200)
    eq("move document in saveInto",service20(adm,move20),200)
    eq("save moved just the selected file",sql_one(f"select folder from pp_document where id='{moved}'"),dest20)
    # Functions that do what a process step does, with the same checks
    doc22 = f'todocument("{moved}")'
    eq("rename a document on a screen",service20(adm,f'a!editDocumentProperties(document:{doc22},name:"A22 renamed")'),200)
    eq("the new name is kept",sql_one(f"select name from pp_document where id='{moved}'"),"A22 renamed")
    check("a folder with files stays",service20(adm,f'a!deleteFolder(folder:tofolder("{dest20}"))') != 200)
    check("inputs it can't carry out are refused",service20(adm,f'a!deleteFolder(folder:tofolder("{dest20}"),archive:true)') != 200)
    check("another designer can't delete a private file",service20(dee,f'a!deleteDocument(document:{doc22})') != 200)
    eq("delete a document on a screen",service20(adm,f'a!deleteDocument(document:{doc22})'),200)
    eq("the document is gone",sql_one(f"select count(*) from pp_document where id='{moved}'"),"0")
    eq("delete the empty folder",service20(adm,f'a!deleteFolder(folder:tofolder("{dest20}"))'),200)
    folder_named = lambda n: sql_one(f"select id from pp_folder where name='{n}'")
    for n, parent in (("Outer", runtime), ("Inner", None), ("Aside", runtime)):
        eq(f"create {n}", service20(adm, f'a!createFolder(name:"{n}",parentKnowledgeCenter:tofolder("{parent or folder_named("Outer")}"))'), 200)
    outer, inner, aside = map(folder_named, ("Outer", "Inner", "Aside"))
    eq("move a folder", (service20(adm, f'a!moveFolder(folder:tofolder("{aside}"),destinationFolder:tofolder("{inner}"))'), sql_one(f"select parent from pp_folder where id='{aside}'")), (200, inner))
    check("but not into one inside it", service20(adm, f'a!moveFolder(folder:tofolder("{outer}"),destinationFolder:tofolder("{aside}"))') != 200)
    check("nor into itself", service20(adm, f'a!moveFolder(folder:tofolder("{outer}"),destinationKC:tofolder("{outer}"))') != 200)
    check("nor by another designer", service20(dee, f'a!moveFolder(folder:tofolder("{aside}"),destinationFolder:tofolder("{outer}"))') != 200 and service20(dee, f'a!editFolderProperties(folder:tofolder("{aside}"),name:"Mine")') != 200)
    eq("rename a folder", (service20(adm, f'a!editFolderProperties(folder:tofolder("{aside}"),name:"Beside")'), folder_named("Beside")), (200, aside))
    check("a folder with folders in it stays", service20(adm, f'a!deleteFolder(folder:tofolder("{outer}"))') != 200)
    eq("unless they go too", (service20(adm, f'a!deleteFolder(folder:tofolder("{outer}"),deleteSubfolders:true())'), folder_named("Beside")), (200, ""))
    assert sql("insert into pp_folder(id,name,created_by) values ('shared-made','Shared made','dee'); insert into pp_document(id,name,ext,size,bytes,created_by,folder) values ('bens-file','Ben','txt',1,'x','ben','shared-made')")
    empty = 'a!deleteFolder(folder:tofolder("shared-made"),deleteSubfolders:true())'
    check("deleting a folder needs the right to delete every file in it", service20(dee, empty) != 200)
    eq("so nothing went", sql_one("select count(*) from pp_document where id='bens-file'"), "1")
    assert sql("update pp_document set created_by='dee' where id='bens-file'")
    eq("with only your own files it goes", (service20(dee, empty), sql_one("select count(*) from pp_document where id='bens-file'")), (200, "0"))
    held = adm.upload("held.txt", b"1")
    eq("lock a document on a screen", (service20(adm, f'a!lockDocument(document:todocument("{held}"))'), sql_one(f"select locked_by from pp_document where id='{held}'")), (200, "admin"))
    check("another designer can't unlock it", service20(dee, f'a!unlockDocument(document:todocument("{held}"))') != 200)
    eq("and unlock it", (service20(adm, f'a!unlockDocument(document:todocument("{held}"))'), sql_one(f"select coalesce(locked_by,'') from pp_document where id='{held}'")), (200, ""))
    for call in ('a!createUser(username:"sneak",firstName:"S",lastName:"N",email:"s@example.com")', 'a!deactivateUser(user:touser("ben"))', 'a!updateUserType(user:touser("dee"),newUserType:2)', f'a!removeGroupMembers(group:togroup("{groups["EQ Users"]}"),members:touser("ana"))', 'a!createGroup(name:"Sneaks")'):
        check(call.split("(")[0] + " is for processes an administrator saved, not screens", service20(adm, call) != 200)
    eq("and nothing changed", (sql_one("select count(*) from pp_user where username='sneak'"), sql_one("select active from pp_user where username='ben'"), sql_one("select role from pp_user where username='dee'")), ("0", "t", "designer"))
    eq("names of earlier versions run as the current one", adm("POST", "/suite/api/studio/test", {"expression": 'isusermemberofgroup_21r2("ana", null) & "/" & a!isNullOrEmpty_24r1("")'})[1].get("value"), "No/Yes")
    eq("create a top folder",service20(adm,'a!createKnowledgeCenter(name:"A22 files")'),200)
    check("the top folder is there",sql_one("select count(*) from pp_folder where name='A22 files' and parent is null") == "1")
    wait22 = model("A22 Waiting",[("answer","Text")],[step(0,"core.0","Start",[1]),
        step(1,"internal.17","A22 Check",[2],assignees=[dict(kind="user",value="dee")],params=[dict(P_("reply",'"none"'),type="Text",saveTo="answer",custom=True)]),step(2,"core.1","End",[])])
    def waiting22():
        return adm("POST",f"{S}objects/{wait22}/start",{"inputs":{}})[1]["id"]
    pid22 = waiting22(); task22 = sql_one(f"select id from pp_task where process={pid22}")
    check("unknown task inputs are refused",service20(dee,f'a!completeTask(taskId:{task22},taskInputs:a!map(other:"x"))') != 200)
    eq("complete a task from a screen",service20(dee,f'a!completeTask(taskId:{task22},taskInputs:a!map(reply:"fine"))'),200)
    eq("its process goes on with the answer",sql_one(f"select status||coalesce(pvs->>'answer','') from pp_process where id={pid22}"),"completedfine")
    check("a finished task can't be completed again",service20(dee,f'a!completeTask(taskId:{task22})') != 200)
    eq("limit the model to viewing",adm("PUT",f"{S}objects/{wait22}",{"version":adm("GET",S+"objects/"+wait22)[1]["version"],"roles":{"VIEWER":{"users":["dee"]}}})[0],200)
    pid22 = waiting22(); cancel22 = f'a!cancelProcess(processId:{pid22})'
    check("a viewer can't cancel",service20(dee,cancel22) != 200)
    eq("still running",sql_one(f"select status from pp_process where id={pid22}"),"active")
    eq("cancel from a screen",service20(adm,cancel22),200)
    eq("the process and its task are cancelled",sql_one(f"select p.status||t.status from pp_process p join pp_task t on t.process=p.id where p.id={pid22}"),"cancelledcancelled")
    for label, dest in [("Package",kit["WS Artifacts"]),("Runtime",runtime)]:
        ref = f'tofolder("{dest}")'
        for op, kind, params in [
            ("Generate","papillon.generate-pdf",[P_("Name",'"Denied"'),P_("Interface",'"test"'),P_("Folder",ref)]),
            ("Subfolder","internal.9",[P_("FolderName",'"Denied"'),P_("ParentFolder",ref)]),
            ("Move","internal2.movedocument",[P_("Content",f'todocument("{own_doc}")'),P_("Destination",ref)])]:
            pid = dee_model("SBX "+op+label,[step(0,"core.0","Start",[1]),step(1,kind,op,[2],params=params),step(2,"core.1","End",[])])
            eq(op+" requires access to "+label+" folder",adm("GET",f"{S}process/{pid}")[1]["status"],"paused")
        eq("no partial files in "+label,sql_one(f"select count(*) from pp_document where folder='{dest}' and (name='Denied' or id='{own_doc}')"),"0")
    eq("admin can generate in runtime folder",generate("pdf","Filed",[P_("Folder",ref),P_("Interface",'"Filed"')])["status"],"completed")
    eq("file saved to chosen folder",sql_one("select folder from pp_document where name='Filed'"),runtime)
    def file_step(title, kind, params):
        pid = dee_model("SBX "+title,[step(0,"core.0","Start",[1]),step(1,kind,title,[2],params=params),step(2,"core.1","End",[])],saved_by=adm)
        return adm("GET", f"{S}process/{pid}")[1]["status"]
    def print_in(folder):
        return [P_("Name",'"Case note"'),P_("Interface",'"Related case"'),P_("Folder",f'tofolder("{folder}")')]
    eq("admin-saved model can file in another user's runtime folder",file_step("Case note","papillon.generate-pdf",print_in(runtime)),"completed")
    eq("document still belongs to the runner",sql_one(f"select created_by from pp_document where folder='{runtime}' and name='Case note'"),"dee")
    eq("runner can move own upload into case folder",file_step("File upload","internal2.movedocument",
        [P_("Content",f'todocument("{own_doc}")'),P_("Destination",ref)]),"completed")
    eq("upload moved",sql_one(f"select folder from pp_document where id='{own_doc}'"),runtime)
    def properties(title, key, name):
        return file_step(title,"papillon.edit-document-properties",[P_("Document",f'todocument("{key}")'),P_("Name",json.dumps(name)),P_("Description",'"Final copy"')])
    original = sql_one(f"select md5(bytes)||ext||version from pp_document where id='{own_doc}'")
    eq("edit own upload",properties("Rename",own_doc,"Revision"),"completed")
    eq("metadata preserves content",sql_one(f"select name||md5(bytes)||ext||version from pp_document where id='{own_doc}'"),"Revision"+original)
    eq("read description",dee("POST",S+"test",dict(expression=f'document(todocument("{own_doc}"),"description")'))[1].get("value"),"Final copy")
    eq("reject path as document name",properties("Invalid name",own_doc,"a/b"),"paused")
    eq("reject foreign edit",properties("Foreign edit",up[0]["id"],"Other"),"paused")
    eq("admin save grants no rights to another user's upload",file_step("Foreign upload","internal2.movedocument",
        [P_("Content",f'todocument("{up[0]["id"]}")'),P_("Destination",ref)]),"paused")
    eq("package still needs Editor",file_step("Package note","papillon.generate-pdf",print_in(kit["WS Artifacts"])),"paused")
    eq("missing destination still fails",file_step("Missing folder","papillon.generate-pdf",print_in("f-missing")),"paused")
    eq("admin save grants no right to create subfolders",file_step("Case child","internal.9",
        [P_("FolderName",'"Child"'),P_("ParentFolder",ref)]),"paused")
    eq("admin save grants no right to delete case folder",file_step("Remove case","internal2.deletefolder",
        [P_("Content",ref),P_("DeleteChildren","true()")]),"paused")
    eq("case files survive",sql_one(f"select count(*) from pp_document where folder='{runtime}'"),"3")
    pid = dee_model("SBX Profile", [step(0,"core.0","Start",[1]),step(1,"papillon.update-user-profile","Edit",[2],
        params=[P_("User",'touser("ben")'),P_("Department",'"Dispatch"')]), step(2,"core.1","End",[])])
    adm("POST",f"/suite/api/admin/processes/{pid}/retry",{})
    eq("designer profile edit refused even on admin retry",adm("GET",f"{S}process/{pid}")[1]["status"],"paused")
    pid = dee_model("SBX Shred", [step(0, "core.0", "Start", [1]), step(1, "internal2.deletedocument", "Shred", [2], params=[P_("Content", f'todocument("{up[0]["id"]}")')]), step(2, "core.1", "End", [])])
    check("nor delete someone else's document", adm("GET", f"{S}process/{pid}")[1]["status"] == "paused" and adm.raw("GET", f"/suite/api/documents/{up[0]['id']}")[0] == 200)

    section("Excel readers")
    exercise_excel_formats(adm)
    book = io.BytesIO()
    with zipfile.ZipFile(book,"w",zipfile.ZIP_DEFLATED) as z:
        z.writestr("xl/workbook.xml", '<workbook xmlns:r="urn:rels"><sheets><sheet name="Sales" r:id="r2"/><sheet name="Other" r:id="r1"/></sheets><definedNames><definedName name="total">Sales!$B$3</definedName></definedNames></workbook>')
        z.writestr("xl/_rels/workbook.xml.rels", '<Relationships><Relationship Id="r1" Target="/xl/worksheets/sheet1.xml"/><Relationship Id="r2" Target="worksheets/sheet2.xml"/></Relationships>')
        z.writestr("xl/sharedStrings.xml", '<sst><si><r><t>A &amp; </t></r><r><t>B</t></r></si></sst>')
        z.writestr("xl/worksheets/sheet1.xml", '<worksheet><sheetData><row><c t="inlineStr"><is><t>Other</t></is></c></row></sheetData></worksheet>')
        z.writestr("xl/worksheets/sheet2.xml", '<worksheet><sheetData><row r="1"><c r="A1" t="s"><v>0</v></c><c r="C1" t="b"><v>1</v></c></row><row r="3"><c r="B3"><f>1+2</f><v>3</v></c></row></sheetData></worksheet>')
    xlsx = 'todocument("'+adm.upload("sales.xlsx",book.getvalue())+'")'
    def excel(expr, who=adm): return who("POST",S+"test",{"expression":expr},node=b)
    plain = adm.upload("notes.txt", "\ufeffcafé".encode())
    eq("read UTF-8 without BOM",excel(f'readtextfromfile(document:todocument("{plain}"))')[1]["value"],"café")
    eq("sheet names follow workbook order",excel(f'getexcelsheetnames(excelDocument:{xlsx})')[1]["value"],["Sales","Other"])
    eq("sheet count",excel(f'getexcelsheetcount({xlsx})')[1]["value"],2)
    eq("binary hash",excel(f'hashdocument({xlsx},"SHA-512")')[1]["value"],hashlib.sha512(book.getvalue()).hexdigest())
    eq("binary text refused",excel(f'readtextfromfile({xlsx})')[0],400)
    for name in ["documenttobase64","encodebase64document"]:
        eq("binary Base64 "+name,excel(f'{name}({xlsx})')[1]["value"],base64.b64encode(book.getvalue()).decode())
    for name in ["getexcelsheetnames","getexcelsheetcount","documenttobase64","encodebase64document","hashdocument","readtextfromfile"]:
        eq("private document denied for "+name,excel(f'{name}({xlsx})',dee)[0],400)
    xml_doc = adm.upload("items.xml", b'<items xmlns="urn:sample"><item>red &amp; green</item></items>')
    xp = f'xpathdocument(docId: "{xml_doc}", expression: "/ns:items/ns:item")'
    eq("XPath on an uploaded document", excel(xp)[1]["value"], "red & green")
    eq("XPath snippets return node text",excel('xpathsnippet("<r><a>x</a><a>y</a></r>", "//a")')[1]["value"],["x","y"])
    eq("XPath does not accept DTDs",excel('xpathsnippet("<!DOCTYPE r><r/>", "/r")')[0],400)
    eq("XPath respects document access", excel(xp, dee)[0], 400)
    eq("user identifiers retain order", excel('a!userRecordIdentifier(users: {"ben","ana"})[2].identifier')[1]["value"], "ana")
    user_id = 'a!userRecordIdentifier("ANA")[1]'
    eq("query user identifier", excel(f'a!queryRecordByIdentifier({user_id}.recordType,{user_id}.identifier).username')[1]["value"], "ana")
    link = excel(f'a!urlForRecord({user_id}.recordType,"TEMPO",{user_id}.identifier)[1]')[1]["value"]
    rt, username = link.split("/suite/records/")[1].split("/")
    eq("open user record",adm("POST","/suite/api/screen",dict(kind="record",type=rt,id=username))[1]["title"],"ana")
    eq("absent user has no summary",adm("POST","/suite/api/screen",dict(kind="record",type=rt,id="no_such_user"))[0],400)
    eq("unknown user rejected", excel('a!userRecordIdentifier("no_such_user")')[0], 400)
    eq("record document folder", excel('folder(a!documentFolderForRecordType("upload-test"), "name")')[1]["value"], "Uploads Folder")
    eq("People Functions group lookup",excel('doesgroupexist(getgroupbyname("'+admins["name"]+'"))')[1]["value"],True)
    eq("empty displayvalue uses fallback", excel('displayvalue({}, {1}, {"One"}, "Missing")')[1]["value"], "Missing")
    eq("grid displays labels in selection order", excel('displayvalue(value:{2,3,1,2},inArray:{1,2},replacement:{"Open","Closed"},default:"Deleted")')[1]["value"], ["Closed","Deleted","Open","Closed"])
    group = 'getgroupbyname("EQ Approvers")'
    members = excel(f'a!groupMembers({group})')[1]["value"]
    page = excel(f'a!groupMembers(group:{group},pagingInfo:a!pagingInfo(2,1))')[1]["value"]
    eq("assignment picker users",members,["ben","zed"])
    eq("assignment picker pages after ordering", (page["totalCount"], page["data"]), (len(members), members[1:2]))
    eq("assignment picker beyond last page", excel(f'a!groupMembers({group},pagingInfo:a!pagingInfo(1000,1)).data')[1]["value"], [])
    eq("People Functions membership",excel('contains(getusersingroup(getgroupbyname("EQ Users")),touser("ana"))')[1]["value"],True)
    eq("People Functions group relationship",excel('contains(getgroupsformemberuser("ana"),getgroupbyname("EQ Users"))')[1]["value"],True)
    eq("People Functions active user",excel('isuseractive("ana")')[1]["value"],True)
    eq("Personalization search",excel('contains(getactiveusersby("ana"),touser("ana"))')[1]["value"],True)
    eq("Personalization inactive search",excel('contains(getdeactivatedusersby("ana"),touser("ana"))')[1]["value"],False)
    eq("read workbook defined name",excel(f'readexcelcellbyname({xlsx},"total")')[1]["value"],"3")
    eq("read cell by address",excel(f'readexcelcellbyname({xlsx},"B3","Sales")')[1]["value"],"3")
    eq("cell access denied",excel(f'readexcelcellbyname({xlsx},"B3")',dee)[0],400)
    def plugin_step(kind,params):
        return started(model("PLG "+kind, [], [step(0,"core.0","Start",[1]),step(1,kind,kind,[2],params=[P_(k,v) for k,v in params.items()]),step(2,"core.1","End",[])]),{})
    eq("personalization profile search",excel('contains(usersearch({"username","email"},{1,2},{"ana","@"}),touser("ana"))')[1]["value"],True)
    eq("personalization property search",excel('contains(getusersby(field:"username",value:"Ana",operator:1),touser("ana"))')[1]["value"],True)
    eq("unknown user field",excel('getusersby("other","abc",1)')[0],400)
    eq("existing username unavailable",excel('isusernameavailablefornewaccount("ana")')[1]["value"],False)
    assert adm("POST","/suite/api/admin/users",{"username":"plugtest","firstName":"Test","lastName":"User","role":"user"})[0]==200
    for action,active in [("Deactivate Users",False),("ReactivateUsers",True)]:
        run = plugin_step(action,{"Users":'touser("plugtest")'})
        check(action+" completes",run["status"]=="completed",run)
        eq(action+" account status",excel('isuseractive("plugtest")')[1]["value"],active)
        eq(action+" user identifier",excel('a!userRecordIdentifier("plugtest")')[0],200 if active else 400)
        eq(action+" user record",adm("POST","/suite/api/screen",dict(kind="record",type="papillon-user",id="plugtest"))[0],200 if active else 400)
        eq(action+" inactive profile search",excel('contains(getdeactivatedusersby("username","plugtest",1),touser("plugtest"))')[1]["value"],not active)
    merged = plugin_step("MergeExcelDocuments",{"Documents":"{"+xlsx+","+xlsx+"}","Name":'"Combined"'})
    check("merge workbooks",merged["status"]=="completed",merged)
    combined = sql_one("select id from pp_document where name='Combined'")
    with zipfile.ZipFile(io.BytesIO(adm.raw("GET","/suite/api/documents/"+combined)[1])) as archive:
        sheet_names = [sheet.attrib["name"] for sheet in ET.fromstring(archive.read("xl/workbook.xml")).findall(".//{*}sheet")]
        eq("independent merged workbook sheet order",sheet_names,["Sales","Other","Sales (2)","Other (2)"])
        formula = ET.fromstring(archive.read("xl/worksheets/sheet1.xml")).find(".//{*}c[@r='B3']")
        eq("formula and cached number survive", (formula.findtext("{*}f"),formula.findtext("{*}v")), ("1+2","3"))
    eq("merged sheet and escaped text",excel(f'readexcelcellbyname(todocument("{combined}"),"A1","Sales (2)")')[1]["value"],"A & B")
    eq("no marking on merged sheets unless one is set",ET.fromstring(zipfile.ZipFile(io.BytesIO(adm.raw("GET","/suite/api/documents/"+combined)[1])).read("xl/worksheets/sheet1.xml")).findall(".//{*}headerFooter"),[])
    eq("set a marking for merged workbooks",adm("PUT","/suite/api/admin/settings/marking.text",{"value":"CUI"})[0],200)
    try:
        check("merge marked workbooks",plugin_step("MergeExcelDocuments",{"Documents":"{"+xlsx+","+xlsx+"}","Name":'"Combined marked"'})["status"]=="completed")
        marked = sql_one("select id from pp_document where name='Combined marked'")
        with zipfile.ZipFile(io.BytesIO(adm.raw("GET","/suite/api/documents/"+marked)[1])) as archive:
            eq("every merged sheet prints the marking",[ET.fromstring(archive.read(f"xl/worksheets/sheet{i}.xml")).findtext(".//{*}oddHeader") for i in range(1,5)],["&CCUI"]*4)
    finally:
        adm("DELETE","/suite/api/admin/settings/marking.text")
    shape = json.dumps({"source":"plugin_rows","fields":[{"name":"id","column":"id","key":True,"type":"Integer"},{"name":"label","column":"label","type":"Text"}]})
    assert sql(f"""create table appdata.plugin_rows(id serial primary key,label text unique);
        insert into pp_object(uuid,kind,name,path,xml,data) values ('plugin-rows','recordType','Plugin Rows','plugin-rows.xml','','{shape}')""")
    for kind,document,status in [("ImportCSVtoDB",'todocument("'+adm.upload("rows.csv",b'label\n"Red, blue"\n')+'")',"completed"),("Import Excel to Database",xlsx,"completed"),("Import CSV to DB",'todocument("'+adm.upload("bad.csv",b'label\nDuplicate\nDuplicate\n')+'")',"paused")]:
        params = {"Document":document,"TableName":'"plugin_rows"'}
        if document==xlsx: params.update(SheetNumber="1",Columns='{"label"}')
        run = plugin_step(kind,params)
        check(kind+" process status",run["status"]==status,run)
    eq("imports preserve quoted commas and roll back a failed batch",sql_one("select string_agg(label,'|' order by id) from appdata.plugin_rows"),"Red, blue|Other")
    assert sql("create table appdata.unmapped_rows(id int primary key,label text)")
    for title,data,status in [("Import CSV to Database",b"id,label\n5,original\n","completed"),("Import CSV to Database","\ufeffid;label\n8;Caf\u00e9, bar\n".encode(),"completed"),("Import CSV to Database","id\tlabel\n9\ttabs\n".encode("utf-16"),"completed"),("Import CSV to Database",b"id,label\n10,Caf\xe9\n","paused"),("ImportCSVToDatabase",b"id,label\n6,extra\n5,replaced\n","paused")]:
        csvdoc = adm.upload("direct.csv",data)
        run = plugin_step(title,{"Document":f'todocument("{csvdoc}")',"TableName":'"unmapped_rows"'})
        check(title+" on unmapped table",run["status"]==status,run)
    eq("duplicate keys leave original data unchanged",sql_one("select string_agg(label,'|' order by id) from appdata.unmapped_rows"),"original|Caf\u00e9, bar|tabs")
    assert sql("create table appdata.strict_rows(id int primary key,amount numeric,paid boolean,due date)")
    def strict(row):
        doc = adm.upload("strict.csv",b"id,amount,paid,due\n"+row)
        return plugin_step("ImportCSVToDatabase",{"Document":f'todocument("{doc}")',"TableName":'"strict_rows"'})["status"]
    eq("negative amounts in brackets stay negative",(strict(b"1,(500.00),yes,2026-01-31\n"),sql_one("select (amount=-500 and paid and due='2026-01-31')::text from appdata.strict_rows where id=1")),("completed","true"))
    for what, row in [("a word in a number column",b"2,N/A,yes,2026-01-31\n"),("an unknown word in a yes/no column",b"2,1,perhaps,2026-01-31\n"),("a date that doesn't exist",b"2,1,no,2026-02-31\n")]:
        eq(what+" stops the import",strict(row),"paused")
    eq("and nothing was imported from those files",sql_one("select count(*) from appdata.strict_rows"),"1")
    exercise_windows_csv(adm, plugin_step, sql, sql_one)
    exercise_mapped_excel(adm, plugin_step, sql, sql_one)
    exercise_excel_styles(adm, plugin_step, sql, sql_one)
    section("Group steps")
    def crew_step(kind, saver=None, **params):
        nodes = [step(0,"core.0","Start",[1]),step(1,kind,kind,[2],params=[P_(k,v) for k,v in params.items()]),step(2,"core.1","End",[])]
        if saver: return sql_one(f"select status from pp_process where id={dee_model('CRW '+kind,nodes)}")
        return started(model("CRW "+kind,[],nodes),{})["status"]
    crew = adm("POST",S+"objects",{"kind":"group","name":"Crew","app":app})[1]["uuid"]; ref = f'togroup("{crew}")'
    named = lambda: adm("GET",S+"objects/"+crew)[1].get("name")
    eq("a designer's process can't rename a group",(crew_step("a!editGroup",dee,group=ref,name='"Taken"'),named()),("paused","Crew"))
    eq("an administrator's process can",(crew_step("a!editGroup",group=ref,name='"Night Crew"',description='"Late shift"'),named()),("completed","Night Crew"))
    admins_of = lambda: sql_one(f"select coalesce(data->>'adminUsers','[]') from pp_object where uuid='{crew}'")
    eq("add a group administrator",(crew_step("a!addAdminsToGroup",group=ref,newAdministrators='touser("ana")'),admins_of()),("completed",'["ana"]'))
    eq("who doesn't become a member",sql_one(f"select count(*) from pp_group_member where grp='{crew}' and member='ana'"),"0")
    eq("remove a group administrator",(crew_step("a!removeGroupAdmins",group=ref,administratorsToRemove='touser("ana")'),admins_of()),("completed","[]"))
    eq("a group something refers to stays",crew_step("a!deleteGroup",group=f'togroup("{groups["EQ Users"]}")'),"paused")
    eq("group functions are refused on screens",service20(adm,f'a!deleteGroup(group:{ref})')!=200,True)
    for m in adm("GET",S+"objects")[1]:
        if m["name"].startswith("CRW "): adm("DELETE",f"{S}objects/{m['uuid']}?force=1")
    empty_crew = model("CRW Remove",[("which","Text")],[step(0,"core.0","Start",[1]),step(1,"a!deleteGroup","Remove",[2],params=[P_("group","togroup(pv!which)")]),step(2,"core.1","End",[])])
    gone = started(empty_crew,{"which":{"expr":f'"{crew}"'}}); check("deleting an unused group runs",gone["status"]=="completed",(gone,sql_one(f"select string_agg(kind||' '||name,', ') from pp_object where not deleted and position('{crew}' in xml)>0")))
    eq("an unused group is deleted",sql_one(f"select deleted::text from pp_object where uuid='{crew}'"),"true")
    csvdoc = dee.upload("own.csv",b"id,label\n7,denied\n")
    kept = sql_one("select count(*) from appdata.unmapped_rows")
    denied = dee_model("PLG Restricted import",[step(0,"core.0","Start",[1]),step(1,"Import CSV to DB","Import",[2],params=[P_("Document",f'todocument("{csvdoc}")'),P_("TableName",'"unmapped_rows"')]),step(2,"core.1","End",[])])
    eq("designer cannot import by physical table name",adm("GET",f"{S}process/{denied}")[1]["status"],"paused")
    eq("denied import changed nothing",sql_one("select count(*) from appdata.unmapped_rows"),kept)
    full = f'readexcelsheet({xlsx},0,0)'
    eq("Excel rows include sparse cells and skipped lines",excel(full)[1]["value"],{"success":True,"result":[{"values":["A & B",None,"TRUE"]},{"values":[None]*3},{"values":[None,"3",None]}]})
    eq("startRow and sheetNumber are zero based",excel(f'readexcelsheet({xlsx},1,0).result[1].values[1]')[1]["value"],"Other")
    page = f'readexcelsheetpaging(sheetNumber: "Sales", excelDocument: {xlsx}, pagingInfo: a!pagingInfo(3,1), numberOfColumns: 2)'
    data = excel(page)[1]["value"]
    eq("Excel paging before projection", (data["totalCount"],data["startIndex"],data["data"]),(3,3,[{"values":[None,"3"]}]))
    eq("Excel stop at blank row",excel(f'readexcelsheetpaging({xlsx},0,a!pagingInfo(1,-1),0,"",true).totalCount')[1]["value"],1)
    eq("Excel past end",excel(f'readexcelsheet({xlsx},0,3).result')[1]["value"],[])
    eq("no such sheet",excel(f'readexcelsheet({xlsx},2,0)')[0],400)
    eq("private workbook refused",excel(full,dee)[0],400)
    # Over 500,000 XML nodes, with the widest row after the requested page.
    large = io.BytesIO()
    with zipfile.ZipFile(large,"w",zipfile.ZIP_DEFLATED) as z:
        z.writestr("xl/workbook.xml", '<workbook xmlns:r="urn:rels"><sheets><sheet name="Big" r:id="r1"/></sheets></workbook>')
        z.writestr("xl/_rels/workbook.xml.rels", '<Relationships><Relationship Id="r1" Target="worksheets/big.xml"/></Relationships>')
        z.writestr("xl/sharedStrings.xml", '<sst>'+'<si><t>x</t></si>'*166667+'<si><t>Last</t></si></sst>')
        z.writestr("xl/worksheets/big.xml", '<worksheet><sheetData>'+'<row><c><v>1</v></c></row>'*125000+
                   '<row><c t="inlineStr"><is><r><t>A &amp; </t></r><rPh><t>skip</t></rPh><r><t>&#66;</t></r></is></c></row><row><c/><c t="s"><v>166667</v></c></row></sheetData></worksheet>')
    big = 'todocument("'+adm.upload("big.xlsx",large.getvalue())+'")'
    c, r = excel(f'readexcelsheetpaging({big},0,a!pagingInfo(125001,1))')
    assert c == 200, r
    eq("stream large sheet through last page", (r["value"]["totalCount"],r["value"]["data"]), (125002,[{"values":["A & B",None]}]))
    eq("last shared string beyond the DOM limit",excel(f'readexcelcellbyname({big},"B125002")')[1]["value"],"Last")
    eq("large unpaged result refused",excel(f'readexcelsheet({big},0,0)')[0],400)
    eq("malformed workbook refused",excel('readexcelsheet(todocument("'+adm.upload("bad.xlsx",b"no")+'"),0,0)')[0],400)

    section("Data types")
    # A process model saved in its folder still gets the application's groups: a model takes nothing from the folder
    c, garage = adm("POST", "/suite/api/studio/apps", {"name": "Garage", "prefix": "GRG", "description": "", "generate": True}); assert c == 200, garage
    made = {m["name"]: m["uuid"] for m in garage["made"]}
    c, r = adm("POST", S + "objects", {"kind": "processModel", "name": "GRG Service", "app": garage["uuid"], "parent": made["Process Models"]}); assert c == 200, r
    roles = adm("GET", S + "objects/" + enc(r["uuid"]))[1]["data"]["roles"]
    eq("a process model in a folder gets the application's groups", [roles[k]["groups"] for k in ("ADMIN_OWNER", "INITIATOR", "VIEWER")], [[made["Administrators"]], [made["Users"]], [made["Users"]]])
    c, mine = dee("POST", "/suite/api/studio/apps", {"name": "Fleet", "prefix": "FLT", "description": ""}); assert c == 200, mine
    c, r = dee("POST", S + "objects", {"kind": "datatype", "name": "FLT_Car", "app": mine["uuid"], "fields": [{"name": "id", "type": "Integer", "key": True}, {"name": "plate", "type": "Text"}]})
    check("a designer makes a data type in their application", c == 200 and r["uuid"] == "{urn:com:appian:types:FLT}FLT_Car", r)
    car = r["uuid"]; o = dee("GET", S + "objects/" + enc(car))[1]
    eq("it has the fields given", [f["name"] for f in o["data"]["fields"]], ["id", "plate"])
    fields = o["data"]["fields"] + [{"name": "seats", "type": "Integer"}, {"name": "drivers", "type": "User", "list": True}]
    c, r = dee("PUT", S + "objects/" + enc(car), {"version": o["version"], "lists": {"fields": fields}}); check("and adds fields", c == 200, r)
    o = dee("GET", S + "objects/" + enc(car))[1]
    eq("which are saved, with their types", [(f["name"], f["type"].split("}")[-1], f["list"]) for f in o["data"]["fields"]], [("id", "int", False), ("plate", "string", False), ("seats", "int", False), ("drivers", "User", True)])
    eq("a rename is refused", dee("PUT", S + "objects/" + enc(car), {"version": o["version"], "change": {"name": "FLT_Auto"}})[0], 400)
    eq("so are two fields with one name", dee("PUT", S + "objects/" + enc(car), {"version": o["version"], "lists": {"fields": fields + [{"name": "Plate", "type": "Text"}]}})[0], 400)
    c, r = dee("POST", S + "objects", {"kind": "rule", "name": "FLT_seatsLeft", "app": mine["uuid"], "expression": 'type!FLT_Car(plate: "AB 123", seats: 5).seats - 1'}); assert c == 200, r
    c, r = dee("POST", f"{S}objects/{r['uuid']}/run", {"inputs": {}}); check("expressions make one with type!", c == 200 and r["value"] == 4, r)
    eq("people who can't edit the application can't change it", ana("PUT", S + "objects/" + enc(car), {"version": o["version"], "lists": {"fields": fields}})[0] in (403, 404), True)

    # Saving the first field through an interface must create a typed value.
    # A plain dictionary fails on the subsequent read of an unset field.
    c, form_rule = dee("POST", S + "objects", dict(kind="interface", name="FLT_Edit", app=mine["uuid"],
        params=[dict(name="vehicle", type=car)],
        expression='{a!textField(label:"Plate",value:ri!vehicle.plate,saveInto:ri!vehicle.plate),a!textField(label:"Seats",value:ri!vehicle.seats),a!buttonWidget(label:"Fill",saveInto:a!save(ri!vehicle.seats,{3}))}'))
    eq("create a form with a custom type input", c, 200)
    vehicle = Screen(dee, kind="preview", expression="a!localVariables(local!v,rule!FLT_Edit(vehicle:local!v))")
    eq("first save leaves unset fields readable", vehicle.send("Plate", "AZ 45")[0], 200)
    eq("the value persists after redrawing", find(vehicle.ui, labelled("Plate"))["value"], "AZ 45")
    eq("unset input field", find(vehicle.ui, labelled("Seats")).get("value"), None)
    vehicle.send("Fill")
    eq("a single match saves as a scalar field", find(vehicle.ui, labelled("Seats"))["value"], 3)

    section("Data stores")
    c, r = dee("POST", S + "objects", {"kind": "dataStore", "name": "FLT DS", "app": mine["uuid"]}); check("a designer makes a data store", c == 200, r); ds = r.get("uuid")
    o = dee("GET", S + "objects/" + ds)[1]
    eq("an entity needs a data type", dee("PUT", S + "objects/" + ds, {"version": o["version"], "lists": {"entities": [{"name": "cars", "type": ""}]}})[0], 400)
    eq("and a name that can be one", dee("PUT", S + "objects/" + ds, {"version": o["version"], "lists": {"entities": [{"name": "my cars", "type": car}]}})[0], 400)
    c, r = dee("PUT", S + "objects/" + ds, {"version": o["version"], "lists": {"entities": [{"name": "cars", "type": car}]}}); check("it gets an entity", c == 200, r)
    check("saving publishes it: the table is made", sql_one("select count(*) from information_schema.columns where table_schema='appdata' and table_name='flt_car' and column_name in ('id','plate','seats')") == "3")
    o = dee("GET", S + "objects/" + ds)[1]; ent = o["data"]["entities"][0]["uuid"]
    c, r = dee("PUT", S + "objects/" + ds, {"version": o["version"], "change": {"description": "Cars"}, "lists": {"entities": o["data"]["entities"]}})
    check("entities keep their IDs when it's saved again", c == 200 and dee("GET", S + "objects/" + ds)[1]["data"]["entities"][0]["uuid"] == ent, r)
    c, r = dee("POST", S + "objects", {"kind": "constant", "name": "FLT_DSE_cars", "app": mine["uuid"], "type": "DataStoreEntity", "value": [f"{ent}@{ds}"]}); check("a constant points at the entity", c == 200, r)
    check("written the way Appian writes it", f'a:id="{ent}@{ds}"' in dee.raw("GET", f"{S}objects/{r['uuid']}/xml")[1].decode())
    sql_one("insert into appdata.flt_car(id, plate, seats) values (1, 'AB 123', 5)")
    c, r = dee("POST", S + "objects", {"kind": "rule", "name": "FLT_carCount", "app": mine["uuid"], "expression": "a!queryEntity(entity: cons!FLT_DSE_cars, query: a!query(pagingInfo: a!pagingInfo(1, 10)), fetchTotalCount: true).totalCount"}); assert c == 200, r
    c, r = dee("POST", f"{S}objects/{r['uuid']}/run", {"inputs": {}}); check("expressions query it through the constant", c == 200 and r["value"] == 1, r)
    # A large unpaged entity result must survive a second request on another node.
    assert sql("insert into appdata.flt_car(id,plate) select i,'Plate '||i from generate_series(2,20000)i")
    q = 'a!queryEntity(cons!FLT_DSE_cars,a!query(pagingInfo:a!pagingInfo(1,-1)),fetchTotalCount:false)'
    c, r = dee("POST", S+"test", dict(expression=q))
    check("as in Appian, a whole-table entity query stops at the default limit and names the setting", "query.max-kb" in json.dumps(r), (c, r))
    eq("an administrator raises the entity query limit", adm("PUT", "/suite/api/admin/settings/query.max-kb", {"value": "65536"})[0], 200)
    eq("entity count can be skipped", dee("POST", S+"test", dict(expression=q+".totalCount"))[1]["value"], -1)
    many = Screen(dee,kind="preview",expression=f"""a!localVariables(local!rows:{q}.data,local!i:1,{{
        a!integerField(label:"Number",value:local!i,saveInto:local!i),
        a!textField(label:"At",value:local!rows[local!i].plate,readOnly:true)}})""")
    assert sql("insert into appdata.flt_car(id,plate) select i,'Plate '||i from generate_series(20001,30007)i")
    grouped = q.replace("a!query(", 'a!query(aggregation:a!queryAggregation(a!queryAggregationColumn(field:"id",isGrouping:true())),')
    for label, expression, expected in [
        ("report sums all entity rows","sum("+q+".data.id)",30007*30008//2),
        ("all groups returned","count("+grouped+".data)",30007),
        ("noninitial start","count("+q.replace("(1,-1)","(25001,-1)")+".data)",5007),
        ("explicit batch still bounded","count("+q.replace("(1,-1)","(1,30007)")+".data)",10000)]:
        eq(label,dee("POST",S+"test",dict(expression=expression))[1]["value"],expected)
    assert sql("delete from appdata.flt_car where id>1")
    eq("large snapshot still usable", many.send("Number",20000,node=b)[0],200)
    eq("snapshot preserves the last row",find(many.ui,labelled("At"))["value"],"Plate 20000")
    eq("and restores the default", adm("DELETE", "/suite/api/admin/settings/query.max-kb")[0], 200)
    # A data type or data store named after someone else's table must not open that table
    assert sql("create table appdata.pay_secret(id bigint primary key, amount bigint); insert into appdata.pay_secret values (1, 90000)")
    c, spy = dee("POST", S + "objects", {"kind": "datatype", "name": "pay_secret", "app": mine["uuid"], "fields": [{"name": "id", "type": "Integer", "key": True}, {"name": "amount", "type": "Integer"}]}); assert c == 200, spy
    c, r = dee("POST", S + "objects", {"kind": "dataStore", "name": "FLT Spy", "app": mine["uuid"], "entities": [{"name": "pay", "type": spy["uuid"]}]})
    check("a designer can't make a data store over another application's table", c == 403 and "pay_secret already exists" in json.dumps(r), (c, r))
    o = dee("GET", S + "objects/" + ds)[1]
    c, r = dee("PUT", S + "objects/" + ds, {"version": o["version"], "lists": {"entities": o["data"]["entities"] + [{"name": "pay", "type": spy["uuid"]}]}})
    check("nor add it to one they have", c == 403 and "pay_secret already exists" in json.dumps(r), (c, r))
    eq("nor map a record type to it", dee("POST", S + "objects", {"kind": "recordType", "name": "FLT Peek", "table": "pay_secret", "app": mine["uuid"], "fields": [{"name": "id", "type": "Integer", "key": True}, {"name": "amount", "type": "Integer"}]})[0], 403)
    eq("the table is untouched", sql_one("select count(*) from information_schema.columns where table_schema='appdata' and table_name='pay_secret'"), "2")
    c, r = adm("POST", S + "objects", {"kind": "dataStore", "name": "FLT Pay", "app": mine["uuid"], "entities": [{"name": "pay", "type": spy["uuid"]}]}); check("an administrator can", c == 200, r)
    # Nor may a store reach one by a detour: restoring an old version, or a data type that grows to match a record type
    pay = S + "objects/" + r["uuid"]; first = adm("GET", pay)[1]["version"]
    c, r = adm("PUT", pay, {"version": first, "lists": {"entities": []}}); check("the administrator takes the table away again", c == 200, r)
    c, r = adm("PUT", pay, {"version": adm("GET", pay)[1]["version"], "roles": {k: {"users": ["dee" if "editor" in k.lower() or "author" in k.lower() else "admin"]} for k in adm("GET", pay)[1]["data"]["roles"] if not k.lower().startswith("deny")}}); assert c == 200, r
    first = adm("GET", pay)[1]["version"]
    c, r = adm("PUT", pay, {"version": first, "lists": {"entities": [{"name": "pay", "type": spy["uuid"]}]}}); assert c == 200, r
    first = adm("GET", pay)[1]["version"]
    c, r = adm("PUT", pay, {"version": first, "lists": {"entities": []}}); assert c == 200, r
    c, r = dee("POST", pay + "/restore", {"version": first})
    check("a designer can't bring it back by restoring", c == 403 and "pay_secret already exists" in json.dumps(r), (c, r))
    assert sql("create table appdata.payvault(id bigint primary key, amount bigint); insert into appdata.payvault values (1, 70000)")
    c, vault = adm("POST", S + "objects", {"kind": "recordType", "name": "Vault Pay", "table": "payvault", "importTable": True}); assert c == 200, vault
    c, grow = dee("POST", S + "objects", {"kind": "datatype", "name": "Pay_Vault", "app": mine["uuid"], "fields": [{"name": "id", "type": "Integer", "key": True}]}); assert c == 200, grow
    c, r = dee("POST", S + "objects", {"kind": "dataStore", "name": "FLT Grow", "app": mine["uuid"]}); assert c == 200, r
    path = S + "objects/" + r["uuid"]; entity = [{"name": "grow", "type": grow["uuid"]}]
    c, r = dee("PUT", path, {"version": dee("GET", path)[1]["version"], "lists": {"entities": entity}}); check("a data type of their own gets its own table", c == 200 and sql_one("select to_regclass('appdata.pay_vault')") != "", r)
    kind = S + "objects/" + quote(grow["uuid"], safe=""); o = dee("GET", kind)[1]
    c, r = dee("PUT", kind, {"version": o["version"], "lists": {"fields": o["data"]["fields"] + [{"name": "amount", "type": "Integer"}]}})
    check("adding fields can't turn it into someone else's table", c == 403 and "payvault already exists" in json.dumps(r), (c, r))
    c, r = dee("PUT", path, {"version": dee("GET", path)[1]["version"], "lists": {"entities": []}}); assert c == 200, r
    c, r = dee("PUT", path, {"version": dee("GET", path)[1]["version"], "lists": {"entities": entity}})
    check("whoever's store made a table can add it back", c == 200, r)
    # A store can't be pointed at a free name to wait for someone else's table there
    c, wait = dee("POST", S + "objects", {"kind": "datatype", "name": "flt_later", "app": mine["uuid"], "fields": [{"name": "id", "type": "Integer", "key": True}]}); assert c == 200, wait
    c, r = dee("POST", S + "objects", {"kind": "dataStore", "name": "FLT Later", "app": mine["uuid"], "entities": [{"name": "later", "type": wait["uuid"]}]})
    check("creating a data store makes its tables", c == 200 and sql_one("select to_regclass('appdata.flt_later')") != "", r)
    c, r = dee("POST", S + "objects", {"kind": "dataStore", "name": "FLT Nothing", "app": mine["uuid"], "entities": [{"name": "none", "type": "{urn:com:appian:types:FLT}Missing"}]})
    check("and needs its data types to be there", c == 400 and "isn't here" in json.dumps(r), (c, r))
    # Changing one field of a row leaves the table's other required columns alone
    assert sql("alter table appdata.flt_car alter column plate set not null")
    one_field = Screen(dee, kind="preview", expression=f'a!buttonWidget(label: "Save", saveInto: a!writeToDataStoreEntity(dataStoreEntity: cons!FLT_DSE_cars, valueToStore: a!map(id: 1, seats: 9)))')
    c, r = one_field.send("Save")
    eq("a partial update works beside a required column", (c, sql_one("select plate||' '||seats from appdata.flt_car where id=1")), (200, "AB 123 9"))
    assert sql("alter table appdata.flt_car alter column plate drop not null; update appdata.flt_car set seats=5 where id=1")
    def many(values, extra=""):
        x = Screen(dee, kind="preview", expression=f"""a!localVariables(local!out,{{a!textField(label:"Out",value:local!out,readOnly:true),a!buttonWidget(label:"Save",
            saveInto:a!writeToMultipleDataStoreEntities(valuesToStore:{{{values}}},onSuccess:a!save(local!out,fv!storedValues[2].data[1].seats),onError:a!save(local!out,"no: "&fv!errorMessage)))}})""")
        x.send("Save"); return find(x.ui, labelled("Out"))["value"]
    car_data = lambda id, seats: f'a!entityData(entity:cons!FLT_DSE_cars,data:a!map(id:{id},seats:{seats}))'
    eq("write to several entities at once", (str(many(car_data(1, 6) + "," + car_data(1, 7))), sql_one("select seats from appdata.flt_car where id=1")), ("7", "7"))
    assert sql("alter table appdata.flt_car add constraint few_seats check (seats<50)")
    refused = many(car_data(1, 8) + "," + car_data(1, 60))
    check("one bad value leaves all of them", "no: " in str(refused) and sql_one("select seats from appdata.flt_car where id=1") == "7", refused)
    assert sql("alter table appdata.flt_car drop constraint few_seats")
    assert sql("update appdata.flt_car set seats=5 where id=1")
    eq("two data stores can't share a name", dee("POST", S + "objects", {"kind": "dataStore", "name": "FLT DS", "app": mine["uuid"]})[0], 400)

    c, caller = dee("POST", S + "objects", dict(kind="interface", name="FLT_Saved", app=mine["uuid"],
        expression="rule!FLT_Edit(retired:1/0)"))
    eq("save a caller with a retired input", c, 200)
    display = dee("GET", S + "objects/" + caller["uuid"])[1]["data"]["definition"]
    preview = dict(kind="preview", interface=caller["uuid"], expression=display)
    eq("unchanged preview ignores the retired argument without running it", dee("POST", "/suite/api/screen", preview)[0], 200)
    preview["expression"] = display.replace("retired", "typo")
    eq("new input mistakes still fail", dee("POST", "/suite/api/screen", preview)[0], 400)

    path = S + "objects/" + ds
    before = dee.raw("GET", path + "/xml")[1]
    version = dee("GET", path)[1]["version"]
    eq("save without entity edits", dee("PUT", path, dict(version=version, change={}))[0], 200)
    eq("no data store metadata changes", dee.raw("GET", path + "/xml")[1], before)

    c, _ = dee("POST", S + "objects", dict(kind="rule", name="FLT_Choices", app=mine["uuid"],
        params=[dict(name="prefix", type="Text")], expression="a!dataSubset(data:{ri!prefix},identifiers:{1})"))
    eq("create a suggestion rule", c, 200)
    picker = Screen(dee, kind="preview", expression='a!localVariables(local!v,a!pickerFieldCustom(label:"Plate",value:local!v,saveInto:local!v,suggestFunction:rule!FLT_Choices(_)))')
    def suggest_event(**kwargs):
        return dee("POST", "/suite/api/event", dict(screen=picker.r["screen"], id=find(picker.ui, labelled("Plate"))["#id"], **kwargs))
    eq("picker suggestion has only a label", suggest_event(suggest="AZ")[1]["suggestions"], [{"label":"AZ"}])
    eq("refuse an identifier outside the suggestions", suggest_event(value=dict(keep=[], add=dict(q="AZ", at=1, label="AZ")))[0], 400)
    eq("suggesting didn't spend the revision", suggest_event(value=dict(keep=[], add=dict(q="AZ", at=0, label="AZ")))[0], 200)

    query = 'a!queryEntity(entity: cons!FLT_DSE_cars, query: a!query(%s, pagingInfo: a!pagingInfo(1, 10))).data'
    selection = 'selection: a!querySelection(columns: {a!queryColumn(field: "plate")})'
    eq("entity projection omits unchecked fields", dee("POST", S+"test", {"expression":query % selection})[1]["value"], [{"plate":"AB 123"}])
    aggregate = 'aggregation: a!queryAggregation(aggregationColumns: {a!queryAggregationColumn(field: "plate", isGrouping: true), a!queryAggregationColumn(field: "seats", alias: "max1", aggregationFunction: "MAX")})'
    eq("entity aggregation returns each group and its measure", dee("POST", S+"test", {"expression":query % aggregate})[1]["value"], [{"plate":"AB 123","max1":5}])

    duplicate = 'selection: a!querySelection(columns: {a!queryColumn(field: "plate"), a!queryColumn(field: "seats", alias: "PLATE")})'
    eq("duplicate alias including default name refused",dee("POST",S+"test",dict(expression=query % duplicate))[0],400)
    eq("duplicate aggregation alias refused",dee("POST",S+"test",dict(expression=query % aggregate.replace("max1","plate")))[0],400)
    eq("list into a scalar field refused",dee("POST",S+"test",dict(expression='type!FLT_Car(seats: {3,4})'))[0],400)
    eq("list into a list field still works",dee("POST",S+"test",dict(expression='count(type!FLT_Car(drivers: {"ana","ben"}).drivers)'))[1]["value"],2)

    section("Nested entity fields")
    def fleet_type(name, cols):
        c, result = dee("POST",S+"objects",dict(kind="datatype",name="FLT_"+name,app=mine["uuid"],fields=cols))
        assert c == 200, result
        return result["uuid"]
    place = fleet_type("Place",[dict(name="codes",type="Integer",list=True),dict(name="city",type="Text"),dict(name="bays",type="Integer")])
    garage = fleet_type("Garage",[dict(name="site",type=place),dict(name="tags",type="Text",list=True),dict(name="sites",type=place,list=True)])
    depot = fleet_type("Depot",[dict(name="id",type="Integer",key=True),dict(name="garage",type=garage),dict(name="stops",type=place,list=True),dict(name="nums",type="Integer",list=True)])
    stores = dee("GET",S+"objects/"+ds)[1]
    c, result = dee("PUT",S+"objects/"+ds,dict(version=stores["version"],lists=dict(entities=stores["data"]["entities"]+[dict(name="depots",type=depot)])))
    assert c == 200, result
    depot_id = next(e["uuid"] for e in dee("GET",S+"objects/"+ds)[1]["data"]["entities"] if e["name"]=="depots")
    c, const = dee("POST",S+"objects",dict(kind="constant",name="FLT_DEPOTS",app=mine["uuid"],type="DataStoreEntity",value=[depot_id+"@"+ds]))
    assert c == 200, const
    val = '{type!FLT_Depot(id: 11, garage: type!FLT_Garage(site: type!FLT_Place(city: "A_1", bays: 12), sites: {type!FLT_Place(city:"East",bays:20,codes:{7,8}),type!FLT_Place(city:"West",bays:11)})), a!map(id: 12, nums:{2,10}, stops:{a!map(city:"North",bays:7)}, garage: a!map(site: a!map(city: "Ax1", bays: 2))), a!map(id: 13)}'
    save = model("FLT Depots", [], [step(0,"core.0","Start",[1]), step(1,"appian.system.smart-services.write-to-data-store","Save",[2],
        params=[P_("DataStoreEntity","cons!FLT_DEPOTS"),P_("ErrorOccurred","false"),P_("ValueToStore",val)]), step(2,"core.1","End",[])])
    eq("write nested values",started(save,{})["status"],"completed")
    for title, values in [("Empty",[P_("ValueToStore","{}")]),("Ambiguous",[P_("First","a!map(id:91)"),P_("Second","a!map(id:92)")])]:
        invalid = model("FLT "+title, [], [step(0,"core.0","Start",[1]),step(1,"appian.system.smart-services.write-to-data-store","Save",[2],
            params=[P_("DataStoreEntity","cons!FLT_DEPOTS"),*values]),step(2,"core.1","End",[])])
        eq("reject "+title+" entity input",started(invalid,{})["status"],"paused")
    eq("no partial entity writes",sql_one("select count(*) from appdata.flt_depot"),"3")
    def depot_query(path,op,value):
        expr = f'a!queryEntity(entity: cons!FLT_DEPOTS, query: a!query(filter: a!queryFilter(field: "{path}", operator: "{op}", value: {value}), pagingInfo: a!pagingInfo(1, 1)))'
        return dee("POST",S+"test",dict(expression=expr),node=b)
    c, result = depot_query("garage.site.BAYS",">","9")
    assert c == 200, result
    subset = result["value"]
    eq("numeric nested comparison and round trip", (subset["totalCount"],subset["data"][0]["garage"]["site"]["bays"]), (1,12))
    eq("literal underscore in nested search",depot_query("garage.site.city","includes",'"_"')[1]["value"]["identifiers"],[11])
    eq("absent parent is null",depot_query("garage.site.city","is null","null")[1]["value"]["identifiers"],[13])
    for op, value in [("<>", '"East"'), ("not in", '{"West","North"}'), ("is null", "null"), ("not starts with", '"Eas"'), ("not includes", '"ast"')]:
        eq("exclude whole list " + op, depot_query("garage.sites.city",op,value)[1]["value"]["totalCount"],2)
    totals = """a!queryEntity(cons!FLT_DEPOTS, a!query(aggregation:a!queryAggregation({
        a!queryAggregationColumn(field:"garage.site.CITY",isGrouping:true),
        a!queryAggregationColumn(field:"garage.site.bays",alias:"total",aggregationFunction:"SUM")}),
        filter:a!queryFilter("garage.site.bays",">",0),
        pagingInfo:a!pagingInfo(1,1,a!sortInfo("total",false))))"""
    result = dee("POST",S+"test",dict(expression=totals))[1]["value"]
    eq("group and total scalar leaves before paging",(result["totalCount"],result["data"]),(2,[{"city":"A_1","total":12}]))
    result = dee("POST",S+"test",dict(expression=totals.replace("garage.site.bays","garage.sites.bays")))[1]
    eq("sum nested collection",result["value"]["data"],[dict(city="A_1",total=31)])
    eq("filter and read typed top-level lists",depot_query("stops.bays","=","7")[1]["value"]["data"][0]["nums"],[2,10])
    eq("compare primitive list numerically",depot_query("nums",">","9")[1]["value"]["identifiers"],[12])
    eq("sum primitive list",dee("POST",S+"test",dict(expression=totals.replace("garage.site.bays","nums")))[1]["value"]["data"],[dict(city="Ax1",total=12)])
    by_city = totals.replace("garage.site.CITY","garage.sites.city").replace("garage.site.bays","garage.sites.bays")
    grouped = dee("POST",S+"test",dict(expression=by_city))[1]["value"]
    eq("group and measure siblings from one list",(grouped["totalCount"],grouped["data"]),(2,[dict(city="East",total=20)]))
    nested = by_city.replace("garage.sites.city","garage.sites.codes").replace("garage.sites.bays","id").replace('"SUM"','"COUNT"').replace('filter:a!queryFilter("id",">",0),','').replace('1,1,a!sortInfo','1,-1,a!sortInfo')
    eq("keep parents at each empty list level",dee("POST",S+"test",dict(expression=nested))[1].get("value",{}).get("data"),
       [dict(codes=None,total=3),dict(codes=7,total=1),dict(codes=8,total=1)])
    # East appears twice on one parent. Both bays count, but its nums contribute
    # just once to East and once to West. Equal numbers are still separate items.
    assert sql("""insert into appdata.flt_depot(id,stops,nums) values
        (21,'[{"city":"East","bays":1,"codes":[7,7]},{"city":"East","bays":2,"codes":[]},{"city":"West","bays":3}]','[2,2,5]'),
        (22,'[{"city":"East","bays":4}]','[5]'),
        (23,'[{"city":"South","bays":6}]','[]'),
        (24,'[]','[8]')""")
    separate = """a!queryEntity(cons!FLT_DEPOTS,a!query(aggregation:a!queryAggregation({
        a!queryAggregationColumn(field:"nums",alias:"n",aggregationFunction:"COUNT"),
        a!queryAggregationColumn(field:"stops.city",isGrouping:true),
        a!queryAggregationColumn(field:"stops.bays",alias:"bays",aggregationFunction:"SUM"),
        a!queryAggregationColumn(field:"id",alias:"parents",aggregationFunction:"COUNT"),
        a!queryAggregationColumn(field:"nums",alias:"total",aggregationFunction:"SUM"),
        a!queryAggregationColumn(field:"nums",alias:"mean",aggregationFunction:"AVG"),
        a!queryAggregationColumn(field:"nums",alias:"low",aggregationFunction:"MIN"),
        a!queryAggregationColumn(field:"nums",alias:"high",aggregationFunction:"MAX"),
        a!queryAggregationColumn(field:"nums",alias:"different",aggregationFunction:"DISTINCT_COUNT")}),
        filter:a!queryFilter("id",">",20),pagingInfo:a!pagingInfo(1,-1,a!sortInfo("n",false))))"""
    def depot_report(expr):
        c, r = dee("POST",S+"test",dict(expression=expr))
        assert c == 200, r
        return r["value"]
    expected = [dict(city="East",bays=7,parents=2,n=4,total=14,mean=3.5,low=2,high=5,different=2),
                dict(city="West",bays=3,parents=1,n=3,total=9,mean=3,low=2,high=5,different=2),
                dict(city=None,bays=None,parents=1,n=1,total=8,mean=8,low=8,high=8,different=1),
                dict(city="South",bays=6,parents=1,n=0,total=None,mean=None,low=None,high=None,different=0)]
    eq("measure each separate list once per parent and group",depot_report(separate)["data"],expected)
    page = depot_report(separate.replace("1,-1,a!sortInfo","2,1,a!sortInfo"))
    eq("page by separate list count",(page["totalCount"],page["data"]),(4,expected[1:2]))
    late = depot_report(separate.replace("1,-1,a!sortInfo","5,1,a!sortInfo"))
    eq("empty page retains group count",(late["totalCount"],late["data"]),(4,[]))
    pairs = separate.replace('alias:"bays",aggregationFunction:"SUM"','isGrouping:true')
    eq("each distinct city and bay pair gets its own list",[(r["bays"],r["n"]) for r in depot_report(pairs)["data"] if r["city"]=="East"],[(1,3),(2,3),(4,1)])
    codes = """a!queryEntity(cons!FLT_DEPOTS,a!query(aggregation:a!queryAggregation({
        a!queryAggregationColumn(field:"stops.codes",isGrouping:true),
        a!queryAggregationColumn(field:"nums",alias:"n",aggregationFunction:"COUNT")}),
        filter:a!queryFilter("id",">",20),pagingInfo:a!pagingInfo(1,-1,a!sortInfo("n",false))))"""
    eq("empty inner lists share the null group once per parent",depot_report(codes)["data"],[dict(codes=None,n=5),dict(codes=7,n=3)])
    reverse = codes.replace('"stops.codes",isGrouping','"nums",isGrouping').replace('"nums",alias','"stops.codes",alias')
    eq("duplicate primitive groups keep repeated measurements",depot_report(reverse)["data"],[dict(nums=2,n=2),dict(nums=5,n=2),dict(nums=8,n=0),dict(nums=None,n=0)])
    c, r = dee("POST",S+"test",dict(expression=codes.replace('alias:"n",aggregationFunction:"COUNT"','alias:"n",isGrouping:true')))
    check("two list groupings remain ambiguous",c == 400 and "one list at a time" in str(r),r)
    assert sql("delete from appdata.flt_depot where id between 21 and 24")
    c, r = dee("POST",S+"test",dict(expression=by_city.replace("garage.sites.bays","garage.sites.codes")))
    check("explain overlapping list paths",c == 400 and "share a list" in str(r),r)
    eq("filter runs before paging",depot_query("garage.site.bays","in","{2,12}")[1]["value"]["totalCount"],2)
    assert sql("insert into appdata.flt_depot(id,garage) values (14,'[site=[city=Old, bays=20], tags=A; B]'),(15,'[site=[city=Unreadable, bays=bad]]')")
    # Count statements independently, including the final partial batch.
    assert sql("""insert into appdata.flt_depot(id,garage)
        select i, format('[site=[city=Depot %s, bays=%s]]', i, i) from generate_series(101,350) i;
        create table migration_updates (n integer);
        create function count_batch() returns trigger language plpgsql as $$
        begin insert into migration_updates select count(*) from changed; return null; end $$;
        create trigger count_updates after update on appdata.flt_depot
        referencing new table as changed for each statement execute function count_batch();
        alter table appdata.flt_car drop column drivers;
        update pp_setting set value='5' where key='schema'""")
    exercise_embedded_preview(a, sql, sql_one)
    migrated = a.cli("migrate")
    assert migrated.returncode == 0, migrated.stderr
    eq("no second conversion pending",json.loads(a.cli("check-embedded","--json").stdout)["columns"],[])
    eq("schema 7 adds the missing list to existing entities",sql_one("select count(*) from appdata.flt_car where drivers is null"),"1")
    summary = "appdata.flt_depot.garage converted 251, skipped 1"
    check("migration reports converted and skipped values",summary in migrated.stdout, migrated.stdout)
    check("server log warns about skipped values",any("WARN" in line and summary in line for line in a.cli("logs","server").stdout.splitlines()))
    eq("one update per nonempty batch",sql_one("select count(*),sum(n),max(n) from migration_updates"),"3|251|100")
    eq("all batch values reach the correct rows",sql_one("""select count(*) from appdata.flt_depot where id between 101 and 350
        and garage::jsonb=jsonb_build_object('site',jsonb_build_object('city','Depot '||id,'bays',id))"""),"250")
    assert sql("""drop trigger count_updates on appdata.flt_depot; drop function count_batch(); drop table migration_updates;
        delete from appdata.flt_depot where id between 101 and 350""")
    eq("legacy nested number counted before paging",depot_query("garage.site.bays",">","9")[1]["value"]["totalCount"],2)
    eq("legacy embedded row matches by city",depot_query("garage.site.city","=",'"Old"')[1]["value"]["identifiers"],[14])
    eq("malformed display text is left alone",sql_one("select garage from appdata.flt_depot where id=15"),"[site=[city=Unreadable, bays=bad]]")
    eq("malformed and absent parents still count as missing",depot_query("garage.site.city","is null","null")[1]["value"]["totalCount"],2)
    rerun = a.cli("migrate")
    check("migration totals only appear on upgrade",rerun.returncode == 0 and summary not in rerun.stdout)
    eq("legacy lists survive a second migration",sql_one("select garage::json #>> '{tags,1}' from appdata.flt_depot where id=14"),"B")
    eq("storage uses schema keys",sql_one("select garage::json #>> '{site,city}' from appdata.flt_depot where id=11"),"A_1")
    eq("scalar list membership",depot_query("garage.tags","=",'"B"')[1]["value"]["identifiers"],[14])
    matches = depot_query("garage.sites.bays",">","10")[1]["value"]
    eq("multiple matching children count once",(matches["totalCount"],matches["identifiers"]),(1,[11]))
    def projected(sort, start=1):
        expr = f'''a!queryEntity(cons!FLT_DEPOTS, a!query(selection:a!querySelection({{
            a!queryColumn("garage.site.BAYS"),a!queryColumn("garage.sites.city","places")}}),
            pagingInfo:a!pagingInfo({start},1,a!sortInfo("{sort}",false))))'''
        return dee("POST",S+"test",dict(expression=expr),node=b)[1]["value"]
    second = projected("garage.site.bays",2)
    eq("sort numerically before paging and preserve identifiers",(second["totalCount"],second["identifiers"]),(5,[11]))
    eq("project selected leaves in list order",second["data"],[{"bays":12,"places":["East","West"]}])
    eq("sort by greatest list entry",projected("garage.sites.bays")["identifiers"],[11])
    for bad in ["garage.site.missing", "garage.tags.city", "id.city", "garage..city"]:
        eq("invalid nested filter "+bad, depot_query(bad,"=","1")[0],400)

    section("Data type versions")
    plate = 'type!FLT_Car(1, "old", "7").plate'
    count_cols = 'count(a!keys(a!queryEntity(entity: cons!FLT_DSE_cars, query: a!query(pagingInfo: a!pagingInfo(1, 1))).data[1]))'
    versioned = model("FLT Version check", [("result","Text")], [
        step(0, "core.0", "Start", [1]),
        step(1, "internal.17", "Check type", [2], assignees=[{"kind":"user","value":"admin"}],
             form={"expression": 'a!formLayout(label: '+plate+', buttons: a!buttonLayout(primaryButtons: a!buttonWidget(label: "Done", submit: true)))', "interface":None, "inputs":[]}),
        step(2, "internal.16", "Read", [3], runAsDesigner=True,
             outputs=[{"target":"result", "expr": plate + ' & "/" & ' + count_cols}]),
        step(3, "core.1", "End", [])])
    def wait_for_type():
        pid = adm("POST", f"{S}objects/{versioned}/start", {"inputs":{}})[1]["id"]
        return pid, int(sql_one(f"select id from pp_task where process={pid}"))
    def save_car(cols):
        path = S+"objects/"+enc(car)
        v = dee("GET", path)[1]["version"]
        c, r = dee("PUT", path, {"version":v, "lists":{"fields":cols}}, node=b)
        assert c == 200, r
    old_car = wait_for_type()
    eq("only the directly constructed type is pinned",json.loads(sql_one(f"select type_versions from pp_process where id={old_car[0]}")),{car:2})
    save_car([fields[0], fields[3], fields[1]])
    new_car = wait_for_type()
    save_car(fields)
    for (pid, tid), label, result in [(old_car,"old","old/4"), (new_car,"7","7/3")]:
        task_form = Screen(adm, kind="task", id=tid)
        eq("task sees the field order from process start", task_form.ui["label"], label)
        eq("finish with an archived data type", task_form.send("Done")[0], 200)
        run = adm("GET", f"{S}process/{pid}")[1]
        eq("resumed designer step uses the matching entity columns", (run["status"],run["variables"]["result"]), ("completed",result))

    save_car(fields + [dict(name="memo", type="Text")])
    eq("editing a published type adds its column without losing rows", sql_one("select plate from appdata.flt_car where memo is null and id=1"), "AB 123")
    save_car(fields)

    section("Only reachable types are pinned")
    def pins(pid):
        return json.loads(sql_one(f"select type_versions from pp_process where id={pid}") or "null")
    def launch(mid):
        return adm("POST",f"{S}objects/{mid}/start",{"inputs":{}})[1]["id"]
    old_type = fleet_type("Archive",[dict(name="amount",type="Integer")])
    unused = fleet_type("Spare",[dict(name="other",type="Text")])
    path = S + "objects/" + enc(unused)
    before = dee.raw("GET", path + "/xml")[1]
    version = dee("GET", path)[1]["version"]
    eq("save without field edits", dee("PUT", path, dict(version=version, change={}))[0], 200)
    eq("no XSD annotations change", dee.raw("GET", path + "/xml")[1], before)
    child = model("FLT Child", [("depot",depot)], [step(0,"core.0","Start",[1]),step(1,"core.1","End",[])])
    parent = model("FLT Parent", [], [step(0,"core.0","Start",[1]),
        step(1,"papillon.receive-message","Wait",[2],params=[P_("Correlation",'"type!FLT_Spare"')]),
        step(2,"internal.38","Sub",[3],sub=dict(model=child,asynchronous=False,inputs=[],outputs=[])),step(3,"core.1","End",[])])
    parent_id = launch(parent)
    eq("include child variable and its nested field types only",sorted(pins(parent_id)),sorted([depot,garage,place]))
    assert sql(f"update pp_process set type_versions=null where id={parent_id}")
    assert a.cli("migrate").returncode == 0
    eq("migration also follows dependencies",sorted(pins(parent_id)),sorted([depot,garage,place]))
    by_entity = model("FLT By entity", [("count","Integer")], [step(0,"core.0","Start",[1]),
        step(1,"papillon.receive-message","Wait",[2],params=[P_("Correlation",'"depots"')]),
        step(2,"internal.16","Read",[3],outputs=[dict(target="count",expr='a!queryEntity(entity: cons!FLT_DEPOTS, query: a!query(pagingInfo: a!pagingInfo(1,1))).totalCount')]),
        step(3,"core.1","End",[])])
    eq("entity constant excludes other entities in its store",sorted(pins(launch(by_entity))),sorted([depot,garage,place]))
    c, api = dee("POST",S+"objects",dict(kind="integration",name="FLT_Outbound",app=mine["uuid"]))
    assert c == 200, api
    config = {"relativePath":{"$expr":"type!FLT_Place().city"}, "headers":[{"name":"x-test","value":{"$expr":"type!FLT_Archive().amount"}}], "body":"type!FLT_Spare()"}
    c, r = dee("PUT",S+"objects/"+api["uuid"],dict(version=1,config=config))
    assert c == 200, r
    by_call = model("FLT By call", [], [step(0,"core.0","Start",[1]),
        step(1,"papillon.receive-message","Wait",[2],params=[P_("Correlation",'"outbound"')]),
        step(2,"internal3.integration","Call",[3],params=[P_("Integration",json.dumps(api["uuid"]))]),step(3,"core.1","End",[])])
    eq("pin expressions inside integration settings only",pins(launch(by_call)),{old_type:1,place:1})
    c, rule = dee("POST",S+"objects",dict(kind="rule",name="FLT_archivedAmount",app=mine["uuid"],expression='type!FLT_Archive("42").amount'))
    assert c == 200, rule
    archived = model("FLT Archived", [("answer","Integer")], [step(0,"core.0","Start",[1]),
        step(1,"internal.17","Wait",[2],assignees=[dict(kind="user",value="admin")],
             form=dict(expression='a!formLayout(label: "Check", buttons: a!buttonLayout(primaryButtons: a!buttonWidget(label: "Done", submit: true)))',interface=None,inputs=[])),
        step(2,"internal.16","Call rule",[3],outputs=[dict(target="answer",expr="rule!FLT_archivedAmount()")]),step(3,"core.1","End",[])])
    pid = launch(archived)
    eq("rule dependency only",pins(pid),{old_type:1})
    tid = int(sql_one(f"select id from pp_task where process={pid}"))
    kept = launch(archived)
    kept_task = int(sql_one(f"select id from pp_task where process={kept}"))
    archive_path = S+"objects/"+enc(old_type)
    assert dee("PUT",archive_path,dict(version=1,lists=dict(fields=[dict(name="other",type="Text")])))[0] == 200
    current = adm("GET",S+"objects/"+archived)[1]
    current["model"]["pvs"].append(dict(name="newVar",type=place,parameter=False,required=False,hidden=False,value=None))
    assert adm("PUT",S+"objects/"+archived,dict(version=current["version"],model=current["model"]))[0] == 200
    eq("upgrade a waiting process",adm("POST",f"/suite/api/admin/processes/{pid}/upgrade",{})[0],200)
    # The new version was saved against today's types, so an upgraded process runs with them
    eq("upgrade pins today's types",pins(pid),{old_type:2,place:1})
    eq("delete the pinned type",adm("DELETE",S+"objects/"+enc(old_type)+"?force=1",node=b)[0],200)
    eq("finish after deleting a pinned type",Screen(adm,kind="task",id=kept_task).send("Done")[0],200)
    eq("upgraded instance is still waiting with its own pins",pins(pid),{old_type:2,place:1})
    eq("deleted positional constructor still uses its archived fields",adm("GET",f"{S}process/{kept}")[1]["variables"]["answer"],42)
    eq("completion releases type history",pins(kept),None)

    section("Validation groups")
    form = Screen(adm, kind="preview", expression="""a!localVariables(local!name, local!email, local!step: 1, {
      a!textField(label: "Name", value: local!name, saveInto: local!name, required: true, validationGroup: "first"),
      a!textField(label: "Email", value: local!email, saveInto: local!email, required: true, validations: if(and(a!isNotNullOrEmpty(local!email), find("@", local!email) = 0), "Enter an email address", null)),
      a!richTextDisplayField(label: "Step", value: local!step),
      a!buttonWidget(label: "Next", saveInto: a!save(local!step, 2), validationGroup: "first"),
      a!buttonWidget(label: "Check", saveInto: {}, validate: true),
      a!buttonWidget(label: "Finish", submit: true)})""")
    c, r = form.send("Next"); check("a button checks only its own validation group", c == 200 and [p_["message"] for p_ in r.get("problems", [])] == ["Name is required"], r)
    form.send("Name", "Ana"); c, r = form.send("Next"); check("and goes on once that group is valid, whatever else is empty", c == 200 and not r.get("problems") and find(r["ui"], labelled("Step"))["value"] == 2, r)
    c, r = form.send("Check"); check("validate: true checks the rest without submitting", len(r.get("problems", [])) == 1, r)
    form.send("Email", "not an address"); c, r = form.send("Finish"); check("submitting checks fields in no group", any("email address" in p_["message"] for p_ in r.get("problems", [])), r)
    form.send("Email", "ana@example.com"); c, r = form.send("Finish"); check("and goes through when they pass", c == 200 and not r.get("problems"), r)

    grouped = Screen(adm, kind="preview", expression="""a!localVariables(local!a, local!b, local!result, {
      a!textField(label: "First", value: local!a, saveInto: local!a, required: true, VALIDATIONGROUP: " Address "),
      a!textField(label: "Second", value: local!b, saveInto: local!b, validationGroup: "contact",
        validations: if(a!isNullOrEmpty(local!b), a!validationMessage(message: "Add a contact"), null)),
      a!textField(label: "Notes", saveInto: local!b, required: true),
      a!richTextDisplayField(label: "Result", value: local!result),
      a!buttonWidget(label: "Address", validationGroup: "address", submit: true, saveInto: a!save(local!result, "sent")),
      a!buttonWidget(label: "Contact", validationGroup: "CONTACT", validate: true),
      a!buttonWidget(label: "Cancel", validationGroup: "contact", validate: false, submit: true, saveInto: a!save(local!result, "cancelled"))
    })""")
    c, r = grouped.send("Address")
    eq("a grouped submit checks its own required field", [x["message"] for x in r.get("problems", [])], ["First is required"])
    c, r = grouped.send("Contact")
    eq("a different group reports only its custom validation", [x["message"] for x in r.get("problems", [])], ["Add a contact"])
    c, r = grouped.send("Cancel")
    check("explicit validate false skips the named group", c == 200 and not r.get("problems") and find(r["ui"], labelled("Result"))["value"] == "cancelled", r)
    grouped.send("First", "One")
    c, r = grouped.send("Address")
    check("grouped submit saves despite another invalid group and an ungrouped required field", c == 200 and not r.get("problems") and find(r["ui"], labelled("Result"))["value"] == "sent", r)

    section("Portals")
    PA, anon = "/suite/portal-api/jobs", Client(a)
    c, r = dee("POST", S + "objects", {"kind": "interface", "name": "FLT_Welcome", "app": mine["uuid"]}); face = r["uuid"]; o = dee("GET", S + "objects/" + face)[1]
    reader = adm("POST", S+"objects", {"kind":"processModel", "name":"FLT Read File", "app":mine["uuid"]})[1]["uuid"]
    obj = adm("GET", S+"objects/"+reader)[1]
    graph = obj["model"]
    graph["pvs"] = [dict(name=k, type=t, parameter=True, required=False, hidden=False, value=None) for k,t in [("file","Document"),("size","Integer")]]
    graph["nodes"] = [step(0,"core.0","Start",[1]), step(1,"internal.16","Read",[2],outputs=[dict(target="size",expr='document(pv!file,"size")')]),
        step(2,"papillon.generate-pdf","Receipt",[3],params=[P_("Name",'"Visitor receipt"'),P_("Interface",'"Submitted"')]),
        step(3,"core.1","End",[])]
    assert adm("PUT", S+"objects/"+reader, {"version":obj["version"], "model":graph, "roles":{"INITIATOR":{"users":["zed"]}}})[0] == 200
    welcome = f"""a!localVariables(local!n: 0, local!doc: null(), {{
        a!fileUploadField(label: "CV", value: local!doc, saveInto: local!doc),
        a!buttonWidget(label: "Send", saveInto: a!startProcess(processModel: "{reader}", processParameters: a!map(file: local!doc),
          onSuccess: a!save(local!n, fv!processInfo.pv.size))),
        a!richTextDisplayField(value: "Hello " & loggedInUser()),
        a!buttonWidget(label: "Count", saveInto: a!save(local!n, local!n + 1)),
        a!textField(label: "Total", value: local!n, readOnly: true)}})"""
    c, r = dee("PUT", S + "objects/" + face, {"version": o["version"], "change": {"expression": welcome}}); assert c == 200, r
    c, r = dee("POST", S + "objects", {"kind": "portal", "name": "Jobs", "url": "jobs", "app": mine["uuid"]}); check("a designer makes a portal", c == 200, r); po = r.get("uuid")
    # A designer can still edit a portal saved before the two opt-in settings existed.
    assert sql(f"update pp_object set data=data-'uploads'-'captchaSite',rev=nextval('pp_rev') where uuid='{po}'")
    o = dee("GET", S + "objects/" + po)[1]
    eq("a designer cannot enable uploads", dee("PUT", S+"objects/"+po, {"version":o["version"], "portal":{"uploads":True}})[0], 403)
    c, r = dee("PUT", S + "objects/" + po, {"version": o["version"], "portal": {"pages": [{"name": "Welcome", "url": "welcome", "target": face}]}}); check("and gives it a page", c == 200, r); o = dee("GET", S + "objects/" + po)[1]
    eq("but can't publish it", dee("PUT", S + "objects/" + po, {"version": o["version"], "portal": {"published": True}})[0], 403)
    eq("nor choose who visitors act as", dee("PUT", S + "objects/" + po, {"version": o["version"], "portal": {"serviceAccount": "zed"}})[0], 403)
    eq("an unpublished portal isn't there", anon("GET", PA)[0], 404)
    eq("a designer can't be its service account", adm("PUT", S + "objects/" + po, {"version": o["version"], "portal": {"serviceAccount": "dee", "published": True}})[0], 400)
    c, r = adm("PUT", S + "objects/" + po, {"version": o["version"], "portal": {"serviceAccount": "zed", "published": True, "uploads": True, "cssProfile": "Public & Co"}}); check("an administrator publishes it with a basic user", c == 200, r)
    eq("portal sends only the selected styles", anon("GET", PA)[1]["cssProfile"], {"labelColor": "#012345"})
    eq("anyone opens it without signing in", anon("GET", PA)[1].get("pages"), [{"name": "Welcome", "url": "welcome"}])
    check("and the page is served", anon.raw("GET", "/suite/portal/jobs/welcome")[0] == 200)
    c, r = anon("POST", PA + "/screen", {"page": "welcome"}); check("its page runs as the service account", c == 200 and "Hello zed" in json.dumps(r["ui"]), r)
    btn_ = find(r["ui"], labelled("Count")); c, r2 = anon("POST", PA + "/event", {"screen": r["screen"], "revision": r["revision"], "id": btn_["#id"], "value": None})
    check("and answers clicks", c == 200 and find(r2["ui"], labelled("Total"))["value"] == 1, r2)
    eq("a screen that isn't the portal's is refused", anon("POST", PA + "/event", {"screen": "not-a-screen", "revision": 0, "id": 1, "value": None})[0], 404)
    eq("an unknown page is refused", anon("POST", PA + "/screen", {"page": "admin"})[0], 400)
    def visitor_upload(data, screen=r["screen"], node=a):
        return anon("POST", PA+"/upload", b'--up\r\nContent-Disposition: form-data; name="file"; filename="cv.pdf"\r\n\r\n'+data+b'\r\n--up--\r\n', content_type="multipart/form-data; boundary=up", x_portal_screen=screen, node=node)
    import http.client
    conn = http.client.HTTPConnection("127.0.0.1", a.port, timeout=5)
    conn.putrequest("POST", PA+"/%75pload")
    conn.putheader("Content-Length", str(10*1024*1024+1))
    conn.endheaders()
    eq("portal rejects oversized request before reading the body", conn.getresponse().status, 413)
    conn.close()
    conn = http.client.HTTPConnection("127.0.0.1", a.port, timeout=5)
    conn.request("POST", PA+"/upload", iter([b"x"*65536]*161), encode_chunked=True)
    eq("portal also caps chunked requests", conn.getresponse().status, 413)
    conn.close()
    eq("reject a portal file one byte over", visitor_upload(b"%PDF-"+b"x"*(10*1024*1024-4))[0], 413)
    eq("accept exactly 10 MB plus multipart headers", visitor_upload(b"%PDF-"+b"x"*(10*1024*1024-5))[0], 200)
    eq("reject a mismatched file", visitor_upload(b"hello")[0], 400)
    c, files = visitor_upload(b"%PDF-1.7")
    assert c == 200, files
    doc = files[0]["id"]
    def attach(screen, revision):
        return anon("POST", PA+"/event", {"screen":screen["screen"], "revision":revision, "id":find(screen["ui"], labelled("CV"))["#id"], "value":[doc]})[0]
    eq("another visitor cannot attach it", attach(anon("POST", PA+"/screen", {"page":"welcome"})[1], 0), 400)
    eq("the visitor can attach it", attach(r, 1), 200)
    c, sent = anon("POST", PA+"/event", {"screen":r["screen"], "revision":2, "id":find(r["ui"], labelled("Send"))["#id"], "value":None})
    check("a process on this form reads the file size", c == 200 and find(sent["ui"], labelled("Total"))["value"] == 8, sent)
    eq("no direct download", adm("GET", "/suite/api/documents/"+doc)[0], 403)
    eq("no version download", adm("GET", "/suite/api/documents/"+doc+"/versions")[0], 404)
    doc = sql_one("select id from pp_document where name='Visitor receipt'")
    assert doc
    eq("generated PDF inherits visitor scope",sql_one(f"select portal_screen from pp_document where id='{doc}'"),r["screen"])
    eq("another visitor cannot attach the receipt",attach(anon("POST", PA+"/screen", {"page":"welcome"})[1],0),400)
    # A form opened behind a solved hCaptcha check changes data once
    c, once = anon("POST", PA+"/screen", {"page":"welcome"})
    assert sql(f"update pp_ui set once=true where id='{once['screen']}'")
    press = lambda rev: anon("POST", PA+"/event", {"screen":once["screen"], "revision":rev, "id":find(once["ui"], labelled("Send"))["#id"], "value":None})
    processes = lambda: sql_one("select count(*) from pp_process")
    before = processes(); c1 = press(0)[0]; after = processes()
    c2 = press(1)[0]
    check("a checked form sends once", (c1, c2) == (200, 409) and int(after) == int(before) + 1 and processes() == after, (c1, c2, before, after, processes()))
    eq("no direct receipt download",adm("GET","/suite/api/documents/"+doc)[0],403)
    eq("no receipt version download",adm("GET","/suite/api/documents/"+doc+"/versions")[0],404)
    # Two charged files. A rejected part and a generated receipt cost nothing.
    eq("only accepted uploads are charged",sql_one("select sum(files) from pp_portal_upload where portal='jobs'"),"2")
    screens = [anon("POST", PA+"/screen", {"page":"welcome"})[1]["screen"] for _ in range(2)]
    assert sql("update pp_portal_upload set files=files+17 where ctid=(select ctid from pp_portal_upload where portal='jobs' limit 1)")
    with ThreadPoolExecutor(2) as pool:
        results = list(pool.map(lambda pair: visitor_upload(b"%PDF-1.7",*pair),zip(screens,[a,b])))
    eq("last address slot shared across nodes",sorted(x[0] for x in results),[200,429])
    eq("quota rejection rolls back the stored file",sql_one(f"select count(*) from pp_document where portal_screen in ('{screens[0]}','{screens[1]}')"),"1")
    orphan = next(files[0]["id"] for code,files in results if code==200)
    assert sql("update pp_portal_upload set visitor='another' where portal='jobs'")
    eq("another address has its own allowance",visitor_upload(b"%PDF-1.7",screens[0])[0],200)
    assert sql("insert into pp_portal_upload values ('jobs','other',179,now())")
    eq("portal limit across addresses",visitor_upload(b"%PDF-1.7",screens[1])[0],429)
    def protection(site):
        version = adm("GET", S+"objects/"+po)[1]["version"]
        return adm("PUT", S+"objects/"+po, {"version":version, "portal":{"captchaSite":site}, "captchaSecret":"test-secret" if site else ""})[0]
    eq("require hCaptcha", protection("test-key"), 200)
    eq("no challenge response", anon("POST", PA+"/screen", {"page":"welcome"})[0], 403)
    check("secret stays private", "test-secret" not in str(anon("GET", PA)) + str(adm("GET", S+"objects/"+po)))
    eq("remove hCaptcha", protection(""), 200)
    detail = adm("POST", S+"objects", {"kind":"interface", "name":"FLT_Jobs", "app":mine["uuid"]})[1]["uuid"]
    params = [{"name":n, "type":t} for n, t in [("topic","Text"), ("secret","Text"), ("id","Integer"), ("file","Document")]]
    expr = 'a!textField(label: "Job", value: ri!topic & ri!secret & (ri!id + 1), readOnly: true)'
    assert adm("PUT", S+"objects/"+detail, {"version":1, "change":{"params":params, "expression":expr}})[0] == 200
    saved = adm("GET", S+"objects/"+po)[1]
    def publish(names):
        pages = saved["data"]["pages"] + [{"name":"Job", "url":"job", "target":detail, "parameters":names}]
        return adm("PUT", S+"objects/"+po, {"version":saved["version"], "portal":{"pages":pages}})[0]
    eq("only declared scalar inputs can be public", publish(["file"]), 400)
    eq("typos are caught on save", publish(["missing"]), 400)
    eq("publish a second page", publish(["topic","id"]), 200)
    eq("portal page address", link_value('a!urlForPortal(portalPage: portal!Jobs.pages.job, urlParameters: a!map(topic: "A+B"), locale: "en")'), "/suite/portal/jobs/job?topic=A%2BB&locale=en")
    eq("a previous page must reload after publication", anon("POST", PA+"/event", {"screen":r["screen"], "revision":3, "refresh":True})[0], 409)
    assert sql(f"""update pp_ui set expires=now()-interval '1 minute' where id in ('{screens[0]}','{screens[1]}','{r["screen"]}');
        update pp_portal_upload set uploaded=now()-interval '61 minutes' where portal='jobs'""")
    assert b.cli("restart").returncode == 0
    check("cleanup removes abandoned files and old charges",until(lambda: sql_one(f"select count(*) from pp_document where id='{orphan}'")=="0" and sql_one("select count(*) from pp_portal_upload where portal='jobs'")=="0"))
    eq("cleanup retains submitted files and receipt",sql_one(f"select count(*) from pp_document where portal_screen='{r['screen']}'"),"3")
    c, job = anon("POST", PA+"/screen?topic=R%26D+%2B+&id=41&secret=no", {"page":"job", "parameters":{"secret":"no"}}, node=b)
    eq("only selected URL inputs reach the interface", find(job["ui"], labelled("Job"))["value"], "R&D + 42")
    eq("fractional IDs are rejected", anon("POST", PA+"/screen?id=1.2", {"page":"job"})[0], 400)
    eq("oversize URL inputs are rejected", anon("POST", PA+"/screen?topic="+"x"*2049, {"page":"job"})[0], 400)
    # As in Appian, an upload with a target folder is filed there when the form is submitted, by the
    # service account, which needs Editor rights on the folder. Unfiled visitor files stay on the screen.
    assert sql("insert into pp_folder(id,name,parent,created_by) values ('f-visitor-files','Visitor files',null,'zed'),('f-closed-files','Closed',null,'admin')")
    FILING = """a!localVariables(local!doc: null(), {
        a!textField(label: "Seen", readOnly: true, value: if(isnull(ri!peek), "", a!doesDocumentExist(todocument(ri!peek)))),
        a!fileUploadField(label: "Scan", target: tofolder(ri!to), value: local!doc, saveInto: local!doc),
        a!buttonWidget(label: "File it", submit: true)})"""
    filing = adm("POST", S+"objects", {"kind":"interface", "name":"FLT_Filing", "app":mine["uuid"]})[1]["uuid"]
    assert adm("PUT", S+"objects/"+filing, {"version":1, "change":{"params":[{"name":"to","type":"Text"},{"name":"peek","type":"Text"}], "expression":FILING}})[0] == 200
    saved = adm("GET", S+"objects/"+po)[1]
    pages = saved["data"]["pages"] + [{"name":"Filing", "url":"filing", "target":filing, "parameters":["to","peek"]}]
    assert adm("PUT", S+"objects/"+po, {"version":saved["version"], "portal":{"pages":pages}})[0] == 200
    def filed(to):
        c, f = anon("POST", PA+"/screen?to="+to, {"page":"filing"}); assert c == 200, f
        c, up = visitor_upload(b"%PDF-1.7", f["screen"]); assert c == 200, up
        d = up[0]["id"]
        assert anon("POST", PA+"/event", {"screen":f["screen"], "revision":f["revision"], "id":find(f["ui"], labelled("Scan"))["#id"], "value":[d]})[0] == 200
        c, done = anon("POST", PA+"/event", {"screen":f["screen"], "revision":f["revision"]+1, "id":find(f["ui"], labelled("File it"))["#id"], "value":None})
        return c, done, d
    c, done, d = filed("f-visitor-files")
    eq("a submitted visitor file lands in the upload's target folder", (c, sql_one(f"select folder||' '||coalesce(portal_screen,'none')||' '||created_by from pp_document where id='{d}'")), (200, "f-visitor-files none zed"))
    c, peek = anon("POST", PA+"/screen?to=f-visitor-files&peek="+d, {"page":"filing"})
    eq("another visitor can't reach a filed visitor file through the service account", (c, find(peek["ui"], labelled("Seen"))["value"]), (200, False))
    eq("people with rights on the folder can", adm("GET", "/suite/api/documents/"+d)[0], 200)
    c, done, d = filed("f-closed-files")
    check("without Editor rights on the folder the form says so and keeps the file", c == 400 and "Editor rights" in json.dumps(done) and sql_one(f"select folder is null and portal_screen is not null from pp_document where id='{d}'") == "t", (c, done))
    # A document as target gets a new version from a visitor, if the service account has Editor rights where it is
    versioned = adm("GET", S+"objects/"+filing)[1]
    assert adm("PUT", S+"objects/"+filing, {"version":versioned["version"], "change":{"expression":FILING.replace("tofolder(ri!to)", "todocument(ri!to)")}})[0] == 200
    saved = adm("GET", S+"objects/"+po)[1]
    mine_ = sql_one("select id from pp_document where folder='f-visitor-files' and from_portal is not null limit 1")
    assert sql("""insert into pp_document(id,name,ext,size,folder,bytes,created_by) values
        ('d-open-notice','Notice','pdf',3,'f-visitor-files','old','admin'), ('d-closed-notice','Notice','pdf',3,'f-closed-files','old','admin'), ('d-loose-notice','Notice','pdf',3,null,'old','zed')""")
    version_ = lambda d: sql_one(f"select version from pp_document where id='{d}'")
    eq("a visitor's upload can be a new version of the target document", (filed("d-open-notice")[0], version_("d-open-notice")), (200, "2"))
    for other, why in (("d-closed-notice", "in a folder the account can't edit"), ("d-loose-notice", "that isn't in a folder"), (mine_, "another visitor sent"), ("d-missing", "that doesn't exist")):
        c, done, _ = filed(other)
        check("but not of a document " + why, c == 400 and "Editor rights" in json.dumps(done) and version_(other) in ("1", ""), (c, done))
    def portal_warnings(uid):
        findings = adm("GET", S+"health?object="+uid)[1]["findings"]
        return [x["text"] for x in findings if x["group"] == "Portal URL parameters" and x["level"] == "warning"]
    eq("valid page inputs have no warning", portal_warnings(po), [])
    def inputs_for_job(ps):
        version = adm("GET", S+"objects/"+detail)[1]["version"]
        assert adm("PUT", S+"objects/"+detail, {"version":version, "change":{"params":ps}})[0] == 200
    inputs_for_job([dict(x, type="Document") if x["name"] == "topic" else x for x in params])
    check("a type change warns in both editors", all(any("job" in w and "topic" in w for w in portal_warnings(uid)) for uid in [po,detail]))
    inputs_for_job([x for x in params if x["name"] != "id"])
    check("a removed input warns", portal_warnings(po))
    inputs_for_job(params)
    eq("restoring the inputs clears the warning", portal_warnings(po), [])
    adm("PUT", "/suite/api/admin/users/zed", {"role": "designer"})
    eq("if its account becomes a designer, the portal closes", anon("GET", PA)[0], 503)
    adm("PUT", "/suite/api/admin/users/zed", {"role": "user"})
    eq("and opens again when it's a basic user", anon("GET", PA)[0], 200)

    section("User filters on record lists")
    rt = next(o for o in adm("GET", S + "objects")[1] if o["name"] == "EQ Request")["uuid"]; o = adm("GET", S + "objects/" + rt)[1]
    status = next(f["uuid"] for f in o["data"]["fields"] if f["name"] == "status")
    big = """a!recordFilterList(name: "Size", options: {a!recordFilterListOption(id: 1, name: "Big", filter: a!queryFilter(field: 'recordType!EQ Request.fields.cost', operator: ">=", value: 1000)), a!recordFilterListOption(id: 2, name: "Small", filter: a!queryFilter(field: rf!cost, operator: "<", value: 1000))})"""
    c, r = adm("PUT", S + "objects/" + rt, {"version": o["version"], "lists": {"filters": [{"name": "Status", "field": status, "label": "Status"}, {"name": "Size", "expr": big}]}}); check("a designer adds two user filters", c == 200, r)
    o = adm("GET", S + "objects/" + rt)[1]; eq("they are saved", [f["name"] for f in o["data"]["filters"]], ["Status", "Size"])
    check("expressions in them are shown with names", "EQ Request.fields.cost" in o["data"]["filters"][1]["expr"], o["data"]["filters"][1]["expr"])
    s_ = Screen(adm, kind="page", site="equipment", page="requests"); g_ = find(s_.ui, lambda v: "filterChoices" in v)
    check("the record list offers them", g_ and [f["label"] for f in g_["filterChoices"]] == ["Status", "Size"], s_.ui and json.dumps(s_.ui)[:300])
    want = sql_one("select status from appdata.eq_request group by status order by count(*) desc limit 1"); n = int(sql_one(f"select count(*) from appdata.eq_request where status='{want}'")); every = g_["totalCount"]
    eq("the status filter offers the statuses there are", sorted(o_["label"] for o_ in g_["filterChoices"][0]["options"]), sorted(sql_one("select distinct status from appdata.eq_request where status is not null").split("\n")))
    def pick(filters):
        c, r = adm("POST", "/suite/api/event", {"screen": s_.r["screen"], "revision": s_.r.get("revision", 0), "id": g_["#id"], "grid": {"filters": filters}}); assert c == 200, r
        s_.r["revision"] = r.get("revision", 0)
        return find(r["ui"], lambda v: "filterChoices" in v)
    eq("choosing a status shows only those records", pick({g_["filterChoices"][0]["id"]: [want]})["totalCount"], n)
    big_n = int(sql_one("select count(*) from appdata.eq_request where cost >= 1000"))
    export = f"/suite/api/records/{s_.r['record']['type']}/export?screen={s_.r['screen']}"
    check("another user cannot export that screen", ana("GET", export)[0] >= 400)
    def custom_export(allow):
        grid = Screen(adm,kind="preview",expression=f"""a!gridField(showExportButton:{allow},pageSize:1,
            data:{{a!map(item:"=1+1"),a!map(item:"A&B")}},
            columns:{{a!gridColumn(label:"Item",value:fv!row.item),a!gridColumn(label:"Hidden",showWhen:false(),value:"private")}})""")
        assert grid.status == 200,grid.r
        return "/suite/api/grids/export?screen="+enc(grid.r["screen"])+"&id="+enc(grid.ui["#id"])
    grid_url = custom_export("true()")
    eq("custom grid cannot be exported by another user",ana("GET",grid_url)[0],400)
    eq("custom grid can disable export",adm("GET",custom_export("false()"))[0],400)
    code, body, _ = adm.raw("GET",grid_url,node=b)
    eq("custom grid exports visible columns across pages",(code,list(csv.reader(io.StringIO(body.decode("utf-8-sig"))))),(200,[["Item"],["'=1+1"],["A&B"]]))
    def exported():
        code, body, _ = adm.raw("GET", export, node=b)
        assert code == 200, body
        return list(csv.DictReader(io.StringIO(body.decode("utf-8-sig"))))
    data = exported()
    check("CSV preserves the chosen status", len(data) == n and all(x["Status"] == want for x in data), data[:1])
    eq("an expression filter narrows by its own query", pick({g_["filterChoices"][1]["id"]: ["1"]})["totalCount"], big_n)
    eq("legacy rf! filter selects the small requests", pick({g_["filterChoices"][1]["id"]: ["2"]})["totalCount"], int(sql_one("select count(*) from appdata.eq_request where cost < 1000")))
    eq("choosing both of its options shows either", pick({g_["filterChoices"][1]["id"]: ["1", "2"]})["totalCount"], int(sql_one("select count(*) from appdata.eq_request where cost is not null")))
    eq("clearing them shows everything again", pick({f["id"]: [] for f in g_["filterChoices"]})["totalCount"], every)
    assert sql("insert into appdata.eq_request(title) select 'CSV test '||n from generate_series(1,31) n")
    try:
        key = "/suite/api/admin/settings/export.max-rows"
        eq("lower export limit", adm("PUT", key, {"value":"30"})[0], 200)
        eq("reject an invalid replacement", adm("PUT", key, {"value":"0"})[0], 400)
        c, r = adm("GET", export, node=b)
        check("other node enforces the saved export limit", c == 400 and "export.max-rows" in str(r), r)
        eq("workbook shares row limit",adm("GET",export+"&format=xlsx")[0],400)
        eq("restore export default", adm("DELETE", key)[0], 200)
        data = exported()
        import xml.etree.ElementTree as ET
        code, body, _ = adm.raw("GET", export+"&format=xlsx", node=b)
        assert code == 200, body[:200]
        with zipfile.ZipFile(io.BytesIO(body)) as book:
            sheet = ET.fromstring(book.read("xl/worksheets/sheet1.xml"))
            values = [[c.findtext(".//{*}t") or "" for c in row] for row in sheet.findall(".//{*}row")]
            eq("workbook headers and all pages match CSV", [dict(zip(values[0],row)) for row in values[1:]], data)
            eq("grid exports no formulas",sheet.findall(".//{*}f"),[])
            eq("no marking unless one is set",sheet.findall(".//{*}headerFooter"),[])
        marking = "/suite/api/admin/settings/marking.text"
        eq("set a system marking", adm("PUT", marking, {"value": "CUI"})[0], 200)
        try:
            code, body, _ = adm.raw("GET", export+"&format=xlsx", node=b)
            with zipfile.ZipFile(io.BytesIO(body)) as book:
                sheet = ET.fromstring(book.read("xl/worksheets/sheet1.xml"))
                eq("workbook pages print the marking",[sheet.findtext(".//{*}oddHeader"),sheet.findtext(".//{*}oddFooter")],["&CCUI","&CCUI"])
        finally:
            adm("DELETE", marking)
        eq("export covers every page exactly once", (len(data), len({r["ID"] for r in data})), (every+31, every+31))
    finally:
        assert sql("delete from appdata.eq_request where title like 'CSV test %'")
    c, r = adm("PUT", S + "objects/" + rt, {"version": o["version"], "lists": {"filters": [{"name": "Status", "field": status}, {"name": "status", "field": status}]}}); eq("two filters with one name are refused", c, 400)
    fname = lambda n: next(f["name"] for f in o["data"]["fields"] if f["name"].lower() == n)
    needed, created = next(f["uuid"] for f in o["data"]["fields"] if f["name"].lower() == "neededby"), fname("createdon")
    made = f"""a!recordFilterDateRange(name: "Created", field: 'recordType!EQ Request.fields.{created}', defaultTo: today())"""
    big2 = big.replace('allowMultipleSelections', 'defaultOption: "Big", allowMultipleSelections') if 'allowMultipleSelections' in big else big[:-1] + ', defaultOption: "Big")'
    c, r = adm("PUT", S + "objects/" + rt, {"version": o["version"], "lists": {"filters": [{"uuid": o["data"]["filters"][0]["uuid"], "name": "Status", "field": status, "label": "Status", "default": f'"{want}"'}, {"uuid": o["data"]["filters"][1]["uuid"], "name": "Size", "expr": big2}, {"name": "Needed by", "field": needed}, {"name": "Created", "expr": made}]}})
    check("filters are given defaults and date ranges", c == 200, r); o = adm("GET", S + "objects/" + rt)[1]
    check("the default is kept where Appian keeps it", f'<a:defaultOptionExpr>"{want}"</a:defaultOptionExpr>' in adm.raw("GET", f"{S}objects/{rt}/xml")[1].decode())
    s_ = Screen(adm, kind="page", site="equipment", page="requests"); g_ = find(s_.ui, lambda v: "filterChoices" in v); ids = [f["id"] for f in g_["filterChoices"]]
    both = int(sql_one(f"select count(*) from appdata.eq_request where status='{want}' and cost >= 1000 and createdon::date <= (now() at time zone 'UTC')::date"))
    check("until someone chooses, the defaults are chosen", g_["totalCount"] == both and g_["filterChoices"][0]["selected"] == [want] and g_["filterChoices"][1]["selected"] == ["1"], (g_["totalCount"], both, g_["filterChoices"][:2]))
    check("a date field is chosen as a range", [f.get("kind") for f in g_["filterChoices"]][2:] == ["dateRange", "dateRange"], g_["filterChoices"][2:])
    today = int(sql_one("select count(*) from appdata.eq_request where createdon::date = (now() at time zone 'UTC')::date"))
    check("a default range ending today takes in all of today", today == 0 or g_["filterChoices"][3]["selected"][1] != "", today)
    mid = sql_one("select neededby from appdata.eq_request where neededby is not null order by neededby offset (select count(neededby)/2 from appdata.eq_request) limit 1")
    none = {i: [] for i in ids}
    eq("choosing nothing shows everything, defaults and all", pick(none)["totalCount"], every)
    eq("a range from a date", pick({**none, ids[2]: [mid, ""]})["totalCount"], int(sql_one(f"select count(*) from appdata.eq_request where neededby >= '{mid}'")))
    eq("a range to a date takes that day in", pick({**none, ids[2]: ["", mid]})["totalCount"], int(sql_one(f"select count(*) from appdata.eq_request where neededby <= '{mid}'")))
    eq("text that isn't a date is ignored", pick({**none, ids[2]: ["soon", "<script>"]})["totalCount"], every)
    adm("PUT", S + "objects/" + rt, {"version": o["version"], "lists": {"filters": [{"uuid": f["uuid"], "name": f["name"], "field": f["field"], "label": f["label"].strip('"'), "expr": f["expr"]} for f in o["data"]["filters"][:2]]}})

    section("Record type from an existing table")
    assert sql("""create table appdata.b6_stock (sku varchar(40), stock_no serial primary key, total numeric(12,2), ready boolean, day date, seen timestamp, slot time);
        insert into appdata.b6_stock(sku,total,ready) values ('Lamp',14.25,true);
        create table appdata.b6_pair(a int,b int,primary key(a,b));
        create table appdata.b6_bad(a int primary key,raw bytea)""")
    eq("table picker is for administrators", dee("GET", S + "tables")[0], 403)
    check("application tables only", "b6_stock" in adm("GET", S + "tables")[1] and "pp_user" not in adm("GET", S + "tables")[1])
    fields_db = adm("GET", S + "tables/b6_stock")[1]
    eq("column order, key and types", [(x["name"],x["type"],x["key"]) for x in fields_db], [
        ("sku","Text",False),("stock_no","Integer",True),("total","Decimal",False),("ready","Boolean",False),
        ("day","Date",False),("seen","DateTime",False),("slot","Time",False)])
    spec = dict(kind="recordType",name="Stock Items",table="b6_stock",importTable=True)
    eq("a submitted table name also needs permission", dee("POST", S+"objects", spec)[0], 403)
    opt = "/suite/api/admin/settings/records.designers-use-existing-tables"
    assert sql("""create table appdata.b29_inventory(id integer primary key, title text);
        insert into appdata.b29_inventory values(1,'Chair');
        create table appdata.pp_private(id integer primary key)""")
    mapping = dict(spec, table="b29_inventory", name="Mapped Inventory")
    eq("no designer preview by default", dee("GET", S+"tables/b29_inventory")[0], 403)
    eq("disabled picker is hidden", dee("GET", S+"tables?optional=true"), (200,None))
    eq("only a boolean permission", adm("PUT", opt, {"value":"yes"})[0],400)
    eq("allow designers to map tables", adm("PUT", opt, {"value":"true"})[0],200)
    try:
        tables = dee("GET", S+"tables?optional=true", node=b)[1]
        check("picker excludes reserved appdata names", "b29_inventory" in tables and "pp_private" not in tables, tables)
        eq("ordinary users cannot browse", ben("GET", S+"tables")[0],403)
        for name in ["pp_private","public.pp_user","pg_catalog.pg_class","appdata.b29_inventory"]:
            eq("reject restricted table "+name, dee("POST", S+"objects",dict(mapping,table=name))[0],400)
        eq("manual mapping still protected", dee("POST", S+"objects",dict(mapping,importTable=False))[0],403)
        preview = dee("GET", S+"tables/b29_inventory")[1]
        c, mapped = dee("POST", S+"objects", dict(mapping,fields=preview),node=b)
        check("designer maps the existing row", c==200 and Screen(dee,kind="record",type=mapped["uuid"],id=1).r["title"]=="Chair",mapped)
        eq("mapping audited with source and actor",sql_one(f"select detail from pp_audit where username='dee' and target='{mapped.get('uuid')}' and action='record.import-table'"),"appdata.b29_inventory")
    finally:
        adm("DELETE",opt)
    eq("turning it off blocks an open picker", dee("POST", S+"objects",dict(mapping,name="Second Mapping", fields=preview),node=b)[0],403)
    for bad in ["b6_pair", "b6_bad", "b6_missing"]:
        eq("refuse " + bad, adm("POST", S+"objects", dict(spec,table=bad))[0], 400)
    eq("no missing table created", sql_one("select to_regclass('appdata.b6_missing') is null"), "t")
    eq("reject stale column preview", adm("POST", S+"objects", dict(spec,fields=fields_db[:-1]))[0], 400)
    c, imported = adm("POST", S+"objects", dict(spec,fields=fields_db))
    check("use the table without adding default columns", c == 200 and sql_one("select count(*) from information_schema.columns where table_schema='appdata' and table_name='b6_stock'") == "7", imported)
    eq("the existing row opens by its real key", Screen(adm,kind="record",type=imported["uuid"],id=1).r["title"], "Lamp")
    sql("create view appdata.b6_ready as select stock_no as id, sku, total from appdata.b6_stock where ready")
    check("views are offered too", "b6_ready" in adm("GET", S + "tables")[1])
    view_fields = adm("GET", S + "tables/b6_ready")[1]
    eq("a view's id column is its key", [(x["name"], x["key"]) for x in view_fields], [("id", True), ("sku", False), ("total", False)])
    c, ready = adm("POST", S+"objects", dict(kind="recordType", name="Ready Stock", table="b6_ready", importTable=True, fields=view_fields))
    eq("a record type reads a view", (c, Screen(adm, kind="record", type=ready.get("uuid"), id=1).r["title"] if c == 200 else ready), (200, "Lamp"))

    section("Read-time custom fields")
    stock = S + "objects/" + imported["uuid"]
    source = adm("GET", stock)[1]
    live = [dict(name="asOf", type="Date", custom=True, expr="TODAY()"),
            dict(name="checked", type="DateTime", custom=True, expr="now()"),
            dict(name="combined", type="Integer", custom=True, expr="year(today()) + rv!record['recordType!Stock Items.fields.stock_no']")]
    c, r = adm("PUT", stock, dict(version=source["version"], lists=dict(fields=source["data"]["fields"] + live)))
    check("add clock expressions", c == 200, r)
    check("wait for initial calculation", until(lambda: sql_one("select cf_combined is not null from appdata.b6_stock") == "t"))
    assert sql("update appdata.b6_stock set cf_asof='2001-01-01',cf_checked='2001-01-01',cf_combined=0")
    yr = time.gmtime().tm_year
    read_stock = "a!queryRecordByIdentifier(recordType:'recordType!Stock Items',identifier:1)"
    c, r = adm("POST", S+"test", dict(expression=f"a!localVariables(local!r:{read_stock}, {{year(local!r.asOf), year(local!r.checked), local!r.combined}})"))
    eq("dates come from this read and use the row", r.get("value"), [yr,yr,yr+1])
    eq("reading doesn't rewrite snapshots", sql_one("select cf_combined from appdata.b6_stock"), "0")
    c, r = adm("POST", S+"test", dict(expression="""a!queryRecordType(recordType:'recordType!Stock Items',
        filters:a!queryFilter(field:'recordType!Stock Items.fields.combined',operator:"=",value:0),pagingInfo:a!pagingInfo(1,1))"""))
    check("filters use the value kept from the last save", c == 200 and "calculated when read" not in str(r), r)

    section("Custom record fields")
    o = adm("GET", S + "objects/" + rt)[1]
    band = {"name": "costBand", "label": "Cost band", "type": "Text", "custom": True, "expr": "if(rv!record['recordType!EQ Request.fields.cost'] >= 1000, \"High\", \"Low\")"}
    c, r = adm("PUT", S + "objects/" + rt, {"version": o["version"], "lists": {"events": True, "eventLabels": {"Updated": "Assigned ?> reviewed"}, "fields": o["data"]["fields"] + [band]}}); check("a designer adds a custom field", c == 200, r)
    x = adm.raw("GET", f"{S}objects/{rt}/xml")[1].decode()
    check("it's kept as Appian keeps one", "<isCustomField>true</isCustomField>" in x and "<fieldCalculationType>WRITE_TIME</fieldCalculationType>" in x)
    eq("a custom field needs an expression", adm("PUT", S + "objects/" + rt, {"version": adm("GET", S + "objects/" + rt)[1]["version"], "lists": {"fields": o["data"]["fields"] + [{**band, "name": "empty", "expr": ""}]}})[0], 400)
    high = lambda: sql_one("select count(*) from appdata.eq_request where cf_costband = 'High'")
    check("existing records get it", until(lambda: sql_one("select count(*) from appdata.eq_request where cost is not null and cf_costband is null") == "0" and high() == sql_one("select count(*) from appdata.eq_request where cost >= 1000"), 30))
    c, r = adm("POST", "/suite/api/studio/objects", {"kind": "processModel", "name": "EQ Add Big Request", "app": app}); assert c == 200, r
    wpm = r["uuid"]; o2 = adm("GET", f"{S}objects/{wpm}")[1]; m = o2["model"]
    m["nodes"] = [step(0, "core.0", "Start", [1]), step(1, "internal3.write_records_to_source", "Save it", [2], params=[P_("RecordType", "'recordType!EQ Request'"), P_("Records", 'a!map(title: "Custom field check", cost: 5000, status: "New")')]), step(2, "core.1", "End", [])]
    c, r = adm("PUT", f"{S}objects/{wpm}", {"version": o2["version"], "model": m}); assert c == 200, r
    c, r = adm("POST", f"{S}objects/{wpm}/start", {"inputs": {}}); check("a process writes a record", c == 200, r)
    eq("and its custom field is worked out", sql_one("select cf_costband from appdata.eq_request where title = 'Custom field check'"), "High")
    c, r = adm("POST", "/suite/api/studio/test", {"expression": "a!queryRecordType(recordType: 'recordType!EQ Request', filters: a!queryFilter(field: 'recordType!EQ Request.fields.costBand', operator: \"=\", value: \"High\"), pagingInfo: a!pagingInfo(1, 1), fetchTotalCount: true).totalCount"})
    eq("queries filter by it", str(r.get("value")), high())

    section("Record events")
    event_id = int(sql_one("select id from appdata.eq_request where title = 'Custom field check'"))
    def detail(who): return Screen(who, kind="record", type=rt, id=event_id)
    def history(): return detail(adm).r["record"]["history"]
    eq("write records logs creation", [(e["operation"], e["actor"]) for e in history()], [("Created", "admin")])
    change = model("EQ Assign request", [("key", "Integer"), ("copy", "Map")], [step(0, "core.0", "Start", [1]),
        step(1, "internal3.write_records_to_source", "Update", [2], params=[P_("RecordType", "'recordType!EQ Request'"), P_("Records", 'a!map(id: pv!key, status: "Assigned")')]), step(2, "core.1", "End", [])])
    o = adm("GET", S + "objects/" + rt)[1]
    act = dict(key="assign", title="Assign", target=change, visible="rp!identifier = rv!id", context="a!map(key: rp!record.id)")
    dynamic = dict(act,key="assignLabel",titleIsExpr=True,title='="Assign " & rv!identifier',dialogSize="LARGE",
        context="a!map(key: rp!record.id, copy: a!map(id: rp!record.id, title: rp!record.title))")
    create = dict(key="newAssign",list=True,title="Add assignment",target=change)
    c, r = adm("PUT", S + "objects/" + rt, {"version": o["version"], "lists": {"actions": o["data"]["actions"] + [act,dynamic,create]}}); assert c == 200, r
    action = next(x for x in detail(adm).r["record"]["actions"] if x["title"] == "Assign")
    labeled = next(x for x in detail(adm).r["record"]["actions"] if x["title"] == f"Assign {event_id}")
    eq("dynamic action keeps dialog size",labeled["dialogSize"],"LARGE")
    eq("start title uses canonical record key",Screen(adm,kind="start",model=change,recordType=rt,id=str(event_id),action=labeled["uuid"]).r["title"],labeled["title"])
    list_actions = Screen(adm,kind="recordList",type=rt).r["record"]["actions"]
    eq("standalone list shows only list actions for model",[x["title"] for x in list_actions if x["target"]==change],["Add assignment"])
    eq("related action needs a record",Screen(adm,kind="start",model=change,recordType=rt,action=labeled["uuid"]).status,400)
    outdated, pointing = [Screen(adm, kind="start", model=change, recordType=rt, id=event_id, action=x["uuid"]) for x in (labeled, action)]
    for _ in range(2):
        x = Screen(adm, kind="start", model=change, recordType=rt, id=event_id, action=action["uuid"])
        eq("submit a record action", x.send("Start")[0], 200)
    eq("stale custom action blocked before it starts a process", outdated.send("Start")[0], 409)
    eq("an action that only names the record isn't held up by someone else's change", pointing.send("Start")[0], 200)
    # A form over its own copy: microseconds in the database, and a draft it saves itself
    c, r = adm("POST", S + "objects", dict(kind="recordType",name="EQ Visit",app=app,table="eq_visit",fields=[dict(name="id",type="Integer",key=True),dict(name="title",type="Text"),dict(name="seen",type="DateTime")])); assert c==200, r
    visit = r["uuid"]
    assert sql("insert into appdata.eq_visit(id,title,seen) values (1,'Opened','2026-01-05 10:11:12.123456')")
    editing = model("EQ Edit visit", [("visit", "Map")], [step(0, "core.0", "Start", [1]), step(1, "core.1", "End", [])])
    o = adm("GET", S + "objects/" + editing)[1]; graph = o["model"]
    graph["startForm"] = dict(expression="""a!formLayout(contents: a!buttonArrayLayout(buttons: a!buttonWidget(label: "Save draft", saveInto:
        a!writeRecords(records: 'recordType!EQ Visit'(id: 1, title: "Draft " & now())))), buttons: a!buttonLayout(primaryButtons: a!buttonWidget(label: "Finish", submit: true)))""", interface=None, inputs=[])
    c, r = adm("PUT", S + "objects/" + editing, {"version": o["version"], "model": graph}); assert c==200, r
    o = adm("GET", S + "objects/" + visit)[1]
    c, r = adm("PUT", S + "objects/" + visit, {"version": o["version"], "lists": {"actions": [dict(key="edit",title="Edit",target=editing,visible="",context="a!map(visit: a!map(id: rp!record.id, title: rp!record.title))")]}}); assert c==200, r
    act = adm("GET", S + "objects/" + visit)[1]["data"]["actions"][0]["uuid"]
    edit = lambda: Screen(adm, kind="start", model=editing, recordType=visit, id=1, action=act)
    eq("a timestamp with microseconds isn't a change", edit().send("Finish")[0], 200)
    x = edit(); eq("save a draft from the form", x.send("Save draft")[0], 200); eq("then finish it", x.send("Finish")[0], 200)
    x = edit(); assert sql("update appdata.eq_visit set seen='2026-02-02'"); x.send("Save draft")
    eq("saving a draft doesn't hide someone else's change", x.send("Finish")[0], 409)
    # One timer and one action variable share an input. Only the due copy changes.
    timer = Screen(adm, kind="preview", expression="""a!localVariables(local!n:1,
        local!tick:a!refreshVariable(value:local!n,refreshOnReferencedVarChange:false,refreshInterval:0.5),
        local!after:a!refreshVariable(value:local!n,refreshOnReferencedVarChange:false,refreshAfter:"RECORD_ACTION"),
        {a!integerField(label:"Edit",value:local!n,saveInto:local!n),
         a!textField(label:"Copies",value:local!tick&"/"&local!after),
         a!recordActionField(actions:a!recordActionItem(action:'recordType!EQ Visit.actions.edit',identifier:1))})""")
    check("server schedules half-minute refresh", 0 < timer.r["refreshMs"] <= 30000)
    eq("edit leaves interval and action copies alone",timer.send("Edit",7)[1]["ui"][1]["value"],"1/1")
    sid = timer.r["screen"]
    def refresh_screen(rev, **extra):
        return adm("POST","/suite/api/event",dict(screen=sid,revision=rev,refresh=True,**extra),node=b)
    early = refresh_screen(1)[1]
    eq("early refresh is inert",(early["revision"],early["ui"][1]["value"]),(1,"1/1"))
    eq("a record action refresh needs a completed action",refresh_screen(1,recordAction=True)[1]["ui"][1]["value"],"1/1")
    child = timer.send(lambda v:v.get("#t")=="recordActionItem")[1]["start"]
    finish = find(child["ui"],labelled("Finish"))
    assert adm("POST","/suite/api/event",dict(screen=child["screen"],id=finish["#id"]))[1]["done"]
    action_refresh = refresh_screen(1,recordAction=child["screen"])[1]
    eq("record action updates only its copy",action_refresh["ui"][1]["value"],"1/7")
    eq("the completed action is used up",refresh_screen(2,recordAction=child["screen"])[1]["revision"],2)
    # Move just the deadline into the past, without sleeping or changing the clock.
    assert sql(f"update pp_ui set state=jsonb_set(state,array[(select key from jsonb_each(state) where value ? 'tick'),'tick','2','1'],'0') where id='{sid}'")
    tick = refresh_screen(2)[1]
    eq("other node refreshes due copy and keeps edit",(tick["revision"],tick["ui"][1]["value"]),(3,"7/7"))
    eq("stale timer rejected",refresh_screen(2)[0],409)
    eq("timer persisted across nodes",timer.c("POST","/suite/api/event",dict(screen=sid,revision=3,refresh=True))[1]["revision"],3)
    def action_item(identifier):
        return Screen(adm, kind="preview", expression=f"""a!recordActionField(actions: a!recordActionItem(action: 'recordType!EQ Request.actions.assign', identifier: {identifier}))""")
    item = lambda v: v.get("#t") == "recordActionItem"
    c, r = action_item(event_id).send(item); assert c == 200, r
    eq("related action requests completion refresh",r["recordAction"],True)
    eq("the interface opens the related action", r["start"]["title"], "Assign")
    eq("a missing record cannot open a related action", action_item(-111).send(item)[0], 400)
    eq("an unchanged write adds no history", [e["operation"] for e in history()], ["Updated", "Created"])
    eq("a custom label survives XML and later edits", [x["label"] for x in history()], ["Assigned ?> reviewed", "Created"])
    eq("only changed fields show old and new values", [(x["field"], x["old"], x["new"]) for x in history()[0]["changes"]], [("status", "New", "Assigned")])
    check("history records who and when", all(e["at"] and e["actor"] == "admin" for e in history()))

    manual = event_id + 10000
    eq("an explicit high record ID can still be written", started(change, {"key":{"expr":str(manual)}})["status"], "completed")
    eq("generated IDs advance past a hand-picked key", sql_one("select nextval(pg_get_serial_sequence('appdata.eq_request','id'))"), str(manual + 1))
    assert sql(f"delete from appdata.eq_request where id={manual}")

    def events_screen(client, key):
        return Screen(client, kind="preview", expression=f"""a!eventHistoryList(label: "Changes",
            recordType: 'recordType!EQ Request', identifier: {key})""")
    eq("an interface shows the same history", events_screen(adm, event_id).ui["events"], history())
    def filtered_events(options):
        return Screen(adm,kind="preview",expression=f"""a!eventHistoryListField(
            recordType:'recordType!EQ Request', recordIdentifier:{event_id},{options})""").ui
    eq("event filter uses operation before custom labels",filtered_events('operations:"updated",actors:touser("admin")')["events"],history()[:1])
    eq("history paging starts at one",filtered_events("pagingInfo:a!pagingInfo(2,1)")["events"],history()[1:])
    eq("all history",filtered_events("pagingInfo:a!pagingInfo(1,-1)")["events"],history())
    eq("all remaining history",filtered_events("pagingInfo:a!pagingInfo(2,-1)")["events"],history()[1:])
    eq("other negative batches remain invalid",filtered_events("pagingInfo:a!pagingInfo(1,-2)").get("unavailable"),True)
    eq("filter before paging",filtered_events('operations:"Created",pagingInfo:a!pagingInfo(1,1)')["events"],history()[1:])
    eq("oldest event before paging", filtered_events('pagingInfo:a!pagingInfo(1,1,a!sortInfo("at",true))')["events"], history()[1:])
    eq("actor ties sort by operation before custom labels",filtered_events('pagingInfo:a!pagingInfo(1,2,{a!sortInfo("actor",true),a!sortInfo("operation",true)})')["events"],history()[::-1])
    eq("field filter before paging",filtered_events('changedFields:"title",pagingInfo:a!pagingInfo(1,1)')["events"],history()[1:])
    eq("field reference with operation",filtered_events("changedFields:'recordType!EQ Request.fields.status',operations:\"Updated\"")["events"],history()[:1])
    eq("change to any listed field",filtered_events('changedFields:{"title","status"}')["events"],history())
    eq("unmatched change hides update",filtered_events('changedFields:"title",operations:"Updated"')["events"],[])
    eq("unknown change field unavailable",filtered_events('changedFields:"gone"').get("unavailable"),True)
    eq("invalid sort unavailable",filtered_events('pagingInfo:a!pagingInfo(1,1,a!sortInfo("other",false))').get("unavailable"),True)
    eq("unmatched actor hides events",filtered_events('actors:"ben"')["events"],[])
    eq("invalid event page is unavailable",filtered_events("pagingInfo:a!pagingInfo(0,1000)").get("unavailable"),True)
    eq("a missing record has no events", events_screen(adm, -123).ui["events"], [])
    open_list = events_screen(dee, event_id)
    eq("a designer can read the open record", open_list.ui["events"], history())
    portal_history = f"""a!eventHistoryListField(recordType: 'recordType!EQ Request', recordIdentifier: {event_id})"""
    version = adm("GET", S + "objects/" + face)[1]["version"]
    assert adm("PUT", S + "objects/" + face, {"version": version, "change": {"expression": portal_history}})[0] == 200
    def visitor_list(): return anon("POST", PA + "/screen", {"page": "welcome"})[1]["ui"]["events"]

    section("Record-level security")
    o = adm("GET", S + "objects/" + rt)[1]
    cheap = "a!queryFilter(field: 'recordType!EQ Request.fields.cost', operator: \"<\", value: 1000)"
    rules = [{"groups": [groups["EQ Users"]], "expr": cheap}, {"groups": [groups["EQ Approvers"]], "expr": ""}]
    eq("a rule must say whom it's for", adm("PUT", S + "objects/" + rt, {"version": o["version"], "lists": {"rowSecurity": [{"expr": cheap}]}})[0], 400)
    c, r = adm("PUT", S + "objects/" + rt, {"version": o["version"], "lists": {"rowSecurity": rules}}); check("an administrator sets rules", c == 200, r)
    rowsec_writer = {"kind": "interface", "name": "EQ_WriteAny", "expression": """a!buttonArrayLayout(a!buttonWidget(label: "Go", saveInto: a!writeRecords(records: 'recordType!EQ Request'(id: 1))))"""}
    c, r = adm("POST", S + "objects", rowsec_writer); assert c == 200, r
    rowsec_writer = r["uuid"]; rowsec_reader = adm("POST", S + "objects", {"kind": "interface", "name": "EQ_ReadAny", "expression": """a!richTextDisplayField(value: "a!writeRecords() " & 'recordType!EQ Request')"""})[1]["uuid"]
    def rowsec_warnings(uid): return [x["level"] for x in adm("GET", f"{S}health?object={uid}")[1]["findings"] if "whose row rules limit what people see" in x["text"]]
    eq("guidance warns where records with row rules are written", rowsec_warnings(rowsec_writer), ["warning"])
    eq("but not where they are only read", rowsec_warnings(rowsec_reader), [])
    rowsec_warned = [x for x in adm("GET", S + "health")[1]["findings"] if "whose row rules limit what people see" in x["text"]]
    check("process models that write them too", any(x["kind"] == "processModel" for x in rowsec_warned), [(x["kind"], x["name"]) for x in rowsec_warned])
    eq("one warning an object", len({x["uuid"] for x in rowsec_warned}), len(rowsec_warned))
    rowsec_report = [x["check"] for x in adm("GET", "/suite/api/admin/health")[1]["findings"] if x["severity"] == "warning"]
    rowsec_advice = [i for i, x in enumerate(rowsec_report) if x in ("Security", "Performance", "Not supported", "Missing objects", "Portal URL parameters")]
    check("the health report puts system warnings before advice about objects", rowsec_advice == list(range(len(rowsec_report) - len(rowsec_advice), len(rowsec_report))) and "Security" in rowsec_report, rowsec_report)
    check("they're kept with the record type", "<?papillon-row-security" in adm.raw("GET", f"{S}objects/{rt}/xml")[1].decode())
    roles_were = adm("GET", S + "objects/" + rt)[1]["data"]["roles"]
    c, r = adm("PUT", S + "objects/" + rt, {"version": adm("GET", S + "objects/" + rt)[1]["version"], "roles": {"record_type_administrator": {"users": ["admin"], "groups": []}, "record_type_viewer": {"users": ["dee"]}}}); assert c == 200, r
    c, r = dee("POST", f"{S}objects/{rt}/duplicate", {"name": "EQ Copy"})
    check("a designer who can only see it can't copy it to take the rules off", c == 403 and "only its administrators can duplicate it" in json.dumps(r), (c, r))
    c, r = adm("PUT", S + "objects/" + rt, {"version": adm("GET", S + "objects/" + rt)[1]["version"], "roles": roles_were}); assert c == 200, r
    check("hidden records give no history", detail(ana).status != 200 and "history" not in detail(ana).r)
    eq("a hidden row gives no interface events", events_screen(dee, event_id).ui["events"], [])
    eq("a portal never shows record history: its visitors are anonymous", visitor_list(), [])
    version = adm("GET", S + "objects/" + po)[1]["version"]
    assert adm("PUT", S + "objects/" + po, {"version": version, "portal": {"serviceAccount": "ana"}})[0] == 200
    eq("a visitor using a restricted account gets no history", visitor_list(), [])
    code, refreshed = dee("POST", "/suite/api/event", {"screen": open_list.r["screen"], "refresh": True, "revision": 0}, node=b)
    eq("the open list rechecks access after a rule change", (code, refreshed["ui"]["events"]), (200, []))
    eq("a reader sees history", detail(ben).r["record"]["history"], history())
    restricted = dict(feed=fd, message="Only readers @ana", tags=[dict(recordType=rt, identifier=event_id)])
    _, thread = ben("POST", "/suite/api/news", restricted)
    eq("a record rule also hides the tagged entry", ana("GET", tagged + str(event_id))[1]["entries"], [])
    check("and the mention", not any(x["entry"] == thread["id"] for x in alerts(ana)))
    eq("the hidden post cannot be commented on", ana("POST", f"/suite/api/news/{thread['id']}/comments", {"message":"hi"})[0], 404)
    def seen(who):
        # With every user filter cleared, as the page's defaults narrow the list
        x = Screen(who, kind="page", site="equipment", page="requests"); g = find(x.ui, lambda v: "filterChoices" in v)
        c, r = who("POST", "/suite/api/event", {"screen": x.r["screen"], "revision": x.r.get("revision", 0), "id": g["#id"], "grid": {"filters": {f["id"]: [] for f in g["filterChoices"]}}}); assert c == 200, r
        return find(r["ui"], lambda v: "filterChoices" in v)
    every_n, cheap_n = int(sql_one("select count(*) from appdata.eq_request")), int(sql_one("select count(*) from appdata.eq_request where cost < 1000"))
    g_ana = seen(ana)
    check("a user sees only the records their rule allows", g_ana["totalCount"] == cheap_n and cheap_n < every_n, (g_ana["totalCount"], cheap_n, every_n))
    sts = set(sql_one("select string_agg(distinct status, '|') from appdata.eq_request where cost < 1000").split("|"))
    check("and filter choices come only from those records", set(o_["id"] for o_ in g_ana["filterChoices"][0]["options"]) <= sts, (g_ana["filterChoices"][0]["options"], sts))
    eq("an approver's rule shows every record", seen(ben)["totalCount"], every_n)
    eq("administrators see every record", seen(adm)["totalCount"], every_n)
    o = adm("GET", S + "objects/" + rt)[1]
    c, r = adm("PUT", S + "objects/" + rt, {"version": o["version"], "lists": {"rowSecurity": []}}); check("rules are removed", c == 200 and "papillon-row-security" not in adm.raw("GET", f"{S}objects/{rt}/xml")[1].decode(), r)
    eq("without rules there is nothing to warn about", rowsec_warnings(rowsec_writer), [])
    for rowsec_uid in (rowsec_writer, rowsec_reader): assert adm("DELETE", f"{S}objects/{rowsec_uid}")[0] == 200

    section("Requests a page makes by itself")
    own_session = "where hash=encode(sha256(convert_to('" + ana.h["cookie"].split("=", 1)[1] + "','UTF8')),'hex')"
    assert sql(f"update pp_session set seen=now()-interval '20 minutes' {own_session}")
    c, r = ana("GET", "/suite/api/me", x_idle="1")
    check("the page can ask how long is left", c == 200 and 0 < r["idleSeconds"] <= r["idleMinutes"] * 60 - 1190 and r["endsSeconds"] > r["idleSeconds"], r)
    eq("asking doesn't extend the session", sql_one(f"select seen < now()-interval '19 minutes' from pp_session {own_session}"), "t")
    c, r = ana("GET", "/suite/api/me")
    check("a person's request does", c == 200 and r["idleSeconds"] > r["idleMinutes"] * 60 - 60, r)
    eq("and is recorded", sql_one(f"select seen > now()-interval '1 minute' from pp_session {own_session}"), "t")

    section("Field-level security")
    o = adm("GET", S + "objects/" + rt)[1]
    fid = {f["name"]: f["uuid"] for f in o["data"]["fields"]}
    key = next(f["uuid"] for f in o["data"]["fields"] if f.get("key"))
    def run_as(who, expr):
        c, r = who("POST", "/suite/api/studio/test", {"expression": expr})
        return r["value"] if c == 200 and isinstance(r, dict) and "value" in r and not r.get("error") else {"error": r}
    def q_as(who, extra="", sort="id"):
        return run_as(who, f"a!queryRecordType(recordType: 'recordType!EQ Request', pagingInfo: a!pagingInfo(1, 1, a!sortInfo('recordType!EQ Request.fields.{sort}', true)){extra}).data")
    def security_log():
        return sql_one(f"select username,detail from pp_audit where target='{rt}' and action='security-change' order by id desc")
    prior = security_log()
    eq("a record type's identifier can't be hidden", adm("PUT", S + "objects/" + rt, {"version": o["version"], "lists": {"fieldSecurity": {key: [groups["EQ Approvers"]]}}})[0], 400)
    eq("refusing a field change leaves no security change", security_log(), prior)
    dee_level = dee("GET", S + "objects/" + rt)[1].get("level")
    eq("only people with administrator rights on the record type hide fields", dee("PUT", S + "objects/" + rt, {"version": o["version"], "lists": {"fieldSecurity": {fid["cost"]: [groups["EQ Approvers"]]}}})[0], 200 if dee_level == "admin" else 403)
    o = adm("GET", S + "objects/" + rt)[1]
    c, r = adm("PUT", S + "objects/" + rt, {"version": o["version"], "lists": {"fieldSecurity": {fid["cost"]: [groups["EQ Approvers"]]}}}); check("an administrator hides cost from all but approvers", c == 200, r)
    check("it's kept with the record type", "<?papillon-field-security" in adm.raw("GET", f"{S}objects/{rt}/xml")[1].decode())
    seen_dee = q_as(dee)
    check("a designer outside the group gets records without the field", isinstance(seen_dee, list) and seen_dee and "cost" not in seen_dee[0] and "title" in seen_dee[0], seen_dee)
    restricted = Screen(dee,kind="preview",expression="""a!gridField(showExportButton:true(),pageSize:1,
        data:'recordType!EQ Request',columns:a!gridColumn(label:"Cost",value:fv!row['recordType!EQ Request.fields.cost']))""")
    code,body,_ = dee.raw("GET","/suite/api/grids/export?screen="+enc(restricted.r["screen"])+"&id="+enc(restricted.ui["#id"]))
    eq("grid download leaves restricted cells empty",(code,list(csv.reader(io.StringIO(body.decode("utf-8-sig"))))),
       (200,[["Cost"]]+[[""]]*restricted.ui["totalCount"]))
    check("or the custom field worked out from it", "costBand" not in seen_dee[0] and "costBand" in q_as(adm)[0], seen_dee)
    check("administrators still see it", "cost" in json.dumps(q_as(adm)), q_as(adm))
    big = ", filters: a!queryFilter(field: 'recordType!EQ Request.fields.cost', operator: \">\", value: 1000000000)"
    eq("a filter on it matches every row for them, so it can't reveal values", (len(q_as(dee, big)), len(q_as(adm, big))), (1, 0))
    check("a sort by it is ignored, so a saved sort can't break their lists", isinstance(q_as(dee, sort="cost"), list), q_as(dee, sort="cost"))
    check("or group by it", "error" in run_as(dee, "a!queryRecordType(recordType: 'recordType!EQ Request', fields: a!aggregationFields(groupings: a!grouping(field: 'recordType!EQ Request.fields.cost', alias: \"c\")), pagingInfo: a!pagingInfo(1, 5)).data"))
    page = Screen(ana, kind="page", site="equipment", page="requests")
    check("the record list opens for a user who can't see the field", "screen" in page.r, page.r)
    g_ana, g_ben = (seen(ana) if "screen" in page.r else {"totalCount": -1}), seen(ben)
    eq("the record list still works for a user who can't see the field", (g_ana["totalCount"], g_ben["totalCount"]), (every_n, every_n))
    c, twin = dee("POST", S + "objects", {"kind": "recordType", "name": "EQ Request Twin", "table": "eq_request", "fields": [{"name": "id", "type": "Integer", "key": True}, {"name": "title", "type": "Text"}, {"name": "price", "column": "cost", "type": "Decimal"}]})
    if c == 200:
        got = run_as(dee, "a!queryRecordType(recordType: 'recordType!EQ Request Twin', pagingInfo: a!pagingInfo(1, 1)).data")
        check("a second record type over the same table doesn't show the hidden column", isinstance(got, list) and got and "price" not in got[0] and "title" in got[0], got)
    else: check("a second record type over the same table is refused or hides the column", c in (400, 403), twin)
    o = adm("GET", S + "objects/" + rt)[1]
    c, r = adm("PUT", S + "objects/" + rt, {"version": o["version"], "lists": {"fieldSecurity": {}}}); check("field security is removed", c == 200 and "papillon-field-security" not in adm.raw("GET", f"{S}objects/{rt}/xml")[1].decode(), r)
    clear_version = r["version"]
    eq("removing a field restriction records the actor and version only", security_log().splitlines()[0], f"admin|Version {clear_version} (fields)")
    prior = security_log()
    c, r = adm("PUT", S + "objects/" + rt, {"version": clear_version, "lists": {"fieldSecurity": {}}})
    check("an unchanged restriction adds no audit entry", c == 200 and security_log() == prior, r)
    for version, hidden in [(o["version"], True), (clear_version, False)]:
        c, r = adm("POST", S + "objects/" + rt + "/restore", {"version": version})
        check("restore changes field visibility and records the new version", c == 200 and ("cost" not in q_as(dee)[0]) == hidden
              and security_log().splitlines()[0] == f"admin|Version {r['version']} (fields)", r)
    check("and the field is back", "cost" in q_as(dee)[0])
    eq("and everyone sees every record again", seen(ana)["totalCount"], every_n)
    eq("record news rechecks current rules", ana("GET", tagged + str(event_id))[1]["entries"][0]["id"], thread["id"])

    section("Record-level security through relationships")
    def made(name, table, fields):
        c, r = dee("POST", S + "objects", {"kind": "recordType", "name": name, "app": mine["uuid"], "table": table, "fields": fields}); assert c == 200, r
        return dee("GET", S + "objects/" + r["uuid"])[1]
    car_types = []
    for label in ("Car", "Registration"):
        car_rt = made("FLT " + label, "flt_car", [{"name": "id", "type": "Integer", "key": True}, {"name": "plate", "type": "Text"}])
        car_types.append(car_rt["uuid"])
        c, r = dee("PUT", S + "objects/" + car_rt["uuid"], {"version": car_rt["version"], "lists": {"events": True}})
        assert c == 200, r
    def car_events(uid): return Screen(dee, kind="record", type=uid, id=2).r["record"]["history"]
    def car_step(kind, params):
        pm = model("FLT " + kind, [], [step(0, "core.0", "Start", [1]),
            step(1, "appian.system.smart-services." + kind, "Cars", [2], params=params), step(2, "core.1", "End", [])])
        p = started(pm, {})
        check(kind, p["status"] == "completed", p)
    entity = "cons!FLT_DSE_cars"
    remove = f"a!map(entity: {entity}, data: 2)"
    def add_car(): car_step("write-to-data-store", [P_("DataStoreEntity", entity), P_("ValueToStore", 'a!map(id: 2, plate: "Old")')])
    def car_save(expr):
        form = Screen(dee, kind="preview", expression=f'a!buttonWidget(label: "Save", saveInto: {expr})')
        c, r = form.send("Save")
        check("entity save", c == 200, r)
    add_car()
    update_car = f'a!writeToDataStoreEntity(dataStoreEntity: {entity}, valueToStore: a!map(id: 2, plate: "New", seats: 7))'
    car_save(update_car)
    car_save(update_car)
    for uid in car_types:
        eq("each type tracks real changes by step and function", [(x["actor"], x["operation"]) for x in car_events(uid)], [("dee", "Updated"), ("admin", "Created")])
        eq("unmapped seats stay out of record history", [(x["field"], x["old"], x["new"]) for x in car_events(uid)[0]["changes"]], [("plate", "Old", "New")])
    unchanged = Screen(dee, kind="preview", expression="""a!localVariables(local!id,
        {a!buttonWidget(label: "Repeat", saveInto: a!writeToDataStoreEntity(dataStoreEntity: cons!FLT_DSE_cars,
            valueToStore: a!map(id: "2", plate: "New"), onSuccess: a!save(local!id, fv!storedValues[1].id))),
         a!textField(label: "Key", value: local!id)})""")
    assert unchanged.send("Repeat")[0] == 200
    eq("an unchanged save returns the integer key", find(unchanged.ui, labelled("Key"))["value"], 2)
    def changing(plate):
        expr = update_car.replace('"New"', f'"{plate}"')
        return Screen(dee, kind="preview", expression=f'a!buttonWidget(label: "Change", saveInto: {expr})')
    edits = {a: changing("First"), b: changing("Second")}
    eq("both writers can save", race(a, b, lambda node: edits[node].send("Change", node=node)[0]), [200, 200])
    for uid in car_types:
        recent = [x["changes"][0] for x in car_events(uid)[:2]]
        eq("each update starts at the last committed value", [recent[1]["old"], recent[0]["old"], recent[0]["new"]],
           ["New", recent[1]["new"], sql_one("select plate from appdata.flt_car where id=2")])
    car_step("delete-from-data-store", [P_("DataToDelete", remove)])
    car_save(update_car)
    for uid in car_types: eq("reuse after step deletion", [x["operation"] for x in car_events(uid)], ["Created"])
    car_save(f"a!deleteFromDataStoreEntities(dataToDelete: {remove})")
    car_save(update_car)
    for uid in car_types: eq("reuse after function deletion", [x["operation"] for x in car_events(uid)], ["Created"])

    narrower = S + "objects/" + car_types[1]
    current = dee("GET", narrower)[1]
    c, r = dee("PUT", narrower, {"version": current["version"], "lists": {"fields": current["data"]["fields"][:1]}})
    assert c == 200, r
    eq("removing a field also hides its historical values", car_events(car_types[1])[0]["changes"], [])
    eq("the other type still has its field", car_events(car_types[0])[0]["changes"][0]["new"], "New")

    own = made("RLS Owner", "rls_owner", [{"name": "id", "label": "ID", "type": "Integer", "key": True}, {"name": "name", "label": "Name", "type": "Text"}])
    item = made("RLS Item", "rls_item", [{"name": "id", "label": "ID", "type": "Integer", "key": True}, {"name": "title", "label": "Title", "type": "Text"}, {"name": "ownerId", "label": "Owner", "type": "Integer"}])
    fu = lambda o_, n: next(f["uuid"] for f in o_["data"]["fields"] if f["name"] == n)
    c, r = dee("PUT", S + "objects/" + item["uuid"], {"version": item["version"], "lists": {"relationships": [{"name": "owner", "type": "MANY_TO_ONE", "target": own["uuid"], "from": fu(item, "ownerId"), "to": fu(own, "id")}]}}); assert c == 200, r
    sql_one("insert into appdata.rls_owner(id,name) values (1,'Shown'),(2,'Hidden'); insert into appdata.rls_item(id,title,ownerid) values (1,'mine',1),(2,'theirs',2)")
    c, r = dee("PUT", S + "objects/" + own["uuid"], {"version": own["version"], "lists": {"rowSecurity": [{"everyone": True, "expr": "a!queryFilter(field: 'recordType!RLS Owner.fields.name', operator: \"=\", value: \"Shown\")"}]}}); check("rules on the related record type", c == 200, r)
    q = lambda e: dee("POST", "/suite/api/studio/test", {"expression": e})[1]
    rows = q("a!queryRecordType(recordType: 'recordType!RLS Item', fields: {'recordType!RLS Item.fields.title', 'recordType!RLS Item.relationships.owner.fields.name'}, pagingInfo: a!pagingInfo(1, 10)).data")
    check("a related record someone can't see comes back empty", "Hidden" not in json.dumps(rows) and "Shown" in json.dumps(rows), rows)
    n = q("a!queryRecordType(recordType: 'recordType!RLS Item', filters: a!queryFilter(field: 'recordType!RLS Item.relationships.owner.fields.name', operator: \"=\", value: \"Hidden\"), pagingInfo: a!pagingInfo(1, 10), fetchTotalCount: true).totalCount")
    eq("and can't be found by filtering on it", n.get("value"), 0)
    eq("they see only their own owners", q("a!queryRecordType(recordType: 'recordType!RLS Owner', pagingInfo: a!pagingInfo(1, 10), fetchTotalCount: true).totalCount").get("value"), 1)

    section("Record paging, relationships and aggregates")
    def records(args, suffix=""):
        return q(f"a!queryRecordType(recordType:'recordType!RLS Item',{args}){suffix}").get("value")
    related = "'recordType!RLS Item.relationships.owner.fields.name'"
    field = "'recordType!RLS Item.fields.id'"
    eq("sort on a guarded relationship", records(f"pagingInfo:a!pagingInfo(1,-1,a!sortInfo({related},true))",".identifiers"),[2,1])
    eq("related filters keep only visible matches", records(f'filters:a!queryFilter({related},"=","Shown"),pagingInfo:a!pagingInfo(1,2)',".identifiers"),[1])
    late = records("pagingInfo:a!pagingInfo(20,3),fetchTotalCount:true")
    eq("empty late page retains count and offset", [late[k] for k in ("startIndex","totalCount","data","identifiers")],[20,2,[],[]])
    eq("skip count explicitly",records("pagingInfo:a!pagingInfo(1,1),fetchTotalCount:false",".totalCount"),-1)
    for page in ["0,1","1,-2"]:
        eq("invalid record paging "+page,records(f"pagingInfo:a!pagingInfo({page})"),None)
    agg = f"""fields:a!aggregationFields(groupings:a!grouping(field:{related},alias:"owner"),
        measures:{{a!measure(function:"COUNT",field:{field},alias:"n"),
        a!measure(function:"SUM",field:{field},alias:"amount",filters:a!queryFilter({field},">",1))}})"""
    ordered = f'{agg},pagingInfo:a!pagingInfo(1,-1,a!sortInfo("amount",false))'
    groups = records(ordered)
    eq("guarded grouping and independently filtered measure",groups["data"],[dict(owner=None,n=1,amount=2),dict(owner="Shown",n=1,amount=None)])
    eq("group count beyond end",records(agg+",pagingInfo:a!pagingInfo(4,1)",".totalCount"),2)
    eq("skip aggregate count",records(ordered+",fetchTotalCount:false",".totalCount"),-1)
    eq("duplicate aliases rejected",records(ordered.replace('alias:"amount"','alias:"N"')),None)
    listing = Screen(dee,kind="recordList",type=item["uuid"])
    def search_list(term):
        grid = find(listing.ui,lambda v: "totalCount" in v)
        c, result = dee("POST","/suite/api/event",dict(screen=listing.r["screen"],revision=listing.r.get("revision",0),id=grid["#id"],grid=dict(search=term)))
        assert c == 200,result
        listing.r.update(result)
        listing.ui = result["ui"]
        return find(listing.ui,lambda v: "totalCount" in v)["totalCount"]
    eq("list search ignores case, treats wildcards literally and clears",[search_list(x) for x in [" MiNe ","%","_",""]],[1,0,0,2])

    eq("filter standalone list for export",search_list("mine"),1)
    code, body, _ = dee.raw("GET",f"/suite/api/records/{item['uuid']}/export?screen={listing.r['screen']}",node=b)
    eq("standalone export keeps search across nodes",(code,len(list(csv.reader(io.StringIO(body.decode("utf-8-sig")))))),(200,2))
    current = dee("GET",S+"objects/"+own["uuid"])[1]
    link = dict(name="items",type="ONE_TO_MANY",target=item["uuid"],**{"from":fu(own,"id"),"to":fu(item,"ownerId")})
    c,r = dee("PUT",S+"objects/"+own["uuid"],dict(version=current["version"],lists=dict(relationships=[link])))
    assert c == 200,r
    assert sql("insert into appdata.rls_item(id,title,ownerid) values (3,'other',1); insert into appdata.rls_owner values (3,'Empty')")
    for asc,expected in [("true",[3,1,2]),("false",[2,1,3])]:
        expr = f"""a!queryRecordType(recordType:'recordType!RLS Owner',pagingInfo:a!pagingInfo(1,-1,
            a!sortInfo('recordType!RLS Owner.relationships.items.fields.title',{asc}))).identifiers"""
        eq("sort by first child in requested direction "+asc,adm("POST",S+"test",dict(expression=expr))[1].get("value"),expected)
    for operator, expected in [("=", [1]),("<>",[2,3]),("not in",[2,3]),("not includes",[2,3]),("not starts with",[2,3]),("not ends with",[2,3]),("is null",[3])]:
        expr = f"""a!queryRecordType(recordType:'recordType!RLS Owner',pagingInfo:a!pagingInfo(1,-1),
            filters:a!queryFilter('recordType!RLS Owner.relationships.items.fields.title',"{operator}","mine")).identifiers"""
        eq("filter through many children "+operator,adm("POST",S+"test",dict(expression=expr))[1].get("value"),expected)

    many = lambda: adm("POST",S+"test",dict(expression="count(a!queryRecordType(recordType:'recordType!RLS Owner',fields:'recordType!RLS Owner.relationships.items',pagingInfo:a!pagingInfo(1,10)).data[1].items)"))
    assert sql("insert into appdata.rls_item(id,title,ownerid) select i,'bulk',1 from generate_series(1001,13000) i")
    eq("every related record is loaded",many()[1].get("value"),12002)
    assert sql("insert into appdata.rls_item(id,title,ownerid) select i,'bulk',1 from generate_series(13001,51001) i")
    c,r = many(); check("too many are refused, not left out",c==400 and "more than 50000 related" in str(r),r)
    assert sql("delete from appdata.rls_item where id>1000")
    child = "'recordType!RLS Owner.relationships.items.fields.id'"
    parent = "'recordType!RLS Owner.fields.id'"
    measures = f"""a!queryRecordType(recordType:'recordType!RLS Owner',fields:a!aggregationFields(
        groupings:a!grouping(field:{parent},alias:"owner"),
        measures:{{a!measure(function:"COUNT",field:{child},alias:"n"),
        a!measure(function:"SUM",field:{child},alias:"total"),
        a!measure(function:"COUNT",field:{parent},alias:"parents")}}),pagingInfo:a!pagingInfo(1,-1)).data"""
    eq("count children without duplicating parents",adm("POST",S+"test",dict(expression=measures))[1].get("value"),
       [dict(owner=1,n=2,total=4,parents=1),dict(owner=2,n=1,total=2,parents=1),dict(owner=3,n=0,total=None,parents=1)])

    grouped = measures.replace("field:"+parent+',alias:"owner"', "field:"+child+',alias:"owner"')
    c, r = adm("POST",S+"test",dict(expression=grouped.replace('a!measure(function:"COUNT",field:'+parent,'a!measure(function:"SUM",field:'+parent)))
    check("a parent's own field can't be summed per item", "sum and average fields of those items" in json.dumps(r), r)
    eq("group by visible child",adm("POST",S+"test",dict(expression=grouped))[1]["value"],
       [dict(owner=i,n=1,total=i,parents=1) for i in [1,2,3]] + [dict(owner=None,n=0,total=None,parents=1)])
    for expr, expected in [(measures,[1,1,0]),(grouped,[1,1,0,0])]:
        filtered = expr.replace('alias:"n"',f'alias:"n",filters:a!queryFilter({child},"<",3)')
        eq("measure filters test each item",[row["n"] for row in adm("POST",S+"test",dict(expression=filtered))[1]["value"]],expected)
    # The title selects one item of parent 1, the parent predicate selects all of parent 2.
    title = child.replace(".id'",".title'")
    predicate = f'a!queryLogicalExpression(operator:"OR",filters:{{a!queryFilter({title},"=","mine"),a!queryFilter({parent},"=",2)}})'
    mixed = measures.replace('alias:"total"',f'alias:"total",filters:{predicate}')
    eq("measure logical expression mixes item and parent fields",[row["total"] for row in adm("POST",S+"test",dict(expression=mixed))[1]["value"]],[1,2,None])
    distinct = measures.replace(f'groupings:a!grouping(field:{parent},alias:"owner"),','').replace('function:"COUNT",field:'+child,'function:"DISTINCT_COUNT",field:'+child.replace(".id'",".ownerId'"))
    eq("distinct related keys across all parents",adm("POST",S+"test",dict(expression=distinct))[1]["value"],
       [dict(n=2,total=6,parents=3)])

    current = dee("GET",S+"objects/"+item["uuid"])[1]
    visible = """a!queryFilter(field:'recordType!RLS Item.fields.title',operator:"=",value:"mine")"""
    c,r = dee("PUT",S+"objects/"+item["uuid"],dict(version=current["version"],lists=dict(rowSecurity=[dict(everyone=True,expr=visible)])))
    assert c == 200,r
    for aggregate in [measures,grouped]:
        eq("both parent and child guards apply to measures",q(aggregate).get("value"),[dict(owner=1,n=1,total=1,parents=1)])
    negative = """a!queryRecordType(recordType:'recordType!RLS Owner',pagingInfo:a!pagingInfo(1,-1),
        filters:a!queryFilter('recordType!RLS Owner.relationships.items.fields.title',"not includes","other")).identifiers"""
    eq("hidden child cannot veto a parent",q(negative).get("value"),[1])

    exercise_collections(adm, dee, made, sql)
    exercise_hidden_folder(adm, dee, sql)
    exercise_live_fields(adm, dee, made, sql, sql_one)
    exercise_expression_options(adm)
    exercise_catalog(adm)
    exercise_record_edges(adm, dee, sql)
    exercise_typed_filters(adm, dee, sql)
    import record_queries
    record_queries.exercise(adm, dee, made, sql, check)
    import record_writes
    record_writes.exercise(adm, b, made, sql, sql_one, Screen, check)
    exercise_cast_store(adm)
    exercise_upload_versions(adm)
    exercise_grid_actions(adm,sql)

    section("Provisioning with SCIM")
    SC, PO = "/suite/scim/v2", ["urn:ietf:params:scim:api:messages:2.0:PatchOp"]
    eq("without a token it's refused", Client(a)("GET", SC + "/Users")[0], 401)
    bogus = Client(a); bogus.h["authorization"] = "Bearer not-a-real-token"; eq("so is a wrong token", bogus("GET", SC + "/Users")[0], 401)
    c, r = adm("POST", "/suite/api/admin/scim", {"name": "Entra"}); check("an administrator makes a token", c == 200 and len(r["token"]) > 40, r)
    idp = Client(a); idp.h["authorization"] = "Bearer " + r["token"]
    check("it can't be used to sign in or build", idp("GET", "/suite/api/home")[0] == 401 and idp("GET", S + "objects")[0] == 401)
    check("the provider can read what Papillon supports", idp("GET", SC + "/ServiceProviderConfig")[1].get("patch", {}).get("supported") is True)
    eq("it looks someone up before making them", idp("GET", SC + '/Users?filter=userName%20eq%20%22pat%22')[1]["totalResults"], 0)
    pat = {"schemas": ["urn:ietf:params:scim:schemas:core:2.0:User"], "userName": "pat", "active": True, "name": {"givenName": "Pat", "familyName": "Ng"}, "emails": [{"value": "pat@example.com", "type": "work", "primary": True}]}
    c, r = idp("POST", SC + "/Users", pat); check("it makes an account", c == 201 and r["id"] == "pat" and r["active"] is True, r)
    u = next(x for x in adm("GET", "/suite/api/admin/users")[1] if x["username"] == "pat"); check("as a user, with the details sent", u["role"] == "user" and u["email"] == "pat@example.com", u)
    eq("twice is refused", idp("POST", SC + "/Users", pat)[0], 409)
    c, r = idp("PATCH", SC + "/Users/pat", {"schemas": PO, "Operations": [{"op": "Replace", "path": "name.familyName", "value": "Lee"}]}); check("it changes details, as Entra ID sends them", c == 200 and r["name"]["familyName"] == "Lee", r)
    assert sql("insert into pp_document(id,name,ext,size,bytes,created_by,locked_by) values ('lock-check','Plan','txt',1,'x','admin','admin')")
    eq("a locked document keeps its name and folder", [sql("update pp_document set name='Other' where id='lock-check'"), sql("update pp_document set folder='elsewhere' where id='lock-check'")], [False, False])
    check("rewriting the same name and folder is fine", sql("update pp_document set name='Plan', folder=null where id='lock-check'"))
    check("once unlocked it can be renamed", sql("update pp_document set locked_by=null where id='lock-check'") and sql("update pp_document set name='Other' where id='lock-check'"))
    assert sql("delete from pp_document where id='lock-check'")
    eq("the audit names what provisioning changed", sql_one("select detail from pp_audit where action='user-change' and target='pat' order by id desc limit 1"), "provisioned: last name")
    eq("but not the username", idp("PATCH", SC + "/Users/pat", {"schemas": PO, "Operations": [{"op": "replace", "path": "userName", "value": "pat2"}]})[0], 400)
    ENT = "urn:ietf:params:scim:schemas:extension:enterprise:2.0:User"
    check("it says it takes the enterprise extension", any(x.get("schemaExtensions") == [{"schema": ENT, "required": False}] for x in idp("GET", SC + "/ResourceTypes")[1]["Resources"]))
    c, r = idp("PATCH", SC + "/Users/pat", {"schemas": PO, "Operations": [{"op": "add", "path": ENT + ":department", "value": "Facilities"}, {"op": "replace", "path": ENT + ":manager", "value": "ben"}]})
    check("it sets the department and manager, as Okta and Entra ID send them", c == 200 and r[ENT] == {"department": "Facilities", "manager": {"value": "ben", "$ref": r[ENT].get("manager", {}).get("$ref")}}, r)
    u = next(x for x in adm("GET", "/suite/api/admin/users")[1] if x["username"] == "pat"); check("which become the department and supervisor", (u["department"], u["supervisor"]) == ("Facilities", "ben"), u)
    c, r = idp("PATCH", SC + "/Users/pat", {"schemas": PO, "Operations": [{"op": "replace", "value": {ENT: {"manager": {"value": "nobody-here"}}}}]})
    check("a manager who isn't provisioned leaves no supervisor", c == 200 and "manager" not in r[ENT] and r[ENT]["department"] == "Facilities", r)
    c, r = idp("PATCH", SC + "/Users/pat", {"schemas": PO, "Operations": [{"op": "remove", "path": ENT + ":department"}]}); check("removing the department clears it", c == 200 and r[ENT] == {}, r)
    c, r = idp("POST", SC + "/Users", {**pat, "userName": "quin", "emails": [{"value": "quin@example.com"}], ENT: {"department": "Ops", "manager": {"value": "pat"}}})
    check("a new account takes them too", c == 201 and r[ENT]["department"] == "Ops" and r[ENT]["manager"]["value"] == "pat", r)
    c, r = idp("PUT", SC + "/Users/quin", {**pat, "userName": "quin", "emails": [{"value": "quin@example.com"}]}); check("a replacement without the extension leaves them", c == 200 and r[ENT]["department"] == "Ops", r)
    quin = {k: v for k, v in pat.items() if k != "active"} | {"userName": "quin", "emails": [{"value": "quin@example.com"}]}
    eq("a status sent as text turns the account off", idp("PUT", SC + "/Users/quin", quin | {"active": "False"})[1]["active"], False)
    eq("a replacement without a status leaves it off", idp("PUT", SC + "/Users/quin", quin)[1]["active"], False)
    eq("and one with it turns it on", idp("PUT", SC + "/Users/quin", quin | {"active": True})[1]["active"], True)
    c, r = idp("PUT", SC + "/Users/quin", {**pat, "userName": "quin", "emails": [{"value": "quin@example.com"}], ENT: {"department": "", "manager": None}}); check("one with it empty clears them", c == 200 and r[ENT] == {}, r)
    c, r = idp("PATCH", SC + "/Users/pat", {"schemas": PO, "Operations": [{"op": "replace", "path": ENT + ":manager", "value": "quin"}]}); assert r[ENT]["manager"]["value"] == "quin", r
    c, r = idp("PATCH", SC + "/Users/quin", {"schemas": PO, "Operations": [{"op": "replace", "path": ENT + ":manager", "value": "pat"}]}); check("a manager that would make a loop is left out", c == 200 and "manager" not in r[ENT], r)
    c, r = idp("PATCH", SC + "/Users/admin", {"schemas": PO, "Operations": [{"op": "replace", "path": ENT + ":department", "value": "Elsewhere"}]})
    check("an administrator's department stays Papillon's", next(u for u in adm("GET", "/suite/api/admin/users")[1] if u["username"] == "admin")["department"] != "Elsewhere")
    g = idp("GET", SC + '/Groups?filter=displayName%20eq%20%22EQ%20Approvers%22')[1]["Resources"]; check("it finds a group by name", len(g) == 1, g); gid = g[0]["id"]
    c, r = idp("PATCH", SC + f"/Groups/{gid}", {"schemas": PO, "Operations": [{"op": "add", "path": "members", "value": [{"value": "pat"}]}]})
    check("it adds a member", c == 200 and "pat" in [m["value"] for m in r["members"]], r)
    c, r = idp("PATCH", SC + f"/Groups/{gid}", {"schemas": PO, "Operations": [{"op": "remove", "path": 'members[value eq "pat"]'}]}); check("and removes one", c == 200 and "pat" not in [m["value"] for m in r["members"]], r)
    eq("someone it doesn't know can't be added", idp("PATCH", SC + f"/Groups/{gid}", {"schemas": PO, "Operations": [{"op": "add", "path": "members", "value": [{"value": "nobody-here"}]}]})[0], 400)
    check("Papillon's own role groups are out of its reach", all(not x["id"].startswith("SYSTEM_") for x in idp("GET", SC + "/Groups")[1]["Resources"]))
    c, r = idp("POST", SC + "/Groups", {"schemas": ["urn:ietf:params:scim:schemas:core:2.0:Group"], "displayName": "Night Crew", "members": [{"value": "pat"}]})
    check("it makes a group", c == 201 and any(x["name"] == "Night Crew" and "pat" in [m["id"] for m in x["members"]] for x in adm("GET", "/suite/api/admin/groups")[1]), r)
    crew = SC + f"/Groups/{r['id']}"
    c, x = idp("PATCH", crew, {"schemas": PO, "Operations": [{"op": "remove", "path": "members", "value": {"value": "pat"}}]}); check("a single member needs no list", c == 200 and not x.get("members"), x)
    eq("too many operations are refused, not cut short", idp("PATCH", crew, {"schemas": PO, "Operations": [{"op": "add", "path": "members", "value": [{"value": "pat"}]}] * 5001})[0], 413)
    c, x = idp("POST", SC + "/Groups", {"schemas": ["urn:ietf:params:scim:schemas:core:2.0:Group"], "displayName": "Ghost Crew", "members": [{"value": "nobody-here"}]})
    check("a group with an unknown member isn't half made", c == 400 and not any(g_["name"] == "Ghost Crew" for g_ in adm("GET", "/suite/api/admin/groups")[1]), (c, x))
    eq("but doesn't delete groups, which applications use", idp("DELETE", SC + f"/Groups/{r['id']}")[0], 405)
    ben_ = Client(a, "ben", passwords["ben"]); assert ben_("GET", "/suite/api/home")[0] == 200
    c, r = idp("PATCH", SC + "/Users/pat", {"schemas": PO, "Operations": [{"op": "Replace", "path": "active", "value": "False"}]}); check("it turns someone off", c == 200 and r["active"] is False, r)
    c, r = idp("PATCH", SC + "/Users/ben", {"schemas": PO, "Operations": [{"op": "replace", "value": {"active": False}}]})
    check("which signs them out at once", c == 200 and (ben_ is None or ben_("GET", "/suite/api/home")[0] == 401), (c, r))
    idp("PATCH", SC + "/Users/ben", {"schemas": PO, "Operations": [{"op": "replace", "path": "active", "value": True}]})
    eq("it can turn an administrator off, but not back on", idp("PATCH", SC + "/Users/zoe", {"schemas": PO, "Operations": [{"op": "replace", "path": "active", "value": True}]})[0], 403)
    idp("PATCH", SC + "/Users/admin", {"schemas": PO, "Operations": [{"op": "replace", "path": "emails[type eq \"work\"].value", "value": "evil@example.com"}]})
    check("nor change an administrator's details", next(u for u in adm("GET", "/suite/api/admin/users")[1] if u["username"] == "admin")["email"] != "evil@example.com")
    if sql_one("select count(*) from pp_user where role='admin' and active") == "1":
        eq("the last administrator can't be turned off", idp("DELETE", SC + "/Users/admin")[0], 409)
    check("what it does is in the audit log", sql_one("select count(*) from pp_audit where username='scim:Entra'") not in ("", "0"))
    tid = adm("GET", "/suite/api/admin/scim")[1]["tokens"][0]["id"]; adm("DELETE", f"/suite/api/admin/scim/{tid}")
    eq("a revoked token stops working", idp("GET", SC + "/Users")[0], 401)
    os.kill(a.pid(), signal.SIGKILL); bkey = Client(b, key=dk)
    eq("node b still serves after node a is killed", ana("GET", "/suite/api/home", node=b)[0], 200)
    # Read from the table: the admin page lists only the newest 100
    mail = until(lambda: sql_one("select recipients from pp_outbox where subject='Reminder 2' and status='held' limit 1"), 40)
    check("node b runs node a's timer and the email is held", mail == "ana@example.com", (mail, sql_one("select count(*) filter (where id >= (select min(id) from pp_outbox where subject='Reminder 2')) || ' newer of ' || count(*) from pp_outbox")))
    print("  outbox:", sql_one("select count(*) filter (where id >= (select min(id) from pp_outbox where subject='Reminder 2')) || ' since the reminder, of ' || count(*) from pp_outbox"))
    down = until(lambda: [n["name"] for n in bkey("GET", "/suite/api/admin/overview")[1]["nodes"] if not n["up"]], 45); eq("node a is reported down", down, ["node-a"])
    r = a.cli("start"); check("node a comes back after a crash", r.returncode == 0, r)

    section("Failed step rollback")
    c, o = adm("GET", f"{S}objects/{pm}"); m = o["model"]
    m["nodes"][0]["to"][0]["to"] = 2
    m["nodes"][2]["outputs"] = [{"target": "missing", "expr": "1"}]
    c, r = adm("PUT", f"{S}objects/{pm}", {"version": o["version"], "model": m}); assert c == 200, r
    before = len(adm("GET", "/suite/api/admin/outbox")[1])
    c, r = adm("POST", f"{S}objects/{pm}/start", {"inputs": {}}); assert c == 200, r
    eq("invalid email output pauses process", adm("GET", f"{S}process/{r['id']}")[1]["status"], "paused")
    eq("failed step leaves no email queued", len(adm("GET", "/suite/api/admin/outbox")[1]), before)

    section("Case Management")
    r = a.cli("deploy", "import", cases_zip, "--name", "Cases", "--url", a.url, "--key", dk)
    check("case management imports", r.returncode == 0 and "FAILED" not in r.stdout, r.stdout + r.stderr)
    def violation(label, query, code, constraint, database="dev"):
        result = psql(query, database)
        check(label, result.returncode == 1 and f"ERROR:  {code}:" in result.stderr and
              f"CONSTRAINT NAME:  {constraint}\n" in result.stderr, result.stderr)
    violation("plain import enforces field scope", "insert into appdata.cm_field(scope) values ('Type')", "23514", "cm_field_scope")
    violation("case types require a real category", "insert into appdata.cm_case_type(categoryid, defaultteam) values (-1, 'test')", "23503", "cm_case_type_categoryid_fkey")
    catalog = {(o["kind"], o["name"]): o["uuid"] for o in dev("GET", S + "objects")[1]}
    for record, field in [("CM Category", "managerGroup"), ("CM Case Type", "defaultTeam")]:
        obj = dev("GET", S + "objects/" + catalog["recordType", record])[1]
        eq(f"{record}.{field} is a Group", next(f["type"] for f in obj["data"]["fields"] if f["name"] == field).split("}")[-1], "Group")
    cm = catalog["application", "Case Management"]
    r = a.cli("deploy", "export", cm, "--out", TMP / "cases.zip", "--url", a.url, "--key", dk)
    check("export case management", r.returncode == 0, r.stderr)
    c, r = pr.form(f"{DEP}/deployments", {"name": "Cases", "packageFileName": "cases.zip"}, [("cases.zip", (TMP / "cases.zip").read_bytes())])
    check("reimport exported case management", c == 200 and wait_for(pr, "deployments", r["uuid"])["status"] == "COMPLETED", r)
    violation("export preserves field scope", "insert into appdata.cm_field(scope) values ('Category')", "23514", "cm_field_scope", "prod")
    check("load sample case configuration", sql((ROOT / "examples/case-management.sql").read_text()))
    for page, labels in [("categories", ["Buildings", "Technology", "CM Facilities", "CM IT Managers"]), ("types", ["Repair", "Room booking", "Account access", "CM Maintenance", "CM IT Support"]),
                         ("fields", ["Contact number", "Building", "Fault"]), ("blocks", ["Triage", "Fix it", "Grant access"])]:
        screen = Screen(adm, kind="page", site="case-setup", page=page)
        check(f"case {page} list", screen.status == 200 and all(label in json.dumps(screen.ui) for label in labels), str(screen.r)[:400])
    violation("a field cannot target both a category and a type", "update appdata.cm_field set categoryid=(select id from appdata.cm_category where name='Buildings') where label='Fault'", "23514", "cm_field_scope")
    violation("a scoped field needs a target", "update appdata.cm_field set categoryid=null where label='Building'", "23514", "cm_field_scope")
    c, r = dev("POST", S + "objects", {"kind": "recordType", "name": "Odd Type", "table": "odd_type", "fields": [{"name": "id", "type": "Integer", "key": True}, {"name": "at", "type": "Date and Time"}]})
    check("a record field of an unknown type is refused, not turned into text", c == 400 and "Date and Time" in str(r), (c, r))
    objs = {(o["kind"], o["name"]): o["uuid"] for o in dev("GET", S + "objects")[1]}
    PW = "a long password 9"
    people = [("rita", "CM Requesters"), ("wendy", "CM Maintenance"), ("nate", "CM North Team"), ("maria", "CM Facilities"), ("ivy", "CM IT Support"), ("otto", "CM IT Managers")]
    for n, g in people: a.cli("user", "add", n, "--first-name", n.title(), "--last-name", "Test", "--email", f"{n}@example.com", "--group", g, "--group", "CM Everyone", "--password-stdin", stdin=PW + "\n")
    U = {n: Client(a, n, PW) for n, _ in people}
    CASE = objs["recordType", "CM Case"]
    def actions(screen): return {x["title"]: x for x in (screen.r.get("record") or {}).get("actions", [])} if isinstance(screen.r, dict) else {}
    section("Case Management: Opening a repair in North Hall, as a requester")
    x = Screen(U["rita"], kind="page", site="requests", page="new"); check("requester opens the New Request page", x.status == 200, x.r)
    kinds = find(x.ui, labelled("Kind of case"))["choiceLabels"]
    x.send("Kind of case", kinds.index("Buildings: Repair") + 1)
    check("the repair's questions appear", all(find(x.ui, labelled(l)) for l in ("Contact number", "Building", "Fault")), x.text()[:600])
    x.send("Title", "Leaking tap"); x.send("Building", 1); x.send("Fault", "Tap in room 2 drips"); x.send("Anything else", "Since Monday")
    c, r = x.send("Open case"); check("the case opens", c == 200 and r.get("done"), r)
    cid = until(lambda: sql_one("select id from appdata.cm_case where title='Leaking tap'"))
    eq("routed to the North team", sql_one(f"select o.name from appdata.cm_case c join pp_object o on o.uuid=c.team where c.id={cid}"), "CM North Team")
    eq("numbered from its type", sql_one(f"select number from appdata.cm_case where id={cid}"), f"REP-{10000 + int(cid)}")
    eq("its tasks are copied from the workflow", sql_one(f"select string_agg(name || ':' || status, ', ' order by position) from appdata.cm_task where caseid={cid}"), "Check the details:Open, Choose who fixes it:Pending, Get a contractor quote:Pending, Photo of the repair:Pending, Your request is done:Pending")
    eq("its answers are kept", sql_one(f"select string_agg(v.value, '|' order by f.position) from appdata.cm_value v join appdata.cm_field f on f.id=v.fieldid where v.caseid={cid}"), "North Hall|Tap in room 2 drips")
    check("the history says so", "routed to CM North Team" in sql_one(f"select what from appdata.cm_event where caseid={cid}"), sql_one(f"select what from appdata.cm_event where caseid={cid}"))
    task = lambda who, name: until(lambda: next((t for t in U[who]("GET", "/suite/api/tasks")[1] if t["name"].startswith(name)), None), 20)

    section("Case Management: Working it, as the North team")
    x = Screen(U["nate"], kind="page", site="cases", page="team-cases"); check("Team Cases opens", x.status == 200, x.r)
    check("and lists the case, unclaimed", "Leaking tap" in x.text() and "Unclaimed" in x.text(), x.text()[:800])
    check("Maintenance doesn't see it", "Leaking tap" not in Screen(U["wendy"], kind="page", site="cases", page="team-cases").text())
    t = task("nate", "Check the details"); check("the first task reaches the team", t, U["nate"]("GET", "/suite/api/tasks")[1])
    check("but not another team", not any(x["name"].startswith("Check the details") for x in U["wendy"]("GET", "/suite/api/tasks")[1]))
    v = Screen(U["nate"], kind="record", type=CASE, id=int(cid)); check("the case view opens", v.status == 200, v.r)
    check("it shows the answers and the next task", all(s in v.text() for s in ("North Hall", "Tap in room 2 drips", "Check the details")), v.text()[:1500])
    acts = actions(v); check("a teammate can claim it", "Claim" in acts, acts)
    c = Screen(U["nate"], kind="start", model=acts["Claim"]["target"], recordType=CASE, action=acts["Claim"]["uuid"], id=int(cid)); check("claim form opens", c.status == 200, c.r)
    code, r = c.send("Claim"); check("claimed", code == 200 and r.get("done"), r)
    eq("now nate's, in progress", sql_one(f"select owner || ' ' || status from appdata.cm_case where id={cid}"), "nate In progress")
    check("My Cases lists it", "Leaking tap" in Screen(U["nate"], kind="page", site="cases", page="my-cases").text())
    f = Screen(U["nate"], kind="task", id=t["id"]); check("the task form opens", f.status == 200, f.r)
    f.send("Note", "Spoke to Rita"); code, r = f.send("Done"); check("confirmed", code == 200 and r.get("done"), r)
    t = task("nate", "Choose who fixes it"); check("the decision comes next", t)
    f = Screen(U["nate"], kind="task", id=t["id"]); code, r = f.send("Record decision"); check("a decision needs an answer", code == 200 and r.get("problems"), r)
    f.send("Decision", 1); code, r = f.send("Record decision"); check("decided", code == 200 and r.get("done"), r)
    t = task("nate", "Photo of the repair"); check("then the upload", t)
    doc = U["nate"].upload("tap.jpg", b"\xff\xd8pretend photo")
    f = Screen(U["nate"], kind="task", id=t["id"]); f.send("Document", [doc]); code, r = f.send("Attach and finish"); check("attached", code == 200 and r.get("done"), r)
    check("the case closes after the email", until(lambda: sql_one(f"select status from appdata.cm_case where id={cid}") == "Closed", 20), sql_one(f"select status from appdata.cm_case where id={cid}"))
    eq("each task's outcome is kept", sql_one(f"select string_agg(outcome, ' | ' order by position) from appdata.cm_task where caseid={cid}"), "Confirmed | Our team | Skipped: only when Choose who fixes it = A contractor | tap | Sent to rita@example.com")
    check("the requester got the email", "rita@example.com" in sql_one("select string_agg(recipients || ':' || subject, ',') from pp_outbox"), sql_one("select string_agg(recipients || ':' || subject, ',') from pp_outbox"))
    v = Screen(U["nate"], kind="record", type=CASE, id=int(cid)); check("documents tab has the photo", "documentDownloadLink" in v.text() and "\"label\": \"tap\"" in v.text())
    check("history has every step", int(sql_one(f"select count(*) from appdata.cm_event where caseid={cid}")) >= 6, sql_one(f"select string_agg(what, ' / ' order by id) from appdata.cm_event where caseid={cid}"))

    before_notes = sql_one("select count(*) from appdata.cm_note")
    code, result = v.send("Summarize case")
    check("AI off leaves a useful case", code == 200 and "AI is off." in v.text(), result)
    code, result = v.send("Summarize case", node=b)
    check("team sees an on-demand briefing", code == 200 and "Plain answer to:" in v.text(), result)
    sent = str(AI_SEEN[-1]["messages"][-1])
    check("only this case's notes and document reach the skill", all(x in sent for x in ["Leaking tap","Tap in room 2 drips","Spoke to Rita","data:image/jpeg;base64,"]), sent)
    v.send("Dismiss summary")
    check("the summary goes away without writing a note", "Plain answer to:" not in v.text() and sql_one("select count(*) from appdata.cm_note") == before_notes)
    section("Case Management: Requesters")
    r_ = Screen(U["rita"], kind="page", site="requests", page="mine"); check("My Requests lists her case", "Leaking tap" in r_.text(), r_.r)
    v = Screen(U["rita"], kind="record", type=CASE, id=int(cid)); check("she can open it", v.status == 200, v.r)
    check("the requester has no briefing action", "Summarize case" not in v.text())
    check("she sees her shared note but not the team's", "Since Monday" in v.text() and "Spoke to Rita" not in v.text(), v.text()[:300])
    check("she can't claim or cancel", not {"Claim", "Cancel case"} & set(actions(v)), actions(v))
    check("nor download the team's upload", '"label": "tap"' not in v.text())
    eq("the team's steps are internal history", sql_one(f"select bool_and(e.internal) and count(*) >= 2 from appdata.cm_event e join appdata.cm_task t on t.caseid=e.caseid and e.what = t.name || ': ' || t.outcome where e.caseid={cid} and t.kind in ('Confirm','Decision','Upload')"), "t")
    for m in ("CM Run Case", "CM Create Case"):
        check(f"she can't start {m} herself", Screen(U["rita"], kind="start", model=objs["processModel", m]).status == 403)
    check("she can't open the workspace", Screen(U["rita"], kind="page", site="cases", page="team-cases").status in (403, 404))
    eq("Maintenance can't open North's case", Screen(U["wendy"], kind="record", type=CASE, id=int(cid)).status in (400, 403, 404), True)

    section("Case Management: Routing: a South Hall repair goes to Maintenance")
    x = Screen(U["wendy"], kind="page", site="cases", page="new"); kinds = find(x.ui, labelled("Kind of case"))["choiceLabels"]
    x.send("Kind of case", kinds.index("Buildings: Repair") + 1); x.send("Title", "Broken window"); x.send("Building", 2); x.send("Fault", "Cracked pane")
    x.send("For", [{"$obj": "user", "id": "rita"}])
    code, r = x.send("Open case"); check("a worker opens one for someone", code == 200 and r.get("done"), r)
    c2 = until(lambda: sql_one("select id from appdata.cm_case where title='Broken window'"))
    eq("routed to the default team", sql_one(f"select o.name from appdata.cm_case c join pp_object o on o.uuid=c.team where c.id={c2}"), "CM Maintenance")
    eq("for rita, opened by wendy", sql_one(f"select requester || ' ' || openedby from appdata.cm_case where id={c2}"), "rita wendy")

    section("Case Management: Control panel, as a case manager")
    CTYPE = objs["recordType", "CM Case Type"]; BLOCK = objs["recordType", "CM Block"]
    grp = lambda name: {"$obj": "group", "id": objs["group", name]}
    def list_action(who, site, page, title):
        p = Screen(U[who], kind="page", site="case-setup", page=page)
        acts_ = {x["title"]: x for x in (p.r.get("record") or {}).get("actions", [])}
        return p, acts_.get(title)
    p, act = list_action("maria", "case-setup", "types", "New case type"); check("a manager sees New case type", act, p.r if p.status != 200 else (p.r.get("record")))
    f = Screen(U["maria"], kind="start", model=act["target"], recordType=CTYPE, action=act["uuid"]); check("its form opens", f.status == 200, f.r)
    cats = find(f.ui, labelled("Category"))["choiceLabels"]; eq("she can only use her own categories", cats, ["Buildings"])
    f.send("Category", 1); f.send("Name", "Lift fault"); f.send("Number prefix", "LIFT"); f.send("Default team", [grp("CM Maintenance")])
    for _ in range(2): f.send(lambda v: v.get("label") == "Add a task block" and "#id" in v)
    rows = find(f.ui, lambda v: v.get("#t") == "gridLayout" and v.get("rows") is not None and "Order" in json.dumps(v.get("headerCells")))["rows"]
    blocks = rows[0]["contents"][1]["choiceLabels"]
    f.event(rows[0]["contents"][1]["#id"], blocks.index("Triage") + 1)
    rows = find(f.ui, lambda v: v.get("#t") == "gridLayout" and "Order" in json.dumps(v.get("headerCells")))["rows"]
    f.event(rows[1]["contents"][1]["#id"], blocks.index("Tell them") + 1)
    code, r = f.send("Save"); check("she saves a new case type with a workflow", code == 200 and r.get("done"), r)
    lift = until(lambda: sql_one("select id from appdata.cm_case_type where name='Lift fault'"))
    eq("its workflow is saved in order", sql_one(f"select string_agg(b.name, ',' order by p.position) from appdata.cm_placement p join appdata.cm_block b on b.id=p.blockid where p.casetypeid={lift}"), "Triage,Tell them")

    x = Screen(U["rita"], kind="page", site="requests", page="new"); kinds = find(x.ui, labelled("Kind of case"))["choiceLabels"]
    check("requesters can open the new type at once", "Buildings: Lift fault" in kinds, kinds)
    x.send("Kind of case", kinds.index("Buildings: Lift fault") + 1); x.send("Title", "Lift stuck"); x.send("Building", 3); code, r = x.send("Open case"); check("and do", code == 200 and r.get("done"), r)
    c3 = until(lambda: sql_one("select id from appdata.cm_case where title='Lift stuck'"))
    eq("numbered with its prefix", sql_one(f"select number from appdata.cm_case where id={c3}"), f"LIFT-{10000 + int(c3)}")
    check("following the new workflow", until(lambda: sql_one(f"select string_agg(name, ',' order by position) from appdata.cm_task where caseid={c3}") == "Check the details,Your request is done"), sql_one(f"select string_agg(name, ',' order by position) from appdata.cm_task where caseid={c3}"))

    section("Case Management: Changing a workflow changes only new cases")
    REP = sql_one("select id from appdata.cm_case_type where name='Repair'")
    v = Screen(U["maria"], kind="record", type=CTYPE, id=int(REP)); acts = actions(v); check("Edit on her own type", "Edit" in acts, acts)
    check("the type's summary previews the intake form and routing", all(s in v.text() for s in ("Fault", "North Hall", "CM North Team", "Photo of the repair")), v.text()[:500])
    f = Screen(U["maria"], kind="start", model=acts["Edit"]["target"], recordType=CTYPE, action=acts["Edit"]["uuid"], id=int(REP)); check("its edit form opens filled in", f.status == 200 and "Repair" in f.text(), f.r)
    rows = find(f.ui, lambda v: v.get("#t") == "gridLayout" and "Order" in json.dumps(v.get("headerCells")))["rows"]
    remove = find(rows[1], lambda v: v.get("#t") == "richTextItem" and v.get("text") == "Remove" if isinstance(v, dict) else False)
    code, r = f.event(remove["link"]["#id"] if "#id" in remove.get("link", {}) else remove["#id"]); check("remove the Fix it block", code == 200, r)
    code, r = f.send("Save"); check("saved", code == 200 and r.get("done"), r)
    eq("the workflow lost a block", sql_one(f"select string_agg(b.name, ',' order by p.position) from appdata.cm_placement p join appdata.cm_block b on b.id=p.blockid where p.casetypeid={REP}"), "Triage,Tell them")
    eq("the routing rule survives the edit", sql_one(f"select count(*) from appdata.cm_routing_rule where casetypeid={REP}"), "1")
    eq("the open repair keeps its tasks", sql_one(f"select count(*) from appdata.cm_task where caseid={c2}"), "5")

    section("Case Management: Roles")
    v = Screen(U["otto"], kind="record", type=CTYPE, id=int(REP)); check("another category's manager can't edit it", "Edit" not in actions(v), actions(v))
    sv = objs["processModel", "CM Save Case Type"]
    w = Screen(U["wendy"], kind="start", model=sv); check("a worker can't start changing a case type", w.status == 403, (w.status, w.r))
    check("nor open the control panel", Screen(U["wendy"], kind="page", site="case-setup", page="types").status in (403, 404))
    p, act = list_action("otto", "case-setup", "types", "New case type")
    f = Screen(U["otto"], kind="start", model=act["target"], recordType=CTYPE, action=act["uuid"])
    eq("otto's form offers only Technology", find(f.ui, labelled("Category"))["choiceLabels"], ["Technology"])
    code, r = U["otto"]("POST", "/suite/api/studio/objects/" + sv + "/start", {"inputs": {}}); check("Designer's API is closed to managers", code in (401, 403), (code, r))

    section("Case Management: A task that runs only after a given decision")
    t = task("wendy", f"Check the details (REP-{10000 + int(c2)})"); f = Screen(U["wendy"], kind="task", id=t["id"]); f.send("Done")
    t = task("wendy", f"Choose who fixes it (REP-{10000 + int(c2)})"); f = Screen(U["wendy"], kind="task", id=t["id"]); f.send("Decision", 2); f.send("Record decision")
    check("choosing a contractor brings the quote task", task("wendy", f"Get a contractor quote (REP-{10000 + int(c2)})"), sql_one(f"select string_agg(name||':'||status, ', ' order by position) from appdata.cm_task where caseid={c2}"))
    applies = lambda case, rule: Screen(adm, kind="preview", expression=f'rule!CM_applies(caseId: {case}, onlyWhen: "{rule}")').r.get("ui")
    eq("only when: a decision, = and <>", [applies(c2, "Choose who fixes it = A contractor"), applies(c2, "Choose who fixes it <> A contractor")], [True, False])
    eq("only when: the case's answers, ignoring case", [applies(cid, "building = north hall"), applies(cid, "Building <> North Hall"), applies(cid, "Building = South Hall")], [True, False, False])
    eq("only when: something the case doesn't have isn't equal", [applies(cid, "Colour = Red"), applies(cid, "Colour <> Red")], [False, True])
    eq("only when: and", [applies(cid, "Building = North Hall and Colour <> Red"), applies(cid, "Building = North Hall and Colour = Red")], [True, False])
    eq("only when: or", [applies(cid, "Colour = Red or Building = North Hall"), applies(cid, "Colour = Red or Building = South Hall")], [True, False])
    eq("only when: keywords in capitals, a part without = and an empty part", [applies(cid, "Colour = Red OR Building = North Hall"), applies(cid, "Building = North Hall and windows"), applies(cid, "Colour = Red or  or Colour = Blue")], [True, False, False])
    eq("only when: and binds tighter than or", applies(cid, "Colour = Red and Building = North Hall or Building <> South Hall"), True)
    ok_ = lambda t: Screen(adm, kind="preview", expression=f'rule!CM_conditionOk(onlyWhen: "{t}")').r.get("ui")
    eq("a condition without = or <> is refused", [ok_("Building = North Hall and Colour"), ok_("A = b or C <> d"), ok_("")], [False, True, True])
    section("Case Management: Task blocks from the control panel, and a task that opens a linked case")
    p, act = list_action("maria", "case-setup", "blocks", "New task block"); check("New task block", act, p.r)
    f = Screen(U["maria"], kind="start", model=act["target"], recordType=BLOCK, action=act["uuid"])
    f.send("Category", 1); f.send("Name", "Follow-up"); f.send(lambda v: v.get("label") == "Add a task" and "#id" in v)
    row = find(f.ui, lambda v: v.get("#t") == "gridLayout" and "Kind" in json.dumps(v.get("headerCells")))["rows"][0]["contents"]
    kinds_ = row[0]["choiceLabels"]; f.event(row[0]["#id"], kinds_.index("Open case") + 1)
    row = find(f.ui, lambda v: v.get("#t") == "gridLayout" and "Kind" in json.dumps(v.get("headerCells")))["rows"][0]["contents"]
    f.event(row[1]["#id"], "Book a room to inspect it"); types_ = row[3]["choiceLabels"]; f.event(row[3]["#id"], types_.index("Room booking") + 1)
    code, r = f.send("Save"); check("she saves a block with an Open case task", code == 200 and r.get("done"), r)
    fu = until(lambda: sql_one("select id from appdata.cm_block where name='Follow-up'"))
    eq("its task is saved", sql_one(f"select kind || ':' || name || ':' || childtypeid from appdata.cm_step where blockid={fu}"), f"Open case:Book a room to inspect it:{sql_one(chr(39).join(['select id from appdata.cm_case_type where name=', 'Room booking', '']))}")
    sql(f"insert into appdata.cm_placement(casetypeid, position, blockid) values ({lift}, 0, {fu})")
    x = Screen(U["rita"], kind="page", site="requests", page="new"); kinds = find(x.ui, labelled("Kind of case"))["choiceLabels"]
    x.send("Kind of case", kinds.index("Buildings: Lift fault") + 1); x.send("Title", "Lift noisy"); x.send("Building", 1); x.send("Open case")
    c4 = until(lambda: sql_one("select id from appdata.cm_case where title='Lift noisy'"))
    child = until(lambda: sql_one(f"select id from appdata.cm_case where parentid={c4}"), 20); check("the Open case task opens a linked case", child, sql_one(f"select string_agg(name||':'||status, ',') from appdata.cm_task where caseid={c4}"))
    eq("of the chosen type, for the same person", sql_one(f"select t.name || ' ' || c.requester from appdata.cm_case c join appdata.cm_case_type t on t.id=c.casetypeid where c.id={child or 0}"), "Room booking rita")
    check("and the parent moves on", until(lambda: sql_one(f"select status from appdata.cm_task where caseid={c4} and kind='Open case'") == "Done"))

    section("Case Management: Service levels")
    sql(f"update appdata.cm_task set dueon=current_date-2 where caseid={c4} and status='Open'; update appdata.cm_case set nextdue=current_date-2 where id={c4}")
    t = Screen(U["wendy"], kind="page", site="cases", page="team-cases"); check("an overdue case stands out in Team Cases", "Lift noisy" in t.text() and "NEGATIVE" in t.text(), t.text()[:400])
    v = Screen(U["wendy"], kind="record", type=CASE, id=int(c4)); check("and on the case", "(overdue)" in v.text() and "Overdue" in v.text(), v.text()[:300])
    o = Screen(U["wendy"], kind="page", site="cases", page="overview"); check("the overview counts her teams' overdue cases", o.status == 200 and "Overdue" in o.text() and "Open cases by kind" in o.text(), o.r)
    before = sql_one("select count(*) from pp_outbox where body like '%A case task is past its due date%'")
    check("nobody is emailed before the deadline", before == "0", before)
    sql("update pp_task set deadline=now()-interval '1 minute' where status in ('assigned','accepted')")
    sql("update pp_job set run_at=now() where kind='escalation'")
    check("past its deadline, the team is emailed", until(lambda: sql_one("select count(*) from pp_outbox where body like '%A case task is past its due date%'") != before, 90), sql_one("select string_agg(subject, ' / ') from pp_outbox"))
    check("the late notice says overdue", sql_one("select count(*) from pp_outbox where body like '%A case task is past its due date%' and subject like 'Overdue: %'") != "0")
    section("Case Management: changing the owner or priority")
    sql(f"update appdata.cm_case set owner='wendy' where id={c4}")
    acts_ = {x["title"]: x for x in (Screen(U["wendy"], kind="record", type=CASE, id=int(c4)).r.get("record") or {}).get("actions", [])}
    check("a teammate can change the owner or priority", "Change owner or priority" in acts_, list(acts_))
    check("a requester can't", "Change owner or priority" not in {x["title"] for x in (Screen(U["rita"], kind="record", type=CASE, id=int(c4)).r.get("record") or {}).get("actions", [])})
    ch = lambda: Screen(U["wendy"], kind="start", model=acts_["Change owner or priority"]["target"], recordType=CASE, action=acts_["Change owner or priority"]["uuid"], id=int(c4))
    f = ch()
    def candidates(q): return [x["id"] for x in U["wendy"]("POST", "/suite/api/event", dict(screen=f.r["screen"], revision=f.r.get("revision", 0), id=find(f.ui, labelled("Owner"))["#id"], suggest=q))[1]["suggestions"]]
    eq("picker omits another team's member", candidates("nate"), [])
    eq("picker suggests a teammate", candidates("wendy"), ["wendy"])
    code, r = f.send("Owner", [{"$obj": "user", "id": "nate"}]); check("someone from another team is refused", code != 200 and "isn't one of the choices" in str(r), r)
    eq("and the owner stays as it was", find(f.ui, labelled("Owner"))["value"]["id"], "wendy")
    f = ch(); f.send("Owner", []); f.send("Priority", 3); f.send("Why", "Out next week"); code, r = f.send("Save"); check("saved", code == 200 and r.get("done"), r)
    eq("back with the team, priority changed", sql_one(f"select coalesce(owner,'-') || ' ' || priority from appdata.cm_case where id={c4}"), "- High")
    check("the history says so", until(lambda: "Given back to the team. Priority High. Out next week" in (sql_one(f"select string_agg(what, '|') from appdata.cm_event where caseid={c4}") or "")))
    section("Case Management: linked cases on the case page")
    ch = sql_one(f"select number from appdata.cm_case where parentid={c4}")
    v = Screen(adm, kind="record", type=CASE, id=int(c4)); check("the parent lists the case opened from it", "Linked cases" in v.text() and ch in v.text(), v.text()[:300])
    check("but not to someone who can't see that case", ch not in Screen(U["wendy"], kind="record", type=CASE, id=int(c4)).text())
    check("the child names its parent", "(opened this one)" in Screen(adm, kind="record", type=CASE, id=int(child)).text())
    section("Case Management: cancelling")
    eq("internal reasons stay internal", sql_one(f"select internal from appdata.cm_event where caseid={c4} and what like 'Given back%'"), "t")
    acts_ = actions(Screen(U["wendy"], kind="record", type=CASE, id=int(c4)))
    claim = Screen(U["wendy"], kind="start", model=acts_["Claim"]["target"], recordType=CASE, action=acts_["Claim"]["uuid"], id=int(c4)); check("a claim form is open", claim.status == 200, claim.r)
    f = Screen(U["wendy"], kind="start", model=acts_["Cancel case"]["target"], recordType=CASE, action=acts_["Cancel case"]["uuid"], id=int(c4))
    f.send("Why", "Duplicate"); code, r = f.send("Cancel the case"); check("then the case is cancelled", code == 200 and r.get("done"), r)
    eq("its open tasks are cancelled", sql_one(f"select count(*) from appdata.cm_task where caseid={c4} and status in ('Pending','Open')"), "0")
    claim.send("Claim"); time.sleep(1)
    eq("the old claim form doesn't reopen it", sql_one(f"select status || ' ' || coalesce(owner,'-') from appdata.cm_case where id={c4}"), "Cancelled -")
    for t in ("CM Maintenance", "CM Workers"):
        eq(f"{t} works cases", Screen(adm, kind="preview", expression=f'rule!CM_isTeam(a!groupsByName("{t}"))').ui, t != "CM Workers")
    section("Case Management: going back to a block")
    sql("insert into appdata.cm_block(name, categoryid, description) values ('Inspect', 1, 'Check the work')")
    bid = sql_one("select id from appdata.cm_block where name='Inspect'")
    sql(f"insert into appdata.cm_step(blockid, position, kind, name, choices, onlywhen) values ({bid},1,'Confirm','Do the fix',null,null),({bid},2,'Decision','Did it pass','Passed|Failed',null),({bid},3,'Go back','Try again','Inspect','Did it pass = Failed')")
    sql("insert into appdata.cm_case_type(name, categoryid, prefix, defaultteam, businessdays, active, description) select 'Loop test', categoryid, 'LOOP', defaultteam, false, true, 'x' from appdata.cm_case_type where name='Repair'")
    lt = sql_one("select id from appdata.cm_case_type where name='Loop test'"); sql(f"insert into appdata.cm_placement(casetypeid, position, blockid) values ({lt},1,{bid})")
    x = Screen(U["rita"], kind="page", site="requests", page="new"); kinds = find(x.ui, labelled("Kind of case"))["choiceLabels"]
    x.send("Kind of case", kinds.index("Buildings: Loop test") + 1); x.send("Title", "Loop me"); x.send("Building", 1); code, r = x.send("Open case"); check("a loop case opens", code == 200 and r.get("done"), r)
    lc = until(lambda: sql_one("select id from appdata.cm_case where title='Loop me'"))
    for answer in (2, 1):
        t = task("wendy", "Do the fix"); check("the fix task", t)
        if t: Screen(U["wendy"], kind="task", id=t["id"]).send("Done")
        t = task("wendy", "Did it pass"); check("the check", t)
        if t: f = Screen(U["wendy"], kind="task", id=t["id"]); f.send("Decision", answer); f.send("Record decision")
    check("then it closes", until(lambda: sql_one(f"select status from appdata.cm_case where id={lc}") == "Closed"))
    eq("a failed check repeats the block once", sql_one(f"select string_agg(name || ':' || status || ':' || coalesce(outcome,''), ' | ' order by position) from appdata.cm_task where caseid={lc}"),
       "Do the fix:Done:Confirmed | Did it pass:Done:Failed | Try again:Done:Went back to Inspect | Do the fix:Done:Confirmed | Did it pass:Done:Passed | Try again:Skipped:Skipped: only when Did it pass = Failed")
    section("Case Management: going forward to a block")
    assert sql("insert into appdata.cm_block(name, categoryid) values ('Finish', 1)")
    finish = sql_one("select id from appdata.cm_block where name='Finish'")
    p, act = list_action("maria", "case-setup", "blocks", "New task block")
    f = Screen(U["maria"], kind="start", model=act["target"], recordType=BLOCK, action=act["uuid"])
    f.send("Category", 1); f.send("Name", "Fast track"); f.send("Add a task")
    def step_row(): return find(f.ui, lambda v: v.get("#t") == "gridLayout" and "Kind" in json.dumps(v.get("headerCells")))["rows"][0]["contents"]
    row = step_row()
    f.event(row[0]["#id"], row[0]["choiceLabels"].index("Go forward") + 1)
    row = step_row()
    f.event(row[1]["#id"], "Already inspected")
    f.event(row[3]["#id"], row[3]["choiceLabels"].index("Finish") + 1)
    f.event(row[5]["#id"], "Building = North Hall")
    code, r = f.send("Save"); check("a manager saves a conditional forward step", code == 200 and r.get("done"), r)
    fast = sql_one("select id from appdata.cm_block where name='Fast track'")
    edit = actions(Screen(U["maria"], kind="record", type=BLOCK, id=int(fast)))["Edit"]
    f = Screen(U["maria"], kind="start", model=edit["target"], recordType=BLOCK, action=edit["uuid"], id=int(fast))
    row = step_row()
    check("the forward picker excludes its own block", "Finish" in row[3]["choiceLabels"] and "Fast track" not in row[3]["choiceLabels"], row[3])
    f.event(row[0]["#id"], row[0]["choiceLabels"].index("Go back") + 1)
    check("Go back still allows repeating the current block", "Fast track" in step_row()[3]["choiceLabels"])
    fix = sql_one("select id from appdata.cm_block where name='Fix it'")
    assert sql(f"insert into appdata.cm_placement(casetypeid, position, blockid) values ({lt},0,{fast}),({lt},2,{fix}),({lt},3,{finish})")
    # Reusable blocks can name a missing, earlier or current block. None can skip the last confirmation.
    assert sql(f"""insert into appdata.cm_step(blockid, position, kind, name, choices) values
        ({finish},1,'Go forward','Missing','Absent'),({finish},2,'Go forward','Earlier','Inspect'),
        ({finish},3,'Go forward','Self','Finish'),({finish},4,'Confirm','Final check',null)""")
    def fast_case(title, building):
        x = Screen(U["rita"], kind="page", site="requests", page="new")
        x.send("Kind of case", find(x.ui, labelled("Kind of case"))["choiceLabels"].index("Buildings: Loop test") + 1)
        x.send("Title", title); x.send("Building", building); x.send("Open case")
        return until(lambda: sql_one(f"select id from appdata.cm_case where title='{title}'"))
    jumped = fast_case("Fast repair", 1)
    last = task("wendy", "Final check"); check("the destination runs", last)
    if last: Screen(U["wendy"], kind="task", id=last["id"]).send("Done")
    check("the case closes after the last task", until(lambda: sql_one(f"select status from appdata.cm_case where id={jumped}") == "Closed"))
    eq("both intervening blocks were skipped", sql_one(f"select count(*) from appdata.cm_task where caseid={jumped} and block in ('Inspect','Fix it') and status='Skipped' and outcome='Skipped: go forward to Finish' and completedat is not null"), "6")
    eq("each skip is internal history", sql_one(f"select count(*) from appdata.cm_event where caseid={jumped} and internal and what like '%: Skipped: go forward to Finish'"), "6")
    eq("invalid jumps fall through", sql_one(f"select string_agg(name, ',' order by position) from appdata.cm_task where caseid={jumped} and status='Done' and outcome like 'No jump:%'"), "Missing,Earlier,Self")
    normal = fast_case("Normal repair", 2)
    check("a false condition leaves the workflow in order", until(lambda: sql_one(f"select string_agg(status, ',' order by position) from appdata.cm_task where caseid={normal} and name in ('Already inspected','Do the fix')") == "Skipped,Open"))
    section("Case Management: the managers' dashboard")
    d = Screen(U["maria"], kind="page", site="case-setup", page="dashboard"); check("maria's dashboard opens", d.status == 200, d.r)
    check("it lists her case types with their numbers", "By case type" in d.text() and "Repair" in d.text() and "Average days to close" in d.text(), d.text()[:800])
    o = Screen(U["otto"], kind="page", site="case-setup", page="dashboard"); check("otto's shows only his", o.status == 200 and "Repair" not in o.text() and "Account access" in o.text(), o.text()[:800])
    check("a manager can read his category's cases, not others'", Screen(U["otto"], kind="record", type=CASE, id=int(cid)).status in (400, 403, 404))
    check("nor their notes", "Spoke to Rita" not in Screen(U["maria"], kind="record", type=CASE, id=int(cid)).text()); check("and can't add notes to them", "Add a note or document" not in actions(Screen(U["maria"], kind="record", type=CASE, id=int(cid))))
    check("workers can't open the dashboard", Screen(U["wendy"], kind="page", site="case-setup", page="dashboard").status in (403, 404))
    section("Case Management: rating a closed case")
    acts_of = lambda who, i: {x["title"]: x for x in (Screen(U[who], kind="record", type=CASE, id=int(i)).r.get("record") or {}).get("actions", [])}
    eq("the first case is closed", sql_one(f"select status from appdata.cm_case where id={cid}"), "Closed")
    ra = acts_of("rita", cid); check("its requester may rate it", "Rate this case" in ra, list(ra)); check("a worker may not", "Rate this case" not in acts_of("nate", cid))
    f = Screen(U["rita"], kind="start", model=ra["Rate this case"]["target"], recordType=CASE, action=ra["Rate this case"]["uuid"], id=int(cid))
    f.send("Rating", 4); f.send("Anything to add", "Quick fix"); code, r = f.send("Send"); check("rated", code == 200 and r.get("done"), r)
    eq("kept on the case", sql_one(f"select rating || ' ' || feedback from appdata.cm_case where id={cid}"), "4 Quick fix")
    check("only once", "Rate this case" not in acts_of("rita", cid))
    ov = Screen(U["nate"], kind="page", site="cases", page="overview").text()
    check("the overview shows it", "4.0 of 5 (1)" in ov, ov[:600]); check("and days to close by kind", "Average days to close" in ov and "Repair" in ov, ov[-800:])
    section("Case Management: a whole block only when")
    rep = sql_one("select id from appdata.cm_case_type where name='Repair'"); fix = sql_one("select id from appdata.cm_block where name='Fix it'")
    sql(f"insert into appdata.cm_placement(casetypeid, position, blockid, onlywhen) values ({rep}, 0, {fix}, 'Building <> North Hall')")
    x = Screen(U["rita"], kind="page", site="requests", page="new"); kinds = find(x.ui, labelled("Kind of case"))["choiceLabels"]
    x.send("Kind of case", kinds.index("Buildings: Repair") + 1); x.send("Title", "Loose tile"); x.send("Building", 1); x.send("Fault", "Tile"); x.send("Open case")
    c5 = until(lambda: sql_one("select id from appdata.cm_case where title='Loose tile'"))
    t = until(lambda: next((t for t in U["nate"]("GET", "/suite/api/tasks")[1] if t["name"] == f"Check the details (REP-{10000 + int(c5)})"), None), 20); Screen(U["nate"], kind="task", id=t["id"]).send("Done")
    check("a block whose condition fails is skipped", until(lambda: sql_one(f"select string_agg(status, ',' order by position) from appdata.cm_task where caseid={c5} and block='Fix it'") == "Skipped,Skipped,Skipped"), sql_one(f"select string_agg(block||':'||name||':'||status, ', ' order by position) from appdata.cm_task where caseid={c5}"))
    sql(f"delete from appdata.cm_placement where casetypeid={rep} and position=0")
    section("Case Management: cases from email")
    a.cli("user", "add", "ada", "--first-name", "Ada", "--last-name", "Test", "--email", "ada@example.org", "--group", "CM Requesters", "--password-stdin", stdin=PW + "\n")
    a.cli("user", "add", "casemail", "--first-name", "Case", "--last-name", "Mail", "--group", "CM Email Intake", "--password-stdin", stdin=PW + "\n")
    mcfg = dict(host="127.0.0.1", port=port(), username="testuser", password="testpass", tls=False, enabled=True, model=objs["processModel", "CM Case From Email"], runAs="casemail", authservId="mx.example.org")
    with inbox(ENGINE, mcfg["port"]) as send_mail:
        passed_mail = "mx.example.org; spf=pass smtp.mailfrom=example.org; dkim=pass; dmarc=pass header.from=example.org"
        send_mail("[ROOM] Projector for Friday", [("plan.txt", b"layout")], [passed_mail])
        send_mail("Door sticks")
        send_mail("Failed check", results=[passed_mail.replace("dmarc=pass", "dmarc=fail"), passed_mail])
        send_mail("Other gateway", results=[passed_mail.replace("mx.", "other.")])
        c, out = adm("POST", "/suite/api/admin/mailboxes", mcfg); check("a mailbox opens cases", c == 200, out)
        got = lambda t: sql_one(f"select t.name || ' ' || c.requester || ' ' || c.openedby from appdata.cm_case c join appdata.cm_case_type t on t.id=c.casetypeid where c.title='{t}'")
        eq("[ROOM] in the subject picks the type; the sender's address finds the requester", until(lambda: got("Projector for Friday"), 90), "Room booking ada casemail")
        for title in ("Door sticks", "Failed check", "Other gateway"):
            eq("mailbox retains unverified case: " + title, until(lambda: got(title), 60), "Repair casemail casemail")
        results = json.loads(sql_one("select pvs->'authenticationResults' from pp_process where name='Email: Failed check'"))
        eq("pass flags reach the process independently", results, dict(spf=True, dkim=True, dmarc=False, fromAuthenticated=False))
        pc = sql_one("select id from appdata.cm_case where title='Projector for Friday'")
        notes = sql_one(f"select string_agg(coalesce(text, '') || ':' || (document is not null)::text, '|' order by id) from appdata.cm_note where caseid={pc}")
        check("the email and its attachment are notes", notes.startswith("From ada@example.org\n\nFirst line\nRésumé") and notes.endswith("|plan:true"), notes)
        check("the requester sees it in My Requests", "Projector for Friday" in Screen(Client(a, "ada", PW), kind="page", site="requests", page="mine").text())
        adm("DELETE", "/suite/api/admin/mailboxes/" + out["id"])
    section("Case Management: public requests")
    a.cli("user", "add", "casepublic", "--first-name", "Public", "--last-name", "Requests", "--group", "CM Public Requests", "--password-stdin", stdin=PW + "\n")
    po = objs["portal", "CM Public Requests"]; o = adm("GET", S + "objects/" + po)[1]
    c, r = adm("PUT", S + "objects/" + po, {"version": o["version"], "portal": {"serviceAccount": "casepublic", "published": True, "uploads": True}}); check("an administrator publishes the request portal", c == 200, r)
    PQ, visitor = "/suite/portal-api/case-requests", Client(a)
    c, scr = visitor("POST", PQ + "/screen", {"page": "ask"}); assert c == 200, scr
    eq("only public, open case types are offered", find(scr["ui"], labelled("What do you need?"))["choiceLabels"], ["Repair"])
    rev, ui = [scr["revision"]], [scr["ui"]]
    def fill(label, value):
        c, out = visitor("POST", PQ + "/event", {"screen": scr["screen"], "revision": rev[0], "id": find(ui[0], labelled(label))["#id"], "value": value})
        assert c == 200, (label, out); rev[0] = out.get("revision", rev[0]); ui[0] = out.get("ui", ui[0]); return out
    fill("Your name", "Pat Visitor"); fill("Your email", "not an address")
    check("a bad email address keeps the button off", find(fill("Subject", "Window by the north door")["ui"], labelled("Send request")).get("disabled") is True)
    fill("Your email", "pat@example.org"); fill("What do you need?", 1); fill("Details", "Ground floor, by the door")
    check("the type's questions follow", find(ui[0], labelled("Building")) is not None and find(ui[0], labelled("Fault")) is not None)
    held = fill("Send request", None)
    check("a required question must be answered first", "received your request" not in json.dumps(held), held)
    fill("Building", 2); fill("Fault", "Cracked pane")
    done = fill("Send request", None)
    check("the visitor is thanked", "received your request" in json.dumps(done["ui"]), done)
    got = until(lambda: sql_one("select c.requester || ' ' || c.openedby || ' ' || t.name from appdata.cm_case c join appdata.cm_case_type t on t.id=c.casetypeid where c.title='Window by the north door'"))
    eq("a case opens under the portal's account", got, "casepublic casepublic Repair")
    pc = sql_one("select id from appdata.cm_case where title='Window by the north door'")
    eq("the answers are kept", sql_one(f"select string_agg(v.value, '|' order by f.position) from appdata.cm_value v join appdata.cm_field f on f.id=v.fieldid where v.caseid={pc} and v.value <> ''"), "South Hall|Cracked pane")
    check("the visitor's name and address are on the case", "Pat Visitor <pat@example.org>" in (sql_one(f"select string_agg(coalesce(text, ''), '|') from appdata.cm_note where caseid={pc}") or ""))
    room = sql_one("select id from appdata.cm_case_type where name='Room booking'")
    sneak = {"name": '"X"', "email": '"x@example.org"', "typeId": room, "title": '"Sneaked in"', "details": '""'}
    c, r = adm("POST", f"{S}objects/{objs['processModel', 'CM Case From Portal']}/start", {"inputs": {k: {"expr": v, "type": "Any Type"} for k, v in sneak.items()}}); assert c == 200, r
    until(lambda: sql_one("select count(*) from pp_process p join pp_object o on o.uuid=p.model where o.name='CM Case From Portal' and p.status='completed'") == "2")
    eq("the intake model refuses a type that isn't offered", sql_one("select count(*) from appdata.cm_case where title='Sneaked in'"), "0")
    section("Case Management: public attachments")
    c, scr = visitor("POST", PQ + "/screen", {"page": "ask"}); assert c == 200, scr
    rev, ui = [scr["revision"]], [scr["ui"]]
    eq("the public form takes up to five files", find(ui[0], labelled("Attachments"))["maxSelections"], 5)
    fill("Your name", "Pat"); fill("Your email", "pat@example.org"); fill("What do you need?", 1)
    fill("Subject", "Broken lock"); fill("Building", 2); fill("Fault", "Stuck")
    files = []
    for i in range(6):
        c, out = visitor("POST", PQ + "/upload", f'--up\r\nContent-Disposition: form-data; name="file"; filename="lock{i}.pdf"\r\n\r\n%PDF-1.7\r\n--up--\r\n'.encode(),
                         content_type="multipart/form-data; boundary=up", x_portal_screen=scr["screen"])
        if i == 5:
            check("a sixth upload is refused", c in (400, 429) and "five files" in str(out), out)
        else:
            assert c == 200, out
            files.append(out[0]["id"])
    fill("Attachments", files)
    done = fill("Send request", None)
    check("only a thank you, no document links", "received your request" in str(done) and not any(d in str(done) for d in files), done)
    pc = until(lambda: sql_one("select id from appdata.cm_case where title='Broken lock'"))
    eq("each file is a case note", sql_one(f"select string_agg(text, ',' order by text) from appdata.cm_note where caseid={pc} and document is not null"), "lock0,lock1,lock2,lock3,lock4")
    folder = sql_one(f"select folder from pp_document where id='{files[0]}'")
    check("all five moved to a private case folder", folder.startswith("f-") and sql_one(f"select count(*) from pp_document where folder='{folder}'") == "5", folder)
    check("the team sees the attachments", "lock4" in Screen(U["wendy"], kind="record", type=CASE, id=int(pc)).text())
    path = "/suite/api/documents/" + files[0]
    eq("the team can download the file", U["wendy"].raw("GET", path)[1], b"%PDF-1.7")
    check("the visitor cannot download it", visitor("GET", path)[0] in (401, 403, 404))
    # Even a direct process start with a mix of valid and unrelated IDs must leave other files alone.
    fresh = adm.upload("hinge.pdf", b"%PDF-1.7")
    uploads = objs["folder", "CM Public Uploads"]
    assert sql(f"update pp_document set folder='{uploads}' where id='{fresh}'")
    mixed = dict(sneak, typeId=rep, title='"Broken hinge"', documents=f'{{todocument("{files[0]}"), todocument("{fresh}")}}')
    c, r = adm("POST", f"{S}objects/{objs['processModel', 'CM Case From Portal']}/start", {"inputs": {k: {"expr": v, "type": "Any Type"} for k, v in mixed.items()}}); assert c == 200, r
    eq("only the file from Public Uploads is attached", until(lambda: sql_one("select string_agg(n.text, ',') from appdata.cm_note n join appdata.cm_case c on c.id=n.caseid where c.title='Broken hinge' and n.document is not null")), "hinge")
    eq("the first case keeps its file", sql_one(f"select folder from pp_document where id='{files[0]}'"), folder)
    check("each request gets its own folder", sql_one(f"select folder from pp_document where id='{fresh}'") not in ("", uploads, folder))
    eq("cases from email and the public form wait at their first task", sql_one("select count(*) from appdata.cm_case c where c.openedby in ('casemail','casepublic') and c.status<>'Closed' and not exists (select 1 from appdata.cm_task t where t.caseid=c.id and t.status='Open')"), "0")
    eq("no case process stopped on an error", sql_one("select coalesce(string_agg(o.name||' '||p.id||' '||p.status||' '||right(p.state->>'log',400),' ; '),'') from pp_process p join pp_object o on o.uuid=p.model where o.name like 'CM %' and p.status not in ('completed', 'active')"), "")

    section("Building Compliance, the advanced example")
    r = a.cli("deploy", "import", ROOT / "examples/building-compliance.zip", "--name", "Building Compliance", "--url", a.url, "--key", dk)
    check("it imports", r.returncode == 0 and "FAILED" not in r.stdout, r.stdout + r.stderr)
    team = [("carla", "BC Compliance Officers"), ("ivan", "BC Inspectors"), ("sam", "BC Site Managers"), ("mia", "BC Site Managers"), ("erin", "BC Structural Engineers"), ("fred", "BC Fire Safety")]
    for n, g in team: a.cli("user", "add", n, "--first-name", n.title(), "--last-name", "Test", "--email", f"{n}@example.com", "--group", g, "--password-stdin", stdin="a long password 9\n")
    check("its sample data loads", sql((ROOT / "examples/building-compliance.sql").read_text()))
    bc = {n: Client(a, n, "a long password 9") for n, _ in team}
    task_ = lambda who, name: until(lambda: next((x for x in bc[who]("GET", "/suite/api/tasks")[1] if x["name"] == name), None), 30)
    for page in ("dashboard", "buildings", "inspections", "findings", "schedule"):
        x = Screen(bc["carla"], kind="page", site="compliance", page=page); check(f"its {page} page opens", x.status == 200, x.r)
    check("groups inside groups reach the site, whatever order they were imported in", Screen(bc["erin"], kind="page", site="compliance", page="dashboard").status == 200)
    seen = lambda who: find(Screen(bc[who], kind="page", site="compliance", page="buildings").ui, lambda v: "totalCount" in v)["totalCount"]
    eq("a site manager sees only their buildings, a compliance officer sees all", (seen("sam"), seen("mia"), seen("carla")), (3, 3, 6))
    check("the risk tier comes from the decision table", until(lambda: sql_one("select string_agg(cf_risktier, ',' order by id) from appdata.bc_site") == "High,High,Moderate,High,Moderate,Low", 20), sql_one("select string_agg(cf_risktier, ',' order by id) from appdata.bc_site"))
    x = Screen(bc["carla"], kind="page", site="compliance", page="schedule")
    x.send("Building", find(x.ui, labelled("Building"))["choiceLabels"].index("St Agnes Clinic") + 1)
    gear = find(x.ui, labelled("Equipment"))["choiceLabels"]; check("equipment follows from the building at once", "Boiler (Plant room)" in gear, gear)
    # The demo accounts use GMT even when the test runner is still on yesterday.
    x.send("Equipment", gear.index("Boiler (Plant room)") + 1); x.send("Requirement", 1); x.send("Date", time.strftime("%Y-%m-%d", time.gmtime())); x.send("Inspector", [{"$obj": "user", "id": "ivan"}])
    c, r = x.send("Schedule"); check("an inspection is scheduled", c == 200 and r.get("done"), r)
    t_ = task_("ivan", "Carry out the inspection"); check("the inspector gets it", t_)
    x = Screen(bc["ivan"], kind="task", id=t_["id"])
    radios = [q for q in re.findall(r'"#id": "([^"]+)"', json.dumps(x.ui)) if find(x.ui, lambda v, q=q: v.get("#id") == q and v.get("#t") == "radioButtonField")]
    eq("one question per checklist item", len(radios), 4)
    for i, q in enumerate(radios): x.event(q, 2 if i == 0 else 1)
    x.send("Add a finding")
    row_ = find(x.ui, lambda v: v.get("#t") == "gridLayout")["rows"][0]["contents"]
    x.event(row_[0]["#id"], "Carbon monoxide by the boiler"); x.event(row_[1]["#id"], 4)
    c, r = x.send("Submit inspection"); check("the inspection is submitted with a critical finding", c == 200 and r.get("done"), r)
    st_, fs_ = task_("erin", "Structural review"), task_("fred", "Fire safety review"); check("both reviews start at once", st_ and fs_)
    x = Screen(bc["erin"], kind="task", id=st_["id"]); x.send("Recommendation", 1); x.send("Send recommendation")
    x = Screen(bc["fred"], kind="task", id=fs_["id"]); x.send("Recommendation", 2); x.send("Reasons", "No CO detection"); c, r = x.send("Send recommendation"); check("and both are sent", c == 200 and r.get("done"), r)
    check("the building is restricted", until(lambda: sql_one("select status from appdata.bc_site where id=2") == "Restricted", 20), sql_one("select status from appdata.bc_site where id=2"))
    p_ = task_("sam", "Plan the corrective action"); check("the site manager gets the corrective action", p_)
    x = Screen(bc["sam"], kind="task", id=p_["id"]); x.send("What will be done", "New flue and detectors"); x.send("Done by", time.strftime("%Y-%m-%d", time.gmtime())); x.send("Send for verification")
    v_ = task_("carla", "Verify the fix"); x = Screen(bc["carla"], kind="task", id=v_["id"]); c, r = x.send("Send it back"); check("sending a fix back needs a note", c == 200 and r.get("problems"), r)
    x.send("Note", "Photos please"); x.send("Send it back"); p_ = task_("sam", "Plan the corrective action"); check("so it goes back to the site manager", p_)
    x = Screen(bc["sam"], kind="task", id=p_["id"]); x.send("What will be done", "Photos attached"); x.send("Done by", time.strftime("%Y-%m-%d", time.gmtime())); x.send("Send for verification")
    v_ = task_("carla", "Verify the fix"); x = Screen(bc["carla"], kind="task", id=v_["id"]); x.send("Accept the fix")
    check("and once accepted the finding is closed", until(lambda: sql_one("select status from appdata.bc_finding where description like 'Carbon monoxide by%'") == "Closed", 20), sql_one("select status from appdata.bc_finding order by id desc limit 1"))
    eq("no process stopped on an error", sql_one("select count(*) from pp_process p join pp_object o on o.uuid=p.model where o.name like 'BC %' and p.status not in ('completed', 'active')"), "0")

    section("Admin settings")
    settings = "/suite/api/admin/settings"
    def setting(key, node=a):
        return next(x for x in adm("GET", settings, node=node)[1] if x["name"] == key)
    def change(key, value):
        return adm("PUT", settings + "/" + key, {"value":value})[0]
    eq("only admins can change settings", dee("PUT", settings + "/tasks.email", {"value":"true"})[0], 403)
    for k, bad in [("secret.key","bad"), ("integrations.allow-local","true"), ("foo","1"), ("tasks.email","yes"), ("cleanup.screen-hours","0"), ("node.forget-hours","100001")]:
        eq("reject setting or value for " + k, change(k, bad), 400)
    eq("secret values remain masked", setting("secret.key")["value"], "set")
    eq("save screen lifetime", change("cleanup.screen-hours","3"), 200)
    eq("change the environment task email default", change("tasks.email","true"), 200)
    eq("an explicit property still wins", (setting("tasks.email", b)["value"],setting("tasks.email", b)["source"]), ("false","custom.properties"))
    eq("heartbeat carries only editable names and origins", json.loads(sql_one("select overrides from pp_node where name='node-b'")), {"tasks.email":"file", "node.forget-hours":"env"})
    eq("another node sees the file override", setting("tasks.email")["overrides"], [{"node":"node-b", "source":"file"}])
    eq("another node sees the environment override", setting("node.forget-hours")["overrides"], [{"node":"node-b", "source":"env"}])
    assert sql("insert into pp_node(name,address,roles,version,started_at,seen_at,overrides) select 'silent',address,roles,version,started_at,now(),overrides from pp_node where name='node-b'")
    try:
        eq("both live nodes are listed", [x["node"] for x in setting("tasks.email")["overrides"]], ["node-b", "silent"])
        assert sql("update pp_node set seen_at=now()-interval '31 seconds' where name='silent'")
        eq("an expired heartbeat removes the warning", setting("tasks.email")["overrides"], [{"node":"node-b", "source":"file"}])
    finally:
        assert sql("delete from pp_node where name='silent'")
    eq("environment overrides the stored value in the CLI", "cleanup.screen-hours = 5 " in a.cli("settings", PAPILLON_CLEANUP_SCREEN_HOURS="5").stdout, True)
    eq("CLI reads the database too", "cleanup.screen-hours = 3 " in a.cli("settings").stdout, True)
    eq("other node sees the screen lifetime", setting("cleanup.screen-hours", b)["value"], "3")
    def lifetime(node):
        c, screen = adm("POST", "/suite/api/screen", {"kind":"preview", "expression":"1"}, node=node)
        assert c == 200, screen
        return sql_one(f"select round(extract(epoch from expires-now())/60) from pp_ui where id='{screen['screen']}'")
    eq("new screens last three hours", lifetime(b), "180")

    section("Sign-in notice")
    anon_b = Client(b)
    eq("no notice by default", "notice" in anon_b("GET", "/suite/api/login/options")[1], False)
    eq("a designer can't set the notice", dee("PUT", settings + "/login.notice", {"value": "x"})[0], 403)
    eq("an administrator sets a notice", change("login.notice", "You are accessing a test system.\n\nUse means consent to monitoring."), 200)
    eq("a heading longer than 100 characters is refused", change("login.notice-title", "x" * 101), 400)
    eq("and a heading", change("login.notice-title", "Test system notice"), 200)
    eq("another node shows it at once", anon_b("GET", "/suite/api/login/options")[1]["notice"], {"title": "Test system notice", "text": "You are accessing a test system.\n\nUse means consent to monitoring.", "button": "I agree"})
    c, b_, _ = anon_b.raw("POST", "/suite/api/login", {"username": "ben", "password": passwords["ben"]})
    eq("signing in without accepting it is refused", (c, "Accept the notice" in b_.decode()), (403, True))
    c, _, _ = anon_b.raw("POST", "/suite/api/login", {"username": "ben", "password": passwords["ben"], "accepted": True})
    eq("signing in after accepting it works", c, 200)
    eq("an administrator removes the notice", adm("DELETE", settings + "/login.notice")[0], 200)
    adm("DELETE", settings + "/login.notice-title")
    eq("then sign-in needs no acceptance", Client(b, "ben", passwords["ben"]).status, 200)

    section("Metrics allow list")
    eq("anyone can read /metrics by default", anon_b.raw("GET", "/metrics")[0], 200)
    section("Turning an account back on")
    sql("update pp_user set active=false, last_sign_in=now()-interval '400 days', expires_on='2000-01-01' where username='ben'")
    sql("update pp_user set active=true where username='ben'")
    eq("counts as activity, so clean-up doesn't turn it off again", sql_one("select last_sign_in > now()-interval '1 minute' from pp_user where username='ben'"), "t")
    eq("and lifts a passed expiry date", sql_one("select expires_on is null from pp_user where username='ben'"), "t")
    eq("ben still signs in", Client(b, "ben", passwords["ben"]).status, 200)

    section("Product names")
    source = (ROOT / "web/terms.js").read_text()
    names, _ = json.JSONDecoder().raw_decode(source.split("const names = ", 1)[1])
    designer = names["designer"]
    def boot(): return anon_b("GET", "/suite/api/boot")[1]
    eq("public boot defaults", boot(), {"terminology": "papillon", "marking": None})
    eq("a designer cannot change names", dee("PUT", settings + "/ui.terminology", {"value": "industry"})[0], 403)
    eq("reject unknown terminology", change("ui.terminology", "custom"), 400)
    eq("an administrator chooses industry terms", change("ui.terminology", "industry"), 200)
    eq("other node changes without restart", boot()["terminology"], "industry")
    def refused():
        return U["otto"]("GET", "/suite/api/studio/objects", node=b)
    code, message = refused()
    check("access denied with industry name", code == 403 and "Papillon " + designer["industry"] in str(message), message)
    eq("restore terminology", adm("DELETE", settings + "/ui.terminology")[0], 200)
    eq("other node restores default", boot()["terminology"], "papillon")
    code, message = refused()
    check("access denied with default name", code == 403 and "Papillon " + designer["papillon"] in str(message), message)

    section("System marking")
    eq("no marking by default", anon_b("GET", "/suite/api/marking")[1], None)
    eq("a designer can't set it", dee("PUT", settings + "/marking.text", {"value": "CUI"})[0], 403)
    eq("a marking must be one line", change("marking.text", "CUI\nmore"), 400)
    eq("a colour must be #rrggbb", change("marking.background", "red;position:fixed"), 400)
    eq("an administrator sets a marking", change("marking.text", "CUI"), 200)
    eq("everyone, signed in or not, gets it from any node", anon_b("GET", "/suite/api/marking")[1], {"text": "CUI", "background": "#502b85", "color": "#ffffff"})
    eq("boot includes the same marking", boot()["marking"], anon_b("GET", "/suite/api/marking")[1])
    eq("and a colour", change("marking.background", "#007a33"), 200)
    eq("the colour changes", anon_b("GET", "/suite/api/marking")[1]["background"], "#007a33")
    for k in ["marking.text", "marking.background"]: adm("DELETE", settings + "/" + k)
    eq("removing it removes the bars", anon_b("GET", "/suite/api/marking")[1], None)

    section("Automatic clean-up")
    def retention_example(action,days,age):
        code, made = adm("POST",S+"objects",dict(kind="processModel",app=app,name=f"EQ Retain {days}"))
        assert code == 200, made
        path = S+"objects/"+made["uuid"]
        original = adm("GET",path)[1]
        model = original["model"]
        model["pvs"] = [dict(name="total",type="Integer",value=37)]
        model["nodes"] = [step(0,"core.0","Start",[1]),step(1,"core.1","Done",[])]
        model["cleanup"] = dict(action=action,days=0)
        eq("zero-day override refused",adm("PUT",path,dict(version=original["version"],model=model))[0],400)
        model["cleanup"]["days"] = days
        code, saved = adm("PUT",path,dict(version=original["version"],model=model))
        assert code == 200, saved
        eq("published retention round trip",adm("GET",path,node=b)[1]["model"]["cleanup"],model["cleanup"])
        pid = adm("POST",path+"/start",{"inputs":{}})[1]["id"]
        assert sql(f"update pp_process set ended_at=now()-interval '{age} days' where id={pid}")
        return pid
    archived = retention_example("archive",2,3)
    removed = retention_example("delete",3,4)
    kept = retention_example("archive",30,9)
    verify_assignments = assignment_history(adm,sql,sql_one,archived)
    expected_history = adm("GET",S+f"process/{archived}")[1]["state"]["log"]
    assert expected_history
    history_sql = f"select jsonb_agg(events order by seq) from pp_process_steps where process={archived}"
    batches = sql_one(history_sql)
    assert batches
    # Simulate unavailable archive storage. The live rows and all other
    # effects of this cleanup batch must survive rejection of the insert.
    assert sql("""create sequence archive_attempt; create function reject_archive() returns trigger language plpgsql as $$
        begin perform nextval('archive_attempt'); raise exception 'archive storage offline'; end $$;
        create trigger no_archive before insert on pp_process_archive for each row execute function reject_archive()""")
    assert b.cli("restart").returncode == 0
    assert until(lambda: sql_one("select is_called from archive_attempt")=="t")
    eq("failed archive leaves live data",sql_one(f"select count(*) from pp_process where id in ({archived},{removed})"),"2")
    eq("failed archive preserves all step batches",sql_one(history_sql),batches)
    assert sql("drop trigger no_archive on pp_process_archive; drop function reject_archive(); drop sequence archive_attempt")
    assert sql("update pp_api_key set expires=now()-interval '91 days' where name='short'; update pp_api_key set expires=now()-interval '89 days' where name='dated'")
    assert sql("""insert into pp_process(model,model_version,name,status,pvs,state,initiator,ended_at)
        select 'cleanup-test',v,'Test',s,'{}','{}','admin',now()-d*interval '1 day'
        from (values (1,'active',null),(2,'paused',null),(3,'completed',8),(4,'cancelled',8),(5,'completed',6)) t(v,s,d);
        insert into pp_object_version(uuid,version,name,xml,by,at)
        select 'cleanup-test',v,'Test','','admin',now()-d*interval '1 day'
        from (values (1,20),(2,20),(3,20),(4,10)) t(v,d);
        insert into pp_ui values ('cleanup-test','admin','{}','{}',now()-interval '1 second')""")
    models = "select string_agg(model_version::text,',' order by model_version) from pp_process where model='cleanup-test'"
    versions = "select string_agg(version::text,',' order by version) from pp_object_version where uuid='cleanup-test'"
    legacy_table = "pp_events_" + hashlib.sha256(rt.encode()).hexdigest()[:40]
    # An older database has an older schema fingerprint, so startup applies schema.sql again
    assert sql(f"alter table {legacy_table} drop column changes; delete from pp_setting where key='schema-sql'")
    assert a.cli("restart").returncode == 0
    eq("stored screen lifetime survives a restart", lifetime(a), "180")
    eq("remove database setting", adm("DELETE", settings + "/cleanup.screen-hours")[0], 200)
    eq("original default applies to new screens", lifetime(a), "720")
    eq("reset task email default", adm("DELETE", settings + "/tasks.email")[0], 200)
    eq("upgrade keeps historical operations without invented changes", [(x["operation"], x["changes"]) for x in history()], [("Updated", []), ("Created", [])])
    check("expired screens are removed", until(lambda: sql_one("select count(*) from pp_ui where id='cleanup-test'") == "0"))
    eq("cleanup keeps permanent and recently expired keys", sql_one("select string_agg(distinct name, ',' order by name) from pp_api_key where name in ('short','dated','e2e')"), "dated,e2e")
    check("archiving clears detailed history",until(lambda: sql_one(f"select count(*) from pp_process_steps where process={archived}")=="0"))
    eq("archiving removes the live instance",adm("GET",S+f"process/{archived}")[0],404)
    eq("deleted process leaves no archive",adm("GET",S+f"archive/{removed}")[0],404)
    eq("per-model deletion works with global cleanup off",adm("GET",S+f"process/{removed}")[0],404)
    summaries = adm("GET",S+"monitor?app="+app,node=b)[1]["archives"]
    eq("Monitor lists the archived run",[x["id"] for x in summaries],[archived])
    summary = adm("GET",S+f"archive/{archived}",node=b)[1]
    verify_assignments(True)
    check("summary omits individual assignments",'"ana"' not in json.dumps(summary))
    eq("archive preserves numeric visit timings",[v[0] for v in summary["visits"]],[0,1])
    eq("summary has final variables and history",(summary["variables"],summary["history"]),({"total":37},expected_history))
    eq("unrelated designer cannot open summary",dee("GET",S+f"archive/{archived}")[0],404)
    eq("designer cannot delete summaries",dee("DELETE",S+f"archive/{archived}")[0],403)
    assert sql(f"""insert into pp_process_archive(id,model,model_version,initiator,ended_at,summary,archived_at)
        select -id,model,model_version,initiator,ended_at,summary,now()-interval '366 days'
        from pp_process_archive where id={archived}""")
    eq("process history stays by default", sql_one(models), "1,2,3,4,5")
    eq("object history stays by default", sql_one(versions), "1,2,3,4")
    assert b.cli("configure", "--unattended", "--set", "cleanup.process-days=7", "--set", "cleanup.version-days=14", "--set", "cleanup.screen-hours=2").returncode == 0
    assert b.cli("restart").returncode == 0
    check("only old finished processes go", until(lambda: sql_one(models) == "1,2,5"), sql_one(models))
    eq("longer override wins over cluster default",adm("GET",S+f"process/{kept}")[0],200)
    eq("subsequent cleanup retains summary",adm("GET",S+f"archive/{archived}")[1],summary)
    expired = -archived
    eq("default expires old summary",sql_one(f"select count(*) from pp_process_archive where id={expired}"),"0")
    eq("admin removes one summary",adm("DELETE",S+f"archive/{archived}")[0],200)
    eq("archive deletion removes assignments",sql_one(f"select count(*) from pp_archive_assignment where process={archived}"),"0")
    eq("deletion persists across nodes",adm("GET",S+f"archive/{archived}",node=b)[0],404)
    eq("cannot delete twice",adm("DELETE",S+f"archive/{archived}")[0],404)
    eq("both deletions audited once",sql_one(f"select string_agg(username,',' order by username) from pp_audit where action='archive-delete' and target in ('{archived}','{expired}')"),"admin,system")
    check("active, paused and recent versions survive", until(lambda: sql_one(versions) == "1,2,4"), sql_one(versions))
    c, screen = dev("POST", "/suite/api/screen", {"kind":"preview", "expression":"1"}, node=b)
    assert c == 200, screen
    eq("a new screen lasts two hours", sql_one(f"select round(extract(epoch from expires-now())/60) from pp_ui where id='{screen['screen']}'"), "120")

    section("Common Ground: reviewer controls AI suggestions")
    r = a.cli("deploy", "import", ROOT / "examples/common-ground.zip", "--name", "Grants", "--url", a.url, "--key", dk)
    check("Common Ground imports", r.returncode == 0 and "FAILED" not in r.stdout, r.stdout + r.stderr)
    for n, group in [("jo","GF Neighbors"),("lou","GF Finance"),("val","GF Trustees")]:
        a.cli("user", "add", n, "--group", group, "--password-stdin", stdin=PW + "\n")
        U[n] = Client(a, n, PW)
    selection = next(o["uuid"] for o in dev("GET", S + "objects")[1] if o["name"] == "GF Selection")
    paper = Screen(U["val"], kind="start", model=selection)
    for field, value in [("Project name","Library garden"), ("Organization","Readers"), ("Who benefits and how?","Story hour outside"),
                         ("Materials (USD)",600), ("Labor (USD)",200),
                         ("Supporting document",[U["val"].upload("plan.txt", b"Six raised beds")]),
                         ("Estimate",[U["val"].upload("estimate.txt", b"Two benches")])]:
        code, result = paper.send(field, value)
        check("paper intake " + field, code == 200, result)
    code, result = paper.send("Enter proposal")
    check("staff submits with two files", code == 200 and result.get("done"), result)
    for who, title in [("jo","Community impact"), ("lou","Value for money")]:
        count = len(AI_SEEN)
        panel = Screen(U[who], kind="task", id=task(who,title)["id"])
        eq("opening a review never calls AI", len(AI_SEEN), count)
        code, result = panel.send("Draft summary and risks", node=b)
        check("draft is a suggestion", code == 200 and "Plain answer to:" in panel.text(), result)
        sent = str(AI_SEEN[-1]["messages"][-1])
        check("both documents and proposal sent", all(x in sent for x in ["Six raised beds","Two benches","Story hour outside",title]), sent)
        check("manual notes remain blank", not find(panel.ui,labelled("Reviewer notes")).get("value"))
        if who == "jo":
            panel.send("AI suggestion · check against the originals", "Check the benches")
            panel.send("Use suggestion")
            eq("the reviewer accepts an edited version", find(panel.ui,labelled("Reviewer notes"))["value"], "Check the benches")
            panel.send("Reviewer notes", "Verified seating")
        else:
            panel.send("Discard")
            check("discard clears the suggestion", "Plain answer to:" not in panel.text())
            panel.send("Draft summary and risks", node=b)
        eq("neither draft nor accepted text saves itself", sql_one("select count(*) from appdata.gf_proposal where impactnote is not null or costnote is not null"), "0")
        panel.send("Score", 4)
        code, result = panel.send("Send score")
        check("score submitted", code == 200 and result.get("done"), result)
    eq("only approved notes reach the proposal", sql_one("select impactnote || '/' || coalesce(costnote,'') from appdata.gf_proposal"), "Verified seating/")

    if os.environ.get("PAPILLON_TEST_INTAKE"):
        section("Ledger Lane in Chromium")
        import base64
        r = a.cli("deploy", "import", ROOT / "examples/ledger-lane.zip", "--name", "Ledger Lane", "--url", a.url, "--key", dk)
        assert "COMPLETED" in r.stdout, r
        r = a.cli("user", "add", "ellis", "--group", "LL Clerks", "--password-stdin", stdin="papillon-demo\n")
        assert r.returncode == 0, r.stderr
        # Three plan calls use a full quota of their own, independent of the expression draft.
        r = a.cli("user", "add", "planner", "--role", "designer", "--password-stdin", stdin="papillon-demo\n")
        assert r.returncode == 0, r.stderr
        r = a.cli("user", "add", "drafter", "--role", "designer", "--password-stdin", stdin="papillon-demo\n")
        assert r.returncode == 0, r.stderr
        setup = Client(a, key=dk)
        c, parts_app = setup("POST", S+"apps", dict(name="3D Parts",prefix="",generate=True))
        assert c == 200, parts_app
        kit = {o["name"]:o["uuid"] for o in parts_app["made"]}
        eq("grant application access", setup("POST","/suite/api/admin/groups/"+kit["Administrators"]+"/members",{"id":"drafter"})[0],200)
        fields = [dict(name="id",type="Integer",key=True)] + [dict(name=f"part{i}",type="Text") for i in range(35)]
        c, catalog = setup("POST", S+"objects", dict(app=parts_app["uuid"],kind="recordType",name="DP Catalog",table="dp_catalog",fields=fields))
        assert c == 200, catalog
        start = len(AI_SEEN)
        sp.run([ENGINE, "run", "--rm", "--network", "host", "--security-opt", "label=disable",
                "-v", f"{ROOT}/tests:/t:ro", "-v", f"{ROOT}/examples/invoices:/samples:ro",
                "-v", f"{ROOT}/target/screenshots:/out", "localhost/papillon-browser-test",
                "python3", "/t/intake.py", a.url, b.url, parts_app["uuid"]], check=True)
        eq("invoice, picture draft and application plans", len(AI_SEEN) - start, 6)
        visible = AI_SEEN[start+5]["messages"][-1]["content"][-1]["text"]
        check("provider gets a bounded summary", '"trimmed":true' in visible and "part1" in visible and "part34" not in visible, visible)
        made = {o["name"]:o for o in setup("GET", S+"objects?app="+parts_app["uuid"])[1]}
        eq("generated action folder matches initials",made["DP Update Order"]["parent"],kit["Process Models"])
        eq("generated summary folder matches initials",made["DP_Order_Summary"]["parent"],kit["Rules & Constants"])
        model = setup("GET", S+"objects/"+made["DP Order Part"]["uuid"])[1]["model"]
        eq("only the reviewed assignment persisted",model["nodes"][1]["assignees"][0]["value"],kit["Administrators"])
        image = base64.b64encode((ROOT / "examples/invoices/JP-042.png").read_bytes()).decode()
        check("AI got the actual invoice", image in json.dumps(AI_SEEN[start]))
        check("Designer sent the picture", image in json.dumps(AI_SEEN[start+1]))
        doc_audit = sql_one("select detail from pp_audit where username='planner' and target='Application plan' and detail like '%attachment docx%'")
        check("Word audit uses format and byte count without content", re.search(r"attachment docx [1-9]\d* bytes", doc_audit)
              and "repairs.docx" not in doc_audit and "Repair intake" not in doc_audit, doc_audit)
        parts = AI_SEEN[start+2]["messages"][-1]["content"]
        check("Application planner sent both Word pages in order", parts[0]["type"] == "text" and
              re.search(r"repairs\.docx.*Repair intake.*dashboard with ticket totals", parts[0]["text"], re.S))
        revision = AI_SEEN[start+3]["messages"][-1]["content"]
        check("Application planner revision sends actual picture",revision[0]["image_url"]["url"]=="data:image/png;base64,"+image)
        addition=AI_SEEN[start+4]["messages"][-1]["content"]
        check("existing app sent without rows","WDX Job" in addition and '"Workshop"' not in addition and "areaIdRecord" in addition)
        eq("addition made via browser",sql_one("select to_regclass('appdata.wdx_log') is not null"),"t")
        eq("Application planner built the edited record", sql_one("select to_regclass('appdata.wdx_job') is not null and to_regclass('appdata.wdx_ticket') is null"), "t")
        eq("Application planner inserted sample data", sql_one("select title from appdata.wdx_area"), "Workshop")
        rows = Client(a, key=dk)("GET", S + "monitor")[1]["processes"]
        eq("only reviewed invoices were filed", sorted(x["name"] for x in rows if x["by"] == "ellis"),
           ["Invoice JP-042 / Juniper Paper / USD 64.50", "Invoice LB-207 / Lake Street Bindery / USD 112.75"])

    section("OAuth and multipart")
    import oauth
    oauth.exercise(Client(b, "admin", "first console pw 1"), Client(a, "admin", "first console pw 1"), eq, check, sql, Screen)

    # Intake can exhaust the designer quota. Test authorization and throttling independently.
    sql_one("with d as (delete from pp_audit where username in ('admin','dee') and action='ai skill' returning 1) select count(*) from d")
    exercise_insights(Client(a,key=dk),Client(a,"dee",passwords["dee"]),Client(a,"ben",passwords["ben"]),b,sql,sql_one)
    sql_one("with d as (delete from pp_audit where username in ('admin','dee') and action='ai skill' returning 1) select count(*) from d")
    exercise_model_functions(Client(a,key=dk), Client(a,"dee",passwords["dee"]), sql, sql_one)
    exercise_record_designer(Client(a, "dee", passwords["dee"]), Client(a, "ben", passwords["ben"]), sql, sql_one)
    exercise_grid_parameters(Client(a,key=dk), sql)
    exercise_crossing_uploads(Client(a,key=dk),b,sql,sql_one)
    exercise_random_writes(Client(a,key=dk),b,sql,sql_one)
    exercise_history_and_waits(Client(a,key=dk),Client(a,"ben",passwords["ben"]),sql,sql_one,Client(a,"dee",passwords["dee"]))
    exercise_stopped_processes(Client(a,key=dk),Client(a,"ben",passwords["ben"]),sql,sql_one)
    exercise_process_leftovers(Client(a,key=dk),*(Client(a,n,passwords[n]) for n in ("ben","zed")),sql,sql_one)
    exercise_unused_files(Client(a,key=dk),Client(a,"dee",passwords["dee"]),sql,sql_one)
    exercise_search_pages(Client(a,"dee",passwords["dee"]), sql)
    exercise_export_text(Client(a,key=dk), sql)
    exercise_chart_formats(Client(a,key=dk))
    exercise_screens(Client(a,key=dk), Client(a,"ben",passwords["ben"]), a, b)
    exercise_form_controls(Client(a,key=dk))
    exercise_row_identity(Client(a,key=dk),Client(a,"dee",passwords["dee"]),sql,sql_one)
    exercise_late_answers(Client(a,key=dk))
    exercise_account_edits(Client(a,key=dk), sql_one)
    exercise_rule_fields(Client(a,key=dk), Client(a,"dee",passwords["dee"]), sql)
    exercise_grid_permissions(Client(a,key=dk), Client(a,"dee",passwords["dee"]), sql)
    exercise_grid_downloads(Client(a, key=dk), Client(a, "ben", passwords["ben"]), sql_one)
    exercise_archive_pages(Client(a, key=dk), Client(a,"dee",passwords["dee"]), sql)
    exercise_saved_tests(Client(a, key=dk), pr, a, dk)
    exercise_palette(Client(a, key=dk), Client(a,"dee",passwords["dee"]), sql, sql_one)
    exercise_large_insights(Client(a, key=dk), sql)
    exercise_insight_versions(Client(a, key=dk), sql)
    exercise_archived_timings(Client(a, key=dk), sql)
    exercise_special_repair(Client(a, key=dk), Client(a, "ben", passwords["ben"]), sql, sql_one)
    exercise_generated(Client(a, key=dk), Client(a, "ben", passwords["ben"]), sql, sql_one, Client(a, "dee", passwords["dee"]))
    exercise_exported(Client(a, key=dk), Client(a, "ben", passwords["ben"]), sql, sql_one)
    exercise_plan(Client(a, key=dk), Client(a, "ben", passwords["ben"]), b, sql, sql_one, pr, Client(a,"dee",passwords["dee"]))
    exercise_plan_keys(Client(a,key=dk),b,sql,sql_one)
    exercise_member_sorts(Client(a,key=dk))

    exercise_starter(a, b, sql, sql_one, designer)
    eq("designers cannot check lab progress", Client(a,"dee",passwords["dee"])("GET", S + "starter/check")[0], 403)

    # Prefix fallback must not combine matching names from unrelated applications.
    admin = Client(a, key=dk)
    eq("create a WD application", admin("POST", S + "apps", {"name":"Training fleet", "prefix":"WD", "generate":True})[0], 200)
    fallback = b.cli("starter", "check", "--lab", "1").stdout
    check("WD prefix finds the generated groups", "Done · WD Users" in fallback and "Missing · WD Pilot" in fallback, fallback)
    eq("create a separate Wheel Desk", admin("POST", S + "apps", {"name":"Wheel Desk", "prefix":"OTHER", "generate":False})[0], 200)
    exact = a.cli("starter", "check", "--lab", "1").stdout
    check("prefer the name and isolate its members", "Done · Wheel Desk application" in exact and "Missing · WD Users" in exact, exact)

    section("S3 documents")
    import storage
    storage.exercise(a, prod, Client(a, key=dk), sql_one, psql, eq, check)

    section("Detect a legacy entity table without moving data")
    fields = [dict(name="id",type="Integer",key=True),dict(name="label",type="Text")]
    c, item = admin("POST",S+"objects",dict(kind="datatype",name="FLT_Crate",app=mine["uuid"],fields=fields))
    assert c==200,item
    c, store = admin("POST",S+"objects",dict(kind="dataStore",name="FLT Freight",app=mine["uuid"]))
    assert c==200,store
    c,r=admin("PUT",S+"objects/"+store["uuid"],dict(version=1,lists=dict(entities=[dict(name="crates",type=item["uuid"])])))
    assert c==200,r
    assert sql("insert into appdata.flt_crate(label) values ('Old')")
    c,r=admin("POST",S+"objects",dict(kind="recordType",name="FLT Crates",app=mine["uuid"],table="fltcrate",fields=fields))
    assert c==200,r
    report = a.cli("check","--json")
    warnings = json.loads(report.stdout)["warnings"]
    check("check names both tables and supplies a transaction", any('appdata."flt_crate"' in m and 'INSERT INTO appdata."fltcrate"' in m and 'ROLLBACK' in m for m in warnings),warnings)
    eq("legacy rows untouched",sql_one("select label from appdata.flt_crate"),"Old")
    eq("no implicit copy",sql_one("select count(*) from appdata.fltcrate"),"0")
    odd_requests(admin)
    exercise_merges(b, admin)
    section("Stopping, backup and restore")
    b.cli("configure", "--unattended", "--set", "server.drain-seconds=4"); b.cli("restart")
    assert sql("insert into pp_deployment(id,kind,name,status,by,node) values ('cut-off','import','Cut off','IN_PROGRESS','admin','a-node-that-left')")
    p = sp.Popen([BIN, "stop"], env=b.env, stdout=sp.DEVNULL); r = until(lambda: Client(b).raw("GET", "/health/ready")[0] == 503, 4); check("a stopping node first tells the load balancer", r); eq("and still answers requests", ana("GET", "/suite/api/home", node=b)[0], 200); p.wait(30)
    b.cli("start")
    eq("a deployment whose server went away is closed as failed", sql_one("select status||(log ~ 'server stopped')::text from pp_deployment where id='cut-off'"), "FAILEDtrue")
    before = len(Client(a, key=dk)("GET", "/suite/webapi/equipment-requests")[1]); r = a.cli("backup", TMP / "b.tar"); check("backup", r.returncode == 0, r.stdout + r.stderr)
    dev("POST", "/suite/webapi/equipment-categories", {"name": "After the backup"})
    # As if a newer version had added tables that refer to older ones
    assert sql("create table pp_later(username text references pp_user(username)); create table appdata.later(id int, f text references public.pp_user(username)); insert into appdata.later values (1)")
    r = a.cli("restore", TMP / "b.tar"); check("restore asks for --yes", r.returncode != 0, r)
    a.cli("stop"); b.cli("stop"); r = a.cli("restore", TMP / "b.tar", "--yes"); check("restore", r.returncode == 0, r.stdout + r.stderr)
    exercise_online_indexes(a,b,sql,sql_one)
    exercise_batched_cleanup(b,sql,sql_one)
    left = len(Client(a, key=dk)("GET", "/suite/webapi/equipment-requests")[1]); eq("data is back", left, before)
    eq("tables a newer version added don't stop a restore",sql_one("select (to_regclass('pp_later') is null)::text||(select count(*) from appdata.later)"),"true1")
    logs = "".join(f.read_text() for n in (a, b, prod) for f in n.home.rglob("server.log")); check("no panics or passwords in the logs", "panicked" not in logs and "first console pw" not in logs and dk not in logs, [l for l in logs.splitlines() if "panick" in l][:3])
    check("audit log records the deployment", "deployment" in (prod.home / "logs/audit.csv").read_text())
    return a, b, prod

def exercise_collections(adm, dee, made, sql):
    section("Grouping and measuring separate record relationships")
    studio = "/suite/api/studio/"
    key = dict(name="id",type="Integer",key=True)
    parent = dict(name="parentId",type="Integer")
    boxes = made("FLT Box","flt_box",[key])
    tags = made("FLT Tag","flt_tag",[key,parent,dict(name="tag",type="Text")])
    costs = made("FLT Cost","flt_cost",[key,parent,dict(name="amount",type="Integer")])
    def update(obj, **lists):
        path = studio+"objects/"+obj["uuid"]
        c,r = adm("PUT",path,dict(version=adm("GET",path)[1]["version"],lists=lists))
        assert c == 200,r
    def link(name, child):
        return {"name":name,"type":"ONE_TO_MANY","target":child["uuid"],
                "from":boxes["data"]["fields"][0]["uuid"],"to":child["data"]["fields"][1]["uuid"]}
    update(boxes,relationships=[link("tags",tags),link("costs",costs)])
    assert sql("""insert into appdata.flt_box(id) values (1),(2),(3),(4);
        insert into appdata.flt_tag(id,parentid,tag) values (1,1,'A'),(2,1,'A'),(3,1,'B'),(4,2,'A'),(5,4,'A');
        insert into appdata.flt_cost(id,parentid,amount) values (1,1,3),(2,1,6),(3,2,6),(4,3,9),(5,4,15)""")
    tag = "'recordType!FLT Box.relationships.tags.fields.tag'"
    amount = "'recordType!FLT Box.relationships.costs.fields.amount'"
    query = f"""a!queryRecordType(recordType:'recordType!FLT Box',fields:a!aggregationFields(
        groupings:a!grouping(field:{tag},alias:"tag"),
        measures:{{a!measure(function:"COUNT",field:{tag},alias:"items"),
        a!measure(function:"SUM",field:{amount},alias:"total"),
        a!measure(function:"AVG",field:{amount},alias:"mean"),
        a!measure(function:"DISTINCT_COUNT",field:{amount},alias:"different"),
        a!measure(function:"COUNT",field:{amount},alias:"small",filters:a!queryFilter({amount},"<",6))}}),
        pagingInfo:a!pagingInfo(1,-1)).data"""
    def run(client, expr=query): return client("POST",studio+"test",dict(expression=expr))
    empty = dict(tag=None,items=0,total=9,mean=9,different=1,small=0)
    eq("repeat tags count once per box for independent costs",run(adm)[1].get("value"),[
        dict(tag="A",items=4,total=30,mean=7.5,different=3,small=1),
        dict(tag="B",items=1,total=9,mean=4.5,different=2,small=1),empty])
    tag_id = tag.replace(".tag'",".id'")
    pair = query.replace(f'groupings:a!grouping(field:{tag},alias:"tag")',
        f'groupings:{{a!grouping(field:{tag},alias:"tag"),a!grouping(field:{tag_id},alias:"k")}}')
    eq("every grouping key participates in deduplication",[row["total"] for row in run(adm,pair)[1]["value"]],[9,9,6,15,9,9])
    for obj,limit in [(boxes,4),(tags,3),(costs,2)]:
        update(obj,rowSecurity=[dict(everyone=True,expr=f"""a!queryFilter('recordType!{obj["name"]}.fields.id',"<>",{limit})""")])
    eq("all three row rules restrict totals",run(dee)[1].get("value"),[
        dict(tag="A",items=3,total=9,mean=4.5,different=2,small=1),empty])
    group = adm("POST",studio+"objects",dict(kind="group",name="FLT Inspectors"))[1]["uuid"]
    for obj in [tags,costs]:
        update(obj,fieldSecurity={obj["data"]["fields"][2]["uuid"]:[group]})
        eq("hidden field in "+obj["name"]+" blocks aggregation",run(dee)[0],400)
        update(obj,fieldSecurity={})

def exercise_expression_options(adm):
    section("Expression settings")
    studio = "/suite/api/studio/"
    def value(expr): return adm("POST",studio+"test",dict(expression=expr))[1]
    groups = [adm("POST",studio+"objects",dict(kind="group",name="FLT "+name))[1]["uuid"] for name in ("Red","Green")]
    assert adm("POST","/suite/api/admin/groups/"+groups[0]+"/members",dict(id="dee"))[0]==200
    both = '{"'+groups[0]+'","'+groups[1]+'"}'
    for flag,result in [("true",False),("false",True)]:
        eq("matchAllGroups "+flag,value(f'a!isUserMemberOfGroup("dee",{both},matchAllGroups:{flag})').get("value"),result)
    for expr,key in [('a!addDateTime(now(),years:1,useProcessCalendar:true)',"useProcessCalendar"),
                     ('a!addDateTime(now(),processCalendarName:"Unused")',"processCalendarName")]:
        check("reject "+expr,key in value(expr).get("error",""))
    # Friday 16:30 plus two working hours lands on Monday morning.
    add = 'a!addDateTime(startDateTime:datetime(2028,6,9,16,30),hours:2,useProcessCalendar:true)'
    eq("calendar skips the weekend",value(f'text({add},"yyyy-MM-dd HH:mm")').get("value"),"2028-06-12 10:30")
    calendar = "/suite/api/admin/calendar?name=FLT"
    assert adm("POST",calendar,dict(days=[1,2,3,4,5],start="10:00:00",end="17:00:00",holidays=["2028-06-12"]))[0]==200
    try:
        named = add[:-1]+',processCalendarName:"FLT")'
        eq("named calendar skips holiday",value(f'text({named},"yyyy-MM-dd HH:mm")').get("value"),"2028-06-13 11:30")
    finally:
        assert adm("DELETE",calendar)[0]==200
    tag = "'recordType!FLT Box.relationships.tags.fields.tag'"
    group = f'a!grouping(field:{tag},alias:"tag",formatValue:"Group "&fv!value)'
    measure = f'a!measure(function:"COUNT",field:{tag},label:"Tags",alias:"n")'
    chart = f"""a!lineChartField(data:'recordType!FLT Box',config:a!lineChartConfig(primaryGrouping:{group},measures:{measure}))"""
    ui = Screen(adm,kind="preview",expression=chart).ui
    eq("chart formats categories and labels the series",(ui["categories"][0],ui["series"][0]["label"]),("Group A","Tags"))
    modern = chart.replace(measure,f'a!measure({tag},"COUNT","n","By tag")')
    eq("field-first measure label",Screen(adm,kind="preview",expression=modern).ui["series"][0]["label"],"By tag")
    formatted = measure[:-1]+',formatValue:"INTEGER")'
    eq("a chart ignores a measure format it can't show",Screen(adm,kind="preview",expression=chart.replace(measure,formatted)).ui["categories"][0],"Group A")
    raw = f"""a!queryRecordType(recordType:'recordType!FLT Box',fields:a!aggregationFields(groupings:{group},measures:{formatted}),
        pagingInfo:a!pagingInfo(1,1)).data"""
    eq("presentation options leave query keys and values raw",value(raw).get("value"),[dict(tag="A",n=4)])
    def refused(name,key,arg="true"):
        expr = f'a!buttonWidget(label:"Try",saveInto:a!{name}({key}:{arg}))'
        c,r = Screen(adm,kind="preview",expression=expr).send("Try")
        check(name+" refuses "+key,c==400 and key in str(r),r)
    refused("createKnowledgeCenter","description",'"note"')
    for source in ["DataStoreEntity","ProcessReport"]:
        for fmt in ["Excel","Csv"]:
            for key in ["documentDescription","documentToUpdate"] + (["csvDelimiter"] if fmt=="Csv" else
                    ["sheetName","startingCell","customCellPositions","customCellValues"]):
                refused("export"+source+"To"+fmt,key)

def exercise_catalog(adm):
    section("Expression catalog and editor help")
    studio = "/suite/api/studio/"
    names = set(adm("GET",studio+"catalog")[1]["functions"])
    docs = {}
    for line in (ROOT/"web/docs.js").read_text().split("const T = `",1)[1].split("`",1)[0].strip().splitlines():
        name, _, params, _ = line.split("|",3)
        docs[name.lower()] = [] if params=="-" else params.split(", ")
    bad = []
    # Missing data is fine. An unknown function or parameter is not.
    for name in sorted(names | docs.keys()):
        args = ", ".join(k+":null" for k in docs.get(name,[]))
        if name=="a!map": args = "name:null"
        if name=="a!localvariables": args = "local!name:null,local!name"
        expr = f"{name}({args})"
        c,r = adm("POST",studio+"test",dict(expression=expr))
        if "only run when something is saved" in str(r):
            # Reach the real service dispatcher. Never let an empty onError hide a failure.
            expr = expr.replace("onError:null","onError:error(fv!errorMessage)")
            screen = Screen(adm,kind="preview",expression=f'a!buttonWidget(label:"Run",saveInto:{expr})')
            c,r = screen.send("Run")
        if c not in (200,400) or any(msg in str(r).lower() for msg in (
                "isn't in papillon yet","isn't supported yet","unknown function","no function",
                "doesn't support","no input named","unknown parameter","unknown argument")):
            bad.append((name,r))
    check(f"{len(names | docs.keys())} catalog and documented calls resolve",not bad,bad)

def exercise_record_edges(adm, dee, sql):
    section("Record filters, nulls and page boundaries")
    assert sql("insert into appdata.flt_tag(id,parentid,tag) values (6,2,null),(7,3,'C')")
    box = "'recordType!FLT Box.fields.id'"
    tag = "'recordType!FLT Box.relationships.tags.fields.tag'"
    def query(page="1,-1",extra="",client=adm):
        expr = f"""a!queryRecordType(recordType:'recordType!FLT Box',pagingInfo:a!pagingInfo({page}),fetchTotalCount:true{extra})"""
        return client("POST","/suite/api/studio/test",dict(expression=expr))[1].get("value",{})
    for op,want in [("in",[]),("not in",[1,2,3,4])]:
        test = f'a!queryFilter({box},"{op}",{{}})'
        eq(op+" empty list",query(extra=",filters:"+test).get("identifiers"),want)
        skip = f',filters:a!queryLogicalExpression(operator:"AND",filters:{test},ignoreFiltersWithEmptyValues:true)'
        eq("skip empty "+op+" keeps row security",query(extra=skip,client=dee).get("identifiers"),[1,2,3])
    for op,want in [("in",[2]),("not in",[1,3,4])]:
        eq(op+" with null among keys",query(extra=f',filters:a!queryFilter({box},"{op}",{{2,null}})').get("identifiers"),want)
    eq("ignore a null optional input",query(extra=f',filters:a!queryLogicalExpression(operator:"AND",filters:a!queryFilter({box},"=",null),ignoreFiltersWithEmptyValues:true)').get("totalCount"),4)
    eq("null child does not hide a non-null sibling",query(extra=f',filters:a!queryFilter({tag},"not null")').get("identifiers"),[1,2,3,4])
    for asc,want in [("true",[2,1,4,3]),("false",[3,1,2,4])]:
        page = f"1,-1,{{a!sortInfo({tag},{asc}),a!sortInfo({tag},true)}}"
        eq("repeat related sort with null "+asc,query(page).get("identifiers"),want)
    grouped = f',fields:a!aggregationFields(groupings:a!grouping(field:{tag},alias:"tag"))'
    for extra in ["",grouped]:
        for start,batch in [(1,0),(99,2)]:
            result = query(f"{start},{batch}",extra)
            eq(f"empty page keeps count and offset ({start},{batch}, grouped {bool(extra)})",
               [result.get(k) for k in ("data","identifiers","totalCount","startIndex","batchSize")],[[],[],4,start,batch])

def exercise_typed_filters(adm, dee, sql):
    section("Typed filters on records and entities")
    studio = "/suite/api/studio/objects"
    def make(kind, name, **args):
        c, r = adm("POST",studio,dict(kind=kind,name=name,**args))
        assert c == 200,r
        return r["uuid"]
    fields = [dict(name="id",type="Integer",key=True)] + [dict(name=k,type=t) for k,t in
        [("day","Date"),("clock","Time"),("stamp","DateTime"),("active","Boolean"),("owner","User"),("team","Group")]]
    ty = make("datatype","QBX_Slot",fields=fields)
    store = make("dataStore","QBX Schedule")
    path = studio+"/"+store
    c,r = adm("PUT",path,dict(version=1,lists=dict(entities=[dict(name="slots",type=ty)])))
    assert c == 200,r
    entity = adm("GET",path)[1]["data"]["entities"][0]["uuid"]
    make("constant","QBX_SLOTS",type="DataStoreEntity",value=[entity+"@"+store])
    make("recordType","QBX Slot",table="qbx_slot",fields=fields)
    assert sql("""insert into appdata.qbx_slot(id,day,clock,stamp,active,owner,team) values
        (1,'2030-01-01','08:00','2030-01-01 08:00',true,'ash','11'),
        (2,'2030-01-02','09:00','2030-01-02 09:00',false,'bee','12'),
        (3,null,null,null,null,null,null)""")
    for source in ["entity","record"]:
        def field(k): return f'"{k}"' if source=="entity" else f"'recordType!QBX Slot.fields.{k}'"
        def test(expr, want, count="true"):
            page = f'a!pagingInfo(1,10,a!sortInfo({field("id")},true))'
            if source=="entity":
                query = f'a!queryEntity(cons!QBX_SLOTS,a!query(logicalExpression:{expr},pagingInfo:{page}),fetchTotalCount:{count})'
            else:
                query = f"a!queryRecordType(recordType:'recordType!QBX Slot',filters:{expr},pagingInfo:{page},fetchTotalCount:{count})"
            c,r = adm("POST","/suite/api/studio/test",dict(expression=query))
            if want is None:
                eq(source+" rejects "+expr,c,400)
                return
            assert c == 200,r
            result = r["value"]
            eq(source+" "+expr,([x["id"] for x in result["data"]],result["totalCount"]),(want,len(want) if count=="true" else -1))
        for k,op,v,want in [
            ("day","between","{date(2030,1,1),date(2030,1,2)}",[1,2]),
            ("clock","<","time(9,0,0)",[1]), ("stamp",">=","datetime(2030,1,2,9,0,0)",[2]),
            ("active","=","false",[2]), ("active","is null","null",[3]),
            ("owner","in",'touser({"ash","cee"})',[1]), ("team","=","togroup(12)",[2]),
            ("team","not null","null",[1,2]), ("active",">","false",None),
            ("clock","includes",'"08"',None), ("day","starts with",'"2030"',None),
            ("stamp","ends with",'"00"',None), ("day","between","{date(2030,1,1)}",None)]:
            test(f'a!queryLogicalExpression(operator:"AND",filters:a!queryFilter({field(k)},"{op}",{v}))',want)
        test(f'''a!queryLogicalExpression(operator:"AND",filters:a!queryFilter({field("active")},"not null"),
            logicalExpressions:a!queryLogicalExpression(operator:"OR",filters:{{
              a!queryFilter({field("id")},"=",2),a!queryFilter({field("id")},"=",3)}}))''',[2],"false")

    # The first batch has more than ten readings. The second must still get its own page.
    parent = make("recordType","QBX Batch",table="qbx_batch",fields=fields[:1])
    child = make("recordType","QBX Reading",table="qbx_reading",fields=fields[:1]+[dict(name="batch",type="Integer")])
    def col(uid,i): return adm("GET",studio+"/"+uid)[1]["data"]["fields"][i]["uuid"]
    link = {"name":"readings","type":"ONE_TO_MANY","target":child,"from":col(parent,0),"to":col(child,1)}
    c,r = adm("PUT",studio+"/"+parent,dict(version=1,lists=dict(relationships=[link])))
    assert c == 200,r
    assert sql("""insert into appdata.qbx_batch(id) values(1),(2),(3);
        insert into appdata.qbx_reading(id,batch) select i,case when i<=12 then 1 else 2 end from generate_series(1,15) i""")
    rel = "recordType!QBX Batch.relationships.readings"
    key = "'recordType!QBX Reading.fields.id'"
    def readings(limit):
        return adm("POST","/suite/api/studio/test",dict(expression=f"""a!queryRecordType(recordType:'recordType!QBX Batch',
            fields:'{rel}.fields.id',pagingInfo:a!pagingInfo(1,3),
            relatedRecordData:a!relatedRecordData(relationship:'{rel}',limit:{limit},sort:a!sortInfo({key},false),
                filters:a!queryFilter({key},"<>",12)))"""))
    for limit,want in [("2",[[11,10],[15,14],[]]),("null",[list(range(11,1,-1)),[15,14,13],[]])]:
        c,r = readings(limit)
        assert c == 200,r
        eq("filtered readings per batch "+limit,[[x["id"] for x in row["readings"]] for row in r["value"]["data"]],want)
    eq("reject excess related records",readings("101")[0],400)
    def one(limit):
        return adm("POST","/suite/api/studio/test",dict(expression=f"""a!queryRecordByIdentifier(recordType:'recordType!QBX Batch',
            identifier:1,fields:'{rel}.fields.id',relatedRecordData:a!relatedRecordData(relationship:'{rel}',limit:{limit}))"""))
    eq("single parent accepts the larger limit",len(one(250)[1]["value"]["readings"]),12)
    eq("single parent enforces the larger limit",one(251)[0],400)
    for uid,version,rules in [(parent,2,[]),(child,1,[dict(everyone=True,expr=f'a!queryFilter({key},"<>",12)')])]:
        c,r = adm("PUT",studio+"/"+uid,dict(version=version,roles={"record_type_viewer":{"users":["dee"]}},lists=dict(rowSecurity=rules)))
        assert c == 200,r
    grid = Screen(dee,kind="preview",expression=f"""a!gridField(data:a!recordData(recordType:'recordType!QBX Batch',
        relatedRecordData:a!relatedRecordData(relationship:'{rel}',limit:1,sort:a!sortInfo({key},false))),
        columns:a!gridColumn(label:"Last",value:fv!row['{rel}.fields.id']))""")
    assert grid.status == 200,grid.r
    eq("row security before per-parent limit",[x["v"]["0"] for x in grid.ui["rows"]["cells"]],[[11],[15],[]])

def exercise_cast_store(adm):
    section("Custom data type casts through a data store")
    base = "/suite/api/studio/objects"
    def make(kind,name,**kw):
        c,r = adm("POST",base,dict(kind=kind,name=name,**kw))
        assert c == 200,r
        return r["uuid"]
    part = make("datatype","QBX_Part",fields=[dict(name="qty",type="Integer"),dict(name="label",type="Text")])
    fields = [dict(name="qty",type="Integer"),dict(name="label",type="Text"),dict(name="sub",type=part,list=True)]
    c,r = adm("PUT",base+"/"+part,dict(version=1,lists=dict(fields=fields)))
    assert c == 200,r
    kit = make("datatype","QBX_Kit",fields=[dict(name="id",type="Integer",key=True),dict(name="main",type=part),dict(name="parts",type=part,list=True)])
    store = make("dataStore","QBX Kits")
    path = base+"/"+store
    c,r = adm("PUT",path,dict(version=1,lists=dict(entities=[dict(name="kits",type=kit)])))
    assert c == 200,r
    entity = adm("GET",path)[1]["data"]["entities"][0]["uuid"]
    make("constant","QBX_KITS",type="DataStoreEntity",value=[entity+"@"+store])
    value = 'cast(type!QBX_Kit,a!map(id:"1",main:a!map(QTY:"7"),parts:{a!map(qty:"4",sub:{a!map(qty:"6")}),type!QBX_Part(qty:5)}))'
    def evaluate(expr):
        c,r = adm("POST","/suite/api/studio/test",dict(expression=expr))
        assert c == 200,r
        return r["value"]
    eq("nested cast before save",evaluate(value+".main.qty"),7)
    eq("cast back to map",evaluate(f"typeof(cast(typeof(a!map()),{value}))"),252)
    def save(v):
        screen = Screen(adm,kind="preview",expression=f'a!buttonWidget(label:"Keep", saveInto:a!writeToDataStoreEntity(dataStoreEntity:cons!QBX_KITS,valueToStore:{v}))')
        c,r = screen.send("Keep")
        assert c == 200,r
    save(value)
    save('type!QBX_Kit(id:1,main:a!map(qty:"9"))')
    row = evaluate("a!queryEntity(cons!QBX_KITS,a!query(pagingInfo:a!pagingInfo(1,1))).data")[0]
    eq("finite self-reference survives storage",row["parts"][0]["sub"][0]["qty"],6)
    eq("a partial update keeps the list",(row["main"]["qty"],[p["qty"] for p in row["parts"]]),(9,[4,5]))

def exercise_upload_versions(adm):
    section("Download link and file version boundaries")
    first,second = adm.upload("leaf.txt",b"one"),adm.upload("seed.txt",b"two")
    screen = Screen(adm,kind="preview",expression="""a!localVariables(local!file, {
        a!fileUploadField(label:"Attach",value:local!file,saveInto:local!file,maxSelections:1),
        a!documentDownloadLink(label:"Fetch",document:local!file,showWhen:not(isnull(local!file)))})""")
    eq("no download before attachment",find(screen.ui,labelled("Fetch")),None)
    eq("reject two attachments",screen.send("Attach",[first,second])[0],400)
    eq("one attachment",screen.send("Attach",[first])[0],200)
    link = find(screen.ui,labelled("Fetch"))
    eq("download link resolves uploaded file",link["document"]["id"],first)
    path = "/suite/api/documents/"+first
    def replace(name):
        body = f'--up\r\nContent-Disposition: form-data; name="file"; filename="{name}"\r\n\r\nnew\r\n--up--\r\n'.encode()
        return adm("POST",path+"/versions?version=1",body,content_type="multipart/form-data; boundary=up")[0]
    eq("wrong extension, replacement, stale request",[replace(x) for x in ["new.csv","new.txt","late.txt"]],[400,200,409])
    eq("archived and current bytes",[adm.raw("GET",path+s)[1] for s in ["/versions/1",""]],[b"one",b"new"])
    eq("only the accepted upload made a version",[v["version"] for v in adm("GET",path+"/versions")[1]],[2,1])

def exercise_grid_actions(adm,sql):
    section("Record list search and selection")
    base = "/suite/api/studio/objects"
    def make(kind,name,**kw):
        c,r = adm("POST",base,dict(kind=kind,name=name,**kw))
        assert c == 200,r
        return r["uuid"]
    rt = make("recordType","QBX Desk",table="qbx_desk",fields=[dict(name="id",type="Integer",key=True),
        dict(name="title",type="Text"),dict(name="area",type="Text")])
    model = make("processModel","QBX Inspect")
    edit = dict(key="inspect",title="Inspect",target=model,dialogSize="LARGE",visible="rv!identifier < 3")
    create = dict(key="addDesk",title="Add",target=model,list=True)
    summary = dict(name='"Summary"',url="summary",visible="",ui="")
    notes = dict(name='"Notes"',url="notes",visible="rv!identifier = 1",ui='a!textField(label:"Notes",value:"Check",readOnly:true)')
    c,r = adm("PUT",base+"/"+rt,dict(version=1,lists=dict(actions=[edit,create],views=[summary,notes])))
    assert c == 200,r
    assert sql("""insert into appdata.qbx_desk(id,title,area) values (1,'Elm','Wood'),(2,'Elm%','Stone'),(3,'Ash','Metal')""")
    listing = Screen(adm,kind="recordList",type=rt)
    eq("only list action",[a["title"] for a in listing.r["record"]["actions"]],["Add"])
    for term,want in [("ELM",2),("mW",0),("%",1),("_",0),("metal",1),("",3)]:
        grid = find(listing.ui,lambda v:"totalCount" in v)
        c,r = adm("POST","/suite/api/event",dict(screen=listing.r["screen"],revision=listing.r.get("revision",0),id=grid["#id"],grid=dict(search=term)))
        assert c == 200,r
        listing.r.update(r)
        listing.ui = r["ui"]
        eq("list search "+term,find(listing.ui,lambda v:"totalCount" in v)["totalCount"],want)
    def detail(i): return Screen(adm,kind="record",type=rt,id=i).r["record"]
    def actions(i): return detail(i)["actions"]
    eq("views depend on the current record",[[v["url"] for v in detail(i)["views"]] for i in [1,2]],[["summary","notes"],["summary"]])
    eq("direct view checks the same condition",[Screen(adm,kind="record",type=rt,id=i,view="notes").status for i in [1,2]],[200,403])
    action = actions(1)[0]
    eq("visible related action",(action["title"],action["dialogSize"]),("Inspect","LARGE"))
    eq("hidden related action",actions(3),[])
    for i in [3,[1,2]]:
        eq("direct launch refused "+str(i),Screen(adm,kind="start",model=model,recordType=rt,id=i,action=action["uuid"]).status,400)
    form = Screen(adm,kind="preview",expression="""a!localVariables(local!ids:{},
        a!gridField(label:"Desks",data:a!recordData(recordType:'recordType!QBX Desk',
            filters:a!queryFilter('recordType!QBX Desk.fields.id',"<",3)),pageSize:2,
            initialSorts:a!sortInfo('recordType!QBX Desk.fields.id',false),
            columns:a!gridColumn(label:"Title",value:fv!row.title),
            recordActions:a!recordActionItem(action:'recordType!QBX Desk.actions.inspect',identifier:fv!identifier),
            selectable:true,selectionValue:local!ids,selectionSaveInto:local!ids))""")
    assert form.status == 200,form.r
    eq("sorted and filtered keys",form.ui["ids"],[2,1])
    item = lambda v: v.get("#t") == "recordActionItem"
    eq("select two",form.send("Desks",[2,1])[0],200)
    eq("never launch on the first key of two",form.send(item)[0],400)
    eq("reduce to one",form.send("Desks",[1])[0],200)
    c,r = form.send(item)
    assert c == 200,r
    eq("one selected desk opens and requests refresh",(r["start"]["title"],r["recordAction"]),("Inspect",True))

def exercise_large_insights(adm, sql):
    section("Batched process insights")
    base = "/suite/api/studio/"
    uid = adm("POST", base+"objects", dict(kind="processModel", name="Volume checks"))[1]["uuid"]
    def report():
        return adm("POST", base+"insights", {"models":[uid], "from":"2032-05-01", "to":"2032-05-01"})
    try:
        assert sql(f"""insert into pp_process(id,model,model_version,name,status,initiator,pvs,state,started_at,ended_at)
            select -100000-i,'{uid}',1,'','completed','admin','{{}}',
                '{{"done":{{"0":1,"1":2,"2":1}},"visits":[[0,0,0],[1,2000,1000],[2,0,0]],"paths":{{"0":{{"1":1}}}}}}',
                '2032-05-01 00:00Z','2032-05-01 00:00:06Z' from generate_series(1,50000) i""")
        c, p = report()
        assert c == 200, str(p)[:200]
        eq("all batches counted", (p["startedCount"], p["completedCount"], p["days"][0]["completedCount"]), (50000,50000,50000))
        eq("cycle percentiles across batches", (p["cycle"]["n"],p["cycle"]["median"],p["cycle"]["p90"]), (50000,6,6))
        step = p["steps"][0]
        eq("all repeats, samples and routes", (step["count"],step["loopCount"],step["wait"]["n"],p["paths"][0]["taken"]["count"]), (100000,50000,50000,50000))
        eq("bounded and disclosed drill", (p["detailsLimited"],len(p["runs"]),len(step["loops"])), (True,5000,5000))
        assert sql(f"""insert into pp_process_archive(id,model,model_version,initiator,ended_at,summary)
            values (-150001,'{uid}',1,'admin','2032-05-01 00:01Z','{{"startedAt":"2032-05-01T00:00:00Z"}}')""")
        c, p = report()
        check("one extra archived run exceeds the stated limit", c == 413 and "50,000" in str(p), p)
    finally:
        assert sql(f"delete from pp_process_archive where model='{uid}'; delete from pp_process where model='{uid}'")


def exercise_palette(adm, designer, sql, sql_one):
    section("Process palette services")
    base = "/suite/api/studio/objects"
    def create(kind, name, **fields):
        c, r = adm("POST", base, dict(kind=kind, name=name, **fields))
        assert c == 200, r
        return r["uuid"]
    def model(name, kind, **params):
        uid = create("processModel", "Palette " + name)
        path = base + "/" + uid
        graph = adm("GET", path)[1]["model"]
        graph["nodes"][0]["to"] = [dict(to=2)]
        node = dict(id=2, kind=kind, name=name, x=140, y=120, to=[dict(to=1)],
                    params=[dict(name=k, type="Any Type", expr=v) for k,v in params.items()])
        if kind == "internal.17":
            node["assignees"] = [dict(kind="user", value="admin")]
        graph["nodes"].append(node)
        c, r = adm("PUT", path, dict(version=1, model=graph))
        assert c == 200, r
        return uid
    def start(uid, expected="completed"):
        c, r = adm("POST", base+"/"+uid+"/start", {"inputs":{}})
        assert c == 200, r
        pid = r["id"]
        data = adm("GET", "/suite/api/studio/process/"+str(pid))[1]
        check("service "+data["name"]+" "+expected, data["status"] == expected, data)
        return pid
    g = create("group", "Palette team")
    group = 'getgroupbyname("Palette team")'
    start(model("change description", "a!editGroup", Group=group, Description='"Ready"'))
    eq("group change persisted", adm("GET",base+"/"+g)[1]["description"], "Ready")
    def group_xml(): return adm.raw("GET",base+"/"+g+"/xml")[1]
    start(model("add admin", "a!addAdminsToGroup", Group=group, NewAdministrators='touser("dee")'))
    check("added the selected administrator", b"<userUuid>dee</userUuid>" in group_xml())
    start(model("remove admin", "a!removeGroupAdmins", Group=group, AdministratorsToRemove='touser("dee")'))
    check("removed the selected administrator", b"<userUuid>dee</userUuid>" not in group_xml())
    start(model("delete group", "a!deleteGroup", Group=group))
    eq("group removed", adm("GET",base+"/"+g)[0], 404)

    key = create("constant", "PAL_LIMIT", type="Integer", value=["7"])
    update = model("set limit", "appian.system.smart-services.constant-update", Constant=json.dumps(key), NewValue="12")
    def value(): return adm("GET",base+"/"+key)[1]["data"]["value"]
    start(update, "paused")
    eq("ordinary constant unchanged", value(), 7)
    def mark_environment(uid):
        assert sql(f"""update pp_object set xml=replace(xml,'<isEnvironmentSpecific>false','<isEnvironmentSpecific>true') where uuid='{uid}'""")
    mark_environment(key)
    start(update)
    eq("environment value saved", value(), 12)
    wrong = model("wrong type", "appian.system.smart-services.constant-update", Constant=json.dumps(key), NewValue='"13"')
    start(wrong, "paused")
    eq("type mismatch leaves value intact", value(), 12)
    path = base+"/"+update
    assert adm("PUT",path,dict(version=2,roles={"ADMIN_OWNER":{"users":["admin","dee"]}}))[0] == 200
    c, run = designer("POST",path+"/start",{"inputs":{}})
    assert c == 200, run
    eq("non-admin runner blocked", adm("GET", "/suite/api/studio/process/"+str(run["id"]))[1]["status"], "paused")
    obj = designer("GET",path)[1]
    service = next(n for n in obj["model"]["nodes"] if n["kind"].endswith("constant-update"))
    next(p for p in service["params"] if p["name"]=="NewValue")["expr"] = "19"
    c, r = designer("PUT",path,dict(version=obj["version"],model=obj["model"]))
    assert c == 200, r
    start(update, "paused")
    eq("admin runner cannot use a designer-published update", value(), 12)

    for kind, initial, expr, expected in [("Boolean","false","true()",True), ("Text","old",'"a&b"',"a&b")]:
        target = create("constant", "PAL_"+kind.upper(), type=kind, value=[initial])
        mark_environment(target)
        start(model("update "+kind, "appian.system.smart-services.constant-update", Constant=json.dumps(target), NewValue=expr))
        eq(kind+" value round trips", adm("GET",base+"/"+target)[1]["data"]["value"], expected)

    waiting = model("wait", "internal.17")
    pid = start(waiting, "active")
    task = sql_one(f"select id from pp_task where process={pid}")
    finish = model("complete", "appian.system.smart-services.complete-task-2", TaskId=task)
    start(finish)
    eq("other process completed", sql_one(f"select status from pp_process where id={pid}"), "completed")
    start(finish, "paused")
    pid = start(waiting, "active")
    start(model("no self cancel", "a!cancelProcess", ProcessId="pp!id"), "paused")
    start(model("cancel", "a!cancelProcess", ProcessId=str(pid)))
    eq("other process cancelled", sql_one(f"select status from pp_process where id={pid}"), "cancelled")
    assert sql("""insert into pp_folder(id,name,created_by) values ('f-pal-a','First','admin'),('f-pal-b','Second','admin')""")
    start(model("move folder","a!moveFolder", Folder='"f-pal-a"', DestinationFolder='"f-pal-b"'))
    start(model("rename","a!editFolderProperties", Folder='"f-pal-a"', Name='"Filed"'))
    eq("renamed under new parent", sql_one("select name||parent from pp_folder where id='f-pal-a'"), "Filedf-pal-b")
    start(model("reject cycle","a!moveFolder", Folder='"f-pal-b"', DestinationFolder='"f-pal-a"'), "paused")
    for fmt in ("Excel","CSV"):
        start(model("report "+fmt, "a!exportProcessReportTo"+fmt, Report='"My Tasks"', SaveInFolder='"f-pal-a"', DocumentName='"Summary"'))
    eq("both report files saved", sql_one("select count(*) from pp_document where folder='f-pal-a'"), "2")
    doc = adm.upload("notes.txt", b"local note")
    start(model("move upload", "internal2.movedocument", Content=json.dumps(doc), Destination='"f-pal-b"'))
    start(model("lock upload", "internal2.lockdocument", Document=json.dumps(doc)))
    eq("lock belongs to runner", sql_one(f"select locked_by from pp_document where id='{doc}'"), "admin")
    start(model("unlock upload", "internal2.unlockdocument", Document=json.dumps(doc)))
    start(model("edit upload", "papillon.edit-document-properties", Document=json.dumps(doc), Name='"Filed"'))
    eq("new name and folder", sql_one(f"select name||folder from pp_document where id='{doc}' and locked_by is null"), "Filedf-pal-b")

    fields = [dict(name="id", type="Integer", key=True), dict(name="item", type="Text")]
    part = create("datatype", "PAL_Part", fields=fields)
    store = create("dataStore", "Palette parts")
    path = base+"/"+store
    c, r = adm("PUT", path, dict(version=1, lists=dict(entities=[dict(name="parts", type=part)])))
    assert c == 200, r
    entity = adm("GET", path)[1]["data"]["entities"][0]["uuid"]
    create("constant", "PAL_PARTS", type="DataStoreEntity", value=[entity+"@"+store])
    data = 'a!entityData(entity:cons!PAL_PARTS,data:a!map(id:1,item:"lamp"))'
    start(model("write parts", "a!writeToMultipleDataStoreEntities", ValuesToStore=data))
    eq("stored the row", sql_one("select item from appdata.pal_part where id=1"), "lamp")
    create("recordType", "Palette stock", table="pal_stock", fields=fields)
    assert sql("insert into appdata.pal_stock(id,item) values (1,'lamp')")
    start(model("sync stock", "a!syncRecords", RecordType="'recordType!Palette stock'", Identifiers="{1,2}"))
    start(model("missing identifiers", "a!syncRecords"), "paused")
    for fmt in ("Excel","CSV"):
        start(model("entity "+fmt, "a!exportDataStoreEntityTo"+fmt, Entity="cons!PAL_PARTS", SaveInFolder='"f-pal-b"', DocumentName='"Parts"'))
    eq("entity files saved", sql_one("select string_agg(ext,',' order by ext) from pp_document where folder='f-pal-b' and name='Parts'"), "csv,xlsx")
    start(model("fill parts", "a!exportDataStoreEntityToExcel", Entity="cons!PAL_PARTS", SaveInFolder='"f-pal-b"',
        DocumentName='"Filled parts"', Template=styled_book(adm), StartRow="1", IncludeHeader="false"))
    filled = sql_one("select id from pp_document where name='Filled parts'")
    def read_cell(cell):
        return adm("POST","/suite/api/studio/test",dict(expression=f'readexcelcellbyname(todocument("{filled}"),"{cell}")'))[1].get("value")
    eq("entity fills template cells with original styles", [read_cell("A2"),read_cell("B2")], ["00001","lamp"])
    with zipfile.ZipFile(io.BytesIO(adm.raw("GET","/suite/api/documents/"+filled)[1])) as archive:
        check("entity export keeps template theme", b'typeface="First"' in archive.read("xl/theme/theme1.xml"))
    count = create("constant", "PAL_COUNT", type="Integer", value=["41"])
    step = model("count up", "a!incrementConstant", Constant=json.dumps(count))
    start(step, "paused")
    mark_environment(count); start(step); start(step)
    eq("the constant counted twice", adm("GET",base+"/"+count)[1]["data"]["value"], 43)
    start(model("count text", "a!incrementConstant", Constant=json.dumps(target)), "paused")
    assert sql("update pp_user set active=false where username='zed'")
    start(model("bring back", "a!reactivateUser", User='"zed"'))
    eq("account active again, and audited", (sql_one("select active from pp_user where username='zed'"), sql_one("select count(*) from pp_audit where action='user-reactivate' and target='zed'")), ("t","1"))
    start(model("nobody", "a!reactivateUser", User='"no such person"'), "paused")
    assert sql("create table appdata.pal_note(n int); create function appdata.pal_add(n int) returns int language plpgsql as 'begin insert into appdata.pal_note values (n); return n; end'")
    start(model("run procedure", "a!executeStoredProcedureOnSave", DataSource='"appdata"', ProcedureName='"pal_add"', Inputs='a!storedProcedureInput("n",5)'))
    eq("the procedure ran", sql_one("select sum(n) from appdata.pal_note"), "5")
    start(model("missing entity", "a!writeToMultipleDataStoreEntities", ValuesToStore="a!map(data: 1)"), "paused")


def exercise_chart_formats(adm):
    section("Measure displays and raw selections")
    # Use the three rows created in exercise_grid_parameters.
    for kind in ("line", "bar", "column", "area", "pie"):
        expr = f"""a!{kind}ChartField(data:'recordType!XPA Batch',config:a!{kind}ChartConfig(
          primaryGrouping:a!grouping(field:'recordType!XPA Batch.fields.other'),
          measures:a!measure(function:"SUM",field:'recordType!XPA Batch.fields.id',alias:"amount",formatValue:fv!value & " kg"),
          link:a!dynamicLink(value:fv!selection.amount)))"""
        chart = Screen(adm, kind="preview", expression=expr).ui
        points = [(v, d, link["value"]) for s in chart["series"] for v, d, link in zip(s["data"], s["display"], s["links"])]
        eq(kind + " links keep their numeric values", sorted(points, key=lambda p:p[1]), [({"$dec":n}, f"{n} kg", {"$dec":n}) for n in (1, 2, 3)])
        if kind != "pie":
            eq(kind + " axis", chart["tickDisplay"], ["0 kg", "1 kg", "2 kg", "3 kg"])

def exercise_screens(adm, ben, a, b):
    import screen_walk
    section("Generated forms on two nodes")
    saved, blocked = screen_walk.walk(adm, a, b, race, find, labelled)
    check(f"{saved} saves and {blocked} blocked presses agree with the model", saved > 0 and blocked > 0)

    section("Word document preview")
    data = io.BytesIO()
    with zipfile.ZipFile(data, "w") as z:
        z.writestr("word/header1.xml", '<hdr><p><r><t>TEST ONLY</t></r></p></hdr>')
        z.writestr("word/document.xml", """<w:document xmlns:w="urn:w"><w:body>
          <w:p><w:pPr><w:pStyle w:val="Heading2"/></w:pPr><w:r><w:t>Stock</w:t></w:r></w:p>
          <w:p><w:r><w:rPr><w:b/><w:i/></w:rPr><w:t>&lt;img&gt;</w:t><w:br w:type="page"/></w:r></w:p>
          <w:tbl><w:tr><w:tc><w:p><w:r><w:t>Desk</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
        </w:body></w:document>""")
    base = "/suite/api/documents/"
    path = base + adm.upload("stock.DOCX",data.getvalue())
    code, page = adm("GET",path+"?preview=word",node=b)
    assert code == 200 and "blocks" in page, page
    title, line, split, table = page["blocks"]
    eq("header above heading", (page["header"],title["heading"]), ("TEST ONLY",2))
    eq("literal text and formatting",line["runs"],[dict(text="<img>",bold=True,italic=True)])
    eq("page break then table",(split["page"],table["rows"][0][0][0]["runs"][0]["text"]),(True,"Desk"))
    eq("preview checks download permission",ben("GET",path+"?preview=word")[0],403)
    eq("download still has the original bytes",adm.raw("GET",path)[1],data.getvalue())
    eq("only DOCX has a Word preview",adm("GET",base+adm.upload("stock.txt",b"abc")+"?preview=word")[0],400)
    check("broken Word file offers download","Download the file" in adm("GET",base+adm.upload("bad.docx",b"no")+"?preview=word")[1]["note"])

    section("Editing a nested row after removal")
    ui = Screen(adm,kind="preview",expression="""a!localVariables(
        local!page:a!dataSubset(data:{a!map(nums:{1,2}),a!map(nums:{3,4}),a!map(nums:{5,6})},
            identifiers:{11,22,33},startIndex:7,totalCount:9),local!seen:0,{
        a!buttonWidget(label:"Remove",saveInto:{
            a!save(local!page.data,remove(local!page.data,1)),
            a!save(local!page.identifiers,remove(local!page.identifiers,1))}),
        a!forEach(local!page,a!localVariables(local!key:fv!identifier & "/" & fv!index,
            a!forEach(fv!item.nums,a!integerField(label:local!key & "/" & fv!index,
                value:fv!item,saveInto:{fv!item,a!save(local!seen,fv!item)},
                validations:if(fv!item<0,"Check " & local!key & "/" & fv!index,null))))),
        a!buttonWidget(label:"Validate",validate:true)})""")
    assert ui.status == 200, ui.r
    before = find(ui.ui,labelled("22/2/2"))["#id"]
    eq("remove first group",ui.send("Remove")[0],200)
    eq("identifier stays with group",find(ui.ui,labelled("22/1/2"))["#id"],before)
    code, result = ui.send("22/1/2",-8,node=b)
    assert code == 200, result
    state = result["vars"]["local"]
    eq("save reads new inner item",state["seen"],-8)
    eq("only the selected row changes",state["page"]["data"],[dict(nums=[3,-8]),dict(nums=[5,6])])
    code, result = ui.send("Validate")
    assert code == 200, result
    eq("validation uses both current indexes",[p["message"] for p in result["problems"]],["Check 22/1/2"])
    ui.send("22/1/2",8)
    eq("corrected row validates",ui.send("Validate")[1].get("problems",[]),[])

def exercise_form_controls(adm):
    section("Form controls after a redraw")
    x = Screen(adm, kind="preview", expression="""a!localVariables(
      local!items:{a!map(rank:1,title:"Oak"),a!map(rank:2,title:"Elm")},local!picked:{},local!phone:null,{
      a!gridLayout(label:"Trees",allowRowReordering:true,rowOrderTooltip:false,
        rowOrderData:local!items,rowOrderField:"rank",selectable:true,
        selectionValue:local!picked,selectionSaveInto:local!picked,
        rows:a!forEach(local!items,a!gridRowLayout(id:fv!item.rank,contents:
          a!textField(value:fv!item.title,saveInto:fv!item.title)))),
      a!textField(label:"Contact",inputPurpose:"PHONE_NUMBER",required:true,value:local!phone,saveInto:local!phone),
      a!columnChartField(label:"Growth",allowImageDownload:true,allowLegendFiltering:false,
        series:{a!chartSeries(label:"Old",data:{1}),a!chartSeries(label:"New",data:{2})}),
      a!buttonWidget(label:"Review",validate:true)})""")
    assert x.status == 200, x.r
    grid = lambda: find(x.ui, labelled("Trees"))
    eq("editable grid options", [grid()[k] for k in ("allowRowReordering","rowOrderTooltip","rowOrderField")], [True,False,"rank"])
    eq("pick by identity", x.send("Trees",[2])[0], 200)
    eq("edit the second row", x.event(grid()["rows"][1]["contents"]["#id"],"Ash")[0], 200)
    eq("editing keeps the selected identity", (grid()["selectionValue"], [r["title"] for r in grid()["rowOrderData"]]), ([2],["Oak","Ash"]))
    chart = find(x.ui, labelled("Growth"))
    eq("chart options survive edits", (chart["allowImageDownload"],chart["allowLegendFiltering"]), (True,False))
    contact = find(x.ui, labelled("Contact"))
    eq("phone input purpose", contact["inputPurpose"], "PHONE_NUMBER")
    eq("review identifies the field in error", x.send("Review")[1]["problems"][0]["id"], contact["#id"])

    # The three rows in exercise_grid_parameters have distinct values in other.
    path = "/suite/api/studio/objects"
    obj = next(o for o in adm("GET",path)[1] if o["name"] == "XPA Batch")
    path += "/" + obj["uuid"]
    o = adm("GET",path)[1]
    field = next(f["uuid"] for f in o["data"]["fields"] if f["name"] == "other")
    code, r = adm("PUT",path,dict(version=o["version"],lists=dict(filters=[dict(name="Tone",label="Tone",field=field)])))
    assert code == 200, r
    g = Screen(adm,kind="preview",expression="""a!gridField(data:'recordType!XPA Batch',pageSize:1,
      showSearchBox:true,showManageFiltersMenu:false,userFilters:'recordType!XPA Batch.filters.Tone',
      searchFields:'recordType!XPA Batch.fields.memo',columns:a!gridColumn(value:fv!row['recordType!XPA Batch.fields.other']))""")
    assert g.status == 200, g.r
    eq("manage menu can be hidden",g.ui["showManageFiltersMenu"],False)
    fid = g.ui["filterChoices"][0]["id"]
    def apply(**opts):
        code, r = adm("POST","/suite/api/event",dict(screen=g.r["screen"],revision=g.r.get("revision",0),id=g.ui["#id"],grid=opts))
        assert code == 200, r
        g.r["revision"], g.ui = r["revision"], r["ui"]
        return g.ui["startIndex"], g.ui["totalCount"]
    eq("open a later page",apply(start=2),(2,3))
    eq("restore search and filter together",apply(search="red",filters={fid:["blue"]}),(1,1))
    eq("clear both in one event",apply(search="",filters={fid:[]}),(1,3))

def exercise_row_identity(adm, dee, sql, sql_one):
    section("Rows that move while someone works")
    studio = "/suite/api/studio/objects"
    def make(kind, name, **args):
        c, r = adm("POST",studio,dict(kind=kind,name=name,**args))
        assert c == 200, r
        return r["uuid"]
    def put(uid, **lists):
        o = adm("GET",studio+"/"+uid)[1]
        c, r = adm("PUT",studio+"/"+uid,dict(version=o["version"],lists=lists))
        assert c == 200, r
        return r
    def col(uid, i): return adm("GET",studio+"/"+uid)[1]["data"]["fields"][i]["uuid"]
    num = lambda n, **k: dict(name=n,type="Integer",**k)
    crate = make("recordType","RWX Crate",table="rwx_crate",fields=[num("id",key=True),num("rank"),dict(name="code",type="Text")])
    piece = make("recordType","RWX Piece",table="rwx_piece",fields=[num("id",key=True),num("count"),num("weight"),dict(name="crateCode",type="Text")])
    assert sql("insert into appdata.rwx_crate(id,rank,code) values (1,10,'a'),(2,20,'b'),(3,30,'c')")
    F = "recordType!RWX Crate.fields."

    # Two people: a row is added above the one whose link is pressed
    for name, body in [
        ("grid", f"""a!gridField(data:'recordType!RWX Crate',initialSorts:a!sortInfo('{F}rank',true),columns:a!gridColumn(label:"Pick",
            value:a!linkField(labelPosition:"COLLAPSED",links:a!dynamicLink(label:"Pick " & fv!row['{F}code'],saveInto:a!save(local!got,fv!identifier)))))"""),
        ("list", f"""a!forEach(items:a!queryRecordType('recordType!RWX Crate',pagingInfo:a!pagingInfo(1,10,a!sortInfo('{F}rank',true))),
            expression:a!linkField(links:a!dynamicLink(label:"Pick " & fv!item['{F}code'],saveInto:a!save(local!got,fv!identifier))))""")]:
        s = Screen(adm,kind="preview",expression="a!localVariables(local!got:null,{" + body + """,a!textField(label:"Got",readOnly:true,value:local!got)})""")
        assert s.status == 200, s.r
        link = find(s.ui,labelled("Pick b"))["#id"]
        assert sql("insert into appdata.rwx_crate(id,rank,code) values (9,1,'z')")
        c, r = s.event(link)
        eq(f"a {name} link stays with its record", (c,find(s.ui,labelled("Got"))["value"]), (200,2))
        assert sql("delete from appdata.rwx_crate where id=9")
        link = find(s.ui,labelled("Pick b"))["#id"]
        assert sql("delete from appdata.rwx_crate where id=2")
        check(f"a {name} link of a record that has gone does nothing", s.event(link)[0] != 200)
        assert sql("insert into appdata.rwx_crate(id,rank,code) values (2,20,'b')")

    # Moving rows of an editable grid saves the order
    s = Screen(adm,kind="preview",expression="""a!localVariables(local!rows:{a!map(n:1,t:"Ash"),a!map(n:2,t:"Elm"),a!map(n:3,t:"Oak")},local!picked:{2},{
      a!gridLayout(label:"Trees",allowRowReordering:true,rowOrderData:local!rows,rowOrderField:"n",selectable:true,selectionValue:local!picked,
        selectionSaveInto:local!picked,headerCells:a!gridLayoutHeaderCell(label:"Tree"),
        rows:a!forEach(local!rows,a!gridRowLayout(contents:a!textField(value:fv!item.t,saveInto:fv!item.t)))),
      a!textField(label:"Order",readOnly:true,value:joinarray(a!forEach(local!rows,fv!item.n & fv!item.t)," ") & "/" & joinarray(local!picked,","))})""")
    assert s.status == 200, s.r
    eq("a moved row is saved", (s.send("Trees",{"order":[2,0,1]})[0],find(s.ui,labelled("Order"))["value"]), (200,"1Oak 2Ash 3Elm/3"))
    for bad in ([0,1],[0,0,1],[0,1,3],[0,1,-1],["a",0,1]): eq(f"not an order: {bad}", s.send("Trees",{"order":bad})[0], 400)
    eq("and leaves the rows alone", find(s.ui,labelled("Order"))["value"], "1Oak 2Ash 3Elm/3")
    fixed = Screen(adm,kind="preview",expression="""a!gridLayout(label:"Trees",rows:a!gridRowLayout(contents:a!textField(value:"a")),rowOrderData:{a!map(n:1)},rowOrderField:"n")""")
    eq("only where moving is on", fixed.send("Trees",{"order":[0]})[0], 400)

    # Related rows saved through their parent
    total = dict(name="total",label="Total",type="Integer",custom=True,expr="rv!record['recordType!RWX Piece.fields.count'] * rv!record['recordType!RWX Piece.fields.weight']")
    fields = adm("GET",studio+"/"+piece)[1]["data"]["fields"]
    put(piece,fields=fields+[total])
    put(crate,relationships=[{"name":"pieces","type":"ONE_TO_MANY","target":piece,"from":col(crate,2),"to":col(piece,3)}])
    P = "recordType!RWX Piece.fields."
    def save(expr):
        s = Screen(adm,kind="preview",expression="a!buttonWidget(label:\"Save\",saveInto:a!writeRecords(records:"+expr+"))")
        assert s.status == 200, s.r
        c, r = s.send("Save")
        assert c == 200, r
    save(f"""'recordType!RWX Crate'('{F}id':1,'recordType!RWX Crate.relationships.pieces':{{
        'recordType!RWX Piece'('{P}id':1,'{P}count':2,'{P}weight':5),'recordType!RWX Piece'('{P}id':2,'{P}count':3,'{P}weight':5)}})""")
    pieces = lambda: sql_one("select string_agg(concat_ws(':',id,cratecode,cf_total),' ' order by id) from appdata.rwx_piece")
    eq("related rows get the stored link and their custom fields", pieces(), "1:a:10 2:a:15")
    save(f"""'recordType!RWX Crate'('{F}id':1,'{F}code':"a",'recordType!RWX Crate.relationships.pieces':'recordType!RWX Piece'('{P}id':1,'{P}count':4))""")
    eq("and they are worked out again on a later save", pieces(), "1:a:20 2:a:15")

    # Going back to an earlier formula works the rows out again
    o = adm("GET",studio+"/"+piece)[1]
    before = o["version"]
    put(piece,fields=fields+[{**total,"expr":total["expr"]+" + 1000"}])
    check("a new formula reaches the stored rows", until(lambda: pieces() == "1:a:1020 2:a:1015"), pieces())
    eq("go back a version", adm("POST",studio+"/"+piece+"/restore",dict(version=before))[0], 200)
    check("and so does the earlier one", until(lambda: pieces() == "1:a:20 2:a:15"), pieces())

    # Restoring a version can't put a portal back online
    c, r = dee("POST",studio,dict(kind="portal",name="RWX Door",url="rwx-door")); assert c == 200, r
    door = studio+"/"+r["uuid"]
    def state(client, **p): return client("PUT",door,dict(version=adm("GET",door)[1]["version"],portal=p))
    offline = adm("GET",door)[1]["version"]
    c, r = state(adm,serviceAccount="zed",published=True); eq("an administrator puts a portal online", c, 200)
    online = adm("GET",door)[1]["version"]
    eq("and takes it off again", state(adm,published=False)[0], 200)
    eq("a designer can't bring the online version back", dee("POST",door+"/restore",dict(version=online))[0], 403)
    eq("the portal stays offline", adm("GET",door)[1]["data"]["published"], False)
    eq("an offline version is fine", dee("POST",door+"/restore",dict(version=offline))[0], 200)
    eq("an administrator may bring it back", adm("POST",door+"/restore",dict(version=online))[0], 200)

    # A deleted store comes back only with tables its owner may still use
    fields = [num("id",key=True),dict(name="wage",type="Text")]
    make("recordType","RWX Pay",table="rwxpay",fields=fields)
    c, r = dee("POST","/suite/api/studio/apps",dict(name="RWX Workshop",prefix="RWXW",folders=False,groups=False)); assert c == 200, r
    shop = r["uuid"]
    def dee_make(kind, name, **args):
        c, r = dee("POST",studio,dict(kind=kind,name=name,app=shop,**args)); assert c == 200, r
        return r["uuid"]
    ty = dee_make("datatype","RWX_PAY",fields=[num("id",key=True)]); store = dee_make("dataStore","RWX Own")
    c, r = dee("PUT",studio+"/"+store,dict(version=1,lists=dict(entities=[dict(name="own",type=ty)])))
    if c == 200:
        eq("delete the store", dee("DELETE",studio+"/"+store)[0], 200)
        o = dee("GET",studio+"/"+ty)[1]
        c, r = dee("PUT",studio+"/"+ty,dict(version=o["version"],lists=dict(fields=o["data"]["fields"]+[dict(name="wage",type="Text")]))); check("its type may change", c == 200, r)
        eq("the store can't come back onto someone else's table", dee("POST","/suite/api/studio/deleted/"+store,{})[0], 403)
    else: eq("a store can't take someone else's table", c, 403)
    ty = dee_make("datatype","RWX_Shelf",fields=[num("id",key=True)]); store = dee_make("dataStore","RWX Shelves")
    eq("their own table is fine", dee("PUT",studio+"/"+store,dict(version=1,lists=dict(entities=[dict(name="shelves",type=ty)])))[0], 200)
    dee("DELETE",studio+"/"+store)
    o = dee("GET",studio+"/"+ty)[1]
    c, r = dee("PUT",studio+"/"+ty,dict(version=o["version"],lists=dict(fields=o["data"]["fields"]+[dict(name="room",type="Text")]))); assert c == 200, r
    c, r = dee("POST","/suite/api/studio/deleted/"+store,{}); eq("and comes back", c, 200)
    eq("with the columns its type has now", sql_one("select count(*) from information_schema.columns where table_schema='appdata' and table_name='rwx_shelf' and column_name='room'"), "1")

    # Name clashes show on inspection, before any script has changed the database
    cap = make("constant","RWX_CAP",type="Integer",value=["1"])
    package = adm.raw("GET","/suite/api/studio/export?ids="+cap)[1]
    o = adm("GET",studio+"/"+cap)[1]
    c, r = adm("PUT",studio+"/"+cap,dict(version=o["version"],change=dict(name="RWX_CAP_OLD"))); assert c == 200, r
    make("rule","RWX_CAP",expression="1")
    old = zipfile.ZipFile(io.BytesIO(package)); out = io.BytesIO()
    with zipfile.ZipFile(out,"w") as z:
        for k in old.namelist(): z.writestr(k, old.read(k))
    def outcome(kind, script):
        extra = dict(databaseScripts=[dict(fileName="01.sql",orderId="0")]) if script else {}
        c, r = adm.form(f"{DEP}/{kind}",{"name":"Clash","packageFileName":"p.zip",**extra},[("p.zip",out.getvalue())]+([("01.sql",b"create table appdata.rwx_early(id int)")] if script else []))
        assert c == 200, r
        return wait_for(adm,kind,r["uuid"])
    r = outcome("inspections",False)
    check("inspection reports the clash", "would have the same name" in json.dumps(r["summary"]["problems"]["errors"]), r)
    r = outcome("deployments",True)
    check("and the deployment leaves the database alone", r["status"] == "FAILED" and sql_one("select to_regclass('appdata.rwx_early') is null") == "t", r)

    # Large requests need a session first
    big = b'{"x":"' + b"a"*(3<<20) + b'"}'
    anon = Client(adm.node)
    def size(client, path, **h):
        try: return client.raw("POST",path,big,**h)[0]
        except OSError: return 413    # the server may close while the rest is still being sent
    for path in ("/suite/api/login","/suite/portal-api/none/event"): eq("signed out, a large request is refused: "+path, size(anon,path), 413)
    eq("or asks to sign in", size(anon,"/suite/api/event"), 401)
    eq("a made-up session doesn't help", size(anon,"/suite/api/event",cookie="papillon_session=none"), 401)
    eq("nor a made-up token", [size(anon,p,authorization=h) for p, h in (("/suite/webapi/none","Bearer none"),("/suite/webapi/none","Basic bm9uZTpub25l"),("/suite/scim/v2/Users","Bearer none"))], [401]*3)
    check("someone signed in may send one", size(adm,"/suite/api/studio/test") not in (413,401))

def exercise_pressure():
    section("Uploads under pressure")
    # Own database and web node: neither the trigger nor a stopped process affects other tests.
    assert sql("create database pressure")
    node = Node("pressure", "pressure", **{"db.pool":4, "upload.max-mb":1, "node.roles":"web"})
    assert node.configure().returncode == 0
    def start():
        result = node.cli("start")
        assert result.returncode == 0, result.stderr
    def query(q): return sql_one(q, "pressure")
    def snapshot():
        state = query(f"""select count(*), (select state->'#descriptions' from pp_ui where id='{screen.r["screen"]}')
                          from pp_document""")
        assert "|" in state, state
        return state
    def upload(*names, size=1, scope=""):
        body = b"".join(b'--up\r\nContent-Disposition: form-data; name="file"; filename="' +
                        n.encode() + b'.txt"\r\n\r\n' + b'x'*size + b'\r\n' for n in names)
        return adm("POST", "/suite/api/documents" + scope, body + b"--up--\r\n",
                   content_type="multipart/form-data; boundary=up")
    def recovery():
        status, docs = upload("left", "right")
        assert status == 200 and [d["name"] for d in docs] == ["left.txt", "right.txt"], docs
        eq("both files can be read after recovery", [adm.raw("GET","/suite/api/documents/"+d["id"])[1] for d in docs], [b"x",b"x"])
    locks = """from pg_locks where locktype='advisory' and objid=987654 and granted
               and database=(select oid from pg_database where datname=current_database())"""
    def held(n): return until(lambda: query("select count(*) " + locks) == str(n), 8)
    try:
        start()
        assert node.cli("user","add","admin","--role","admin","--password-stdin",stdin="pressure test pw 4\n").returncode == 0
        adm = Client(node, "admin", "pressure test pw 4")
        screen = Screen(adm,kind="preview",expression='a!fileUploadField(label:"Slip")')
        scope = "?screen=" + screen.r["screen"] + "&field=" + enc(find(screen.ui, labelled("Slip"))["#id"])
        # Signal disk_full without consuming storage. Set a real statement timeout on the
        # transaction's next statement. The advisory lock identifies our own blocked uploads.
        result = psql("""create function test_pressure() returns trigger language plpgsql as $$begin
            if new.name='full' then raise exception 'private path' using errcode='53100'; end if;
            if new.name='timed' then perform set_config('statement_timeout','200ms',true); end if;
            if new.name='slow' then perform pg_sleep(2); end if;
            if new.name in ('hold','crash') then
                perform pg_advisory_xact_lock_shared(987654);
                perform pg_sleep(case when new.name='hold' then 25 else 3 end);
            end if;
            return new; end$$;
            create trigger pressure before insert on pp_document for each row execute function test_pressure()""","pressure")
        assert result.returncode == 0, result.stderr
        eq("the limit includes both files but not multipart headers", upload("left","right",size=524288)[0], 200)
        for names, size, code, reason in [(("one","full"),1,507,"disk space"), (("timed","slow"),1,500,"timed out"),
                                           (("one","two"),524289,413,"1 MiB"), (("huge",),2200000,413,"1 MiB"),
                                           (("tiny",)*129,1,413,"128 fields")]:
            before = snapshot()
            status, body = upload(*names, size=size, scope=scope)
            check("explains "+reason, status == code and reason in body["error"] and "private path" not in str(body), (status,body))
            eq("no partial documents or pending descriptions", snapshot(), before)
            recovery()
        before = snapshot()
        with ThreadPoolExecutor(8) as pool:
            blocked = [pool.submit(upload,"hold") for _ in range(4)]
            try:
                assert held(4)
                replies = list(pool.map(lambda _: upload("waiting"), range(4)))
                check("busy node asks for a retry", all(c == 503 and "connection" in r["error"] and "try again" in r["error"] for c,r in replies), replies)
            finally:
                query("select pg_cancel_backend(pid) " + locks)
            eq("cancelled writes fail", [job.result()[0] for job in blocked], [500]*4)
            eq("busy and cancelled requests save nothing", snapshot(), before)
            recovery()
            before = snapshot()
            interrupted = pool.submit(upload,"one","crash",scope=scope)
            assert held(1)
            os.kill(node.pid(), signal.SIGKILL)
            check("the connection drops mid-upload", isinstance(interrupted.exception(), OSError))
            assert held(0)
            start()
            eq("a replacement node sees neither file nor description", snapshot(), before)
            recovery()
        log = (node.home/"logs/server.log").read_text()
        for cause in ("No database connection available","53100","57014","exceeded the upload","Previous node left a PID"):
            eq("one log entry for "+cause, log.count(cause), 1)
    finally:
        node.cli("stop")

def exercise_late_answers(adm):
    section("Late answers while editing a form")
    screen = Screen(adm, kind="preview", expression="""a!localVariables(local!name:"",local!changes:0,{
      a!textField(label:"Name",value:local!name,saveInto:{local!name,a!save(local!changes,local!changes+1)}),
      a!textField(label:"Changes",value:local!changes,readOnly:true())})""")
    assert screen.status == 200, screen.r
    first = dict(screen=screen.r["screen"], id=find(screen.ui, labelled("Name"))["#id"],
                 revision=0, key="edit1", value="Ada")
    def send(event):
        code, reply = adm("POST", "/suite/api/event", event)
        assert code == 200, reply
        return (reply["revision"], *(find(reply["ui"], labelled(label))["value"] for label in ("Name", "Changes")))
    eq("the first edit commits", send(first), (1, "Ada", 1))
    eq("retrying a lost answer runs the save once", send(first), (1, "Ada", 1))
    eq("the next edit advances the screen", send(dict(first, revision=1, key="edit2", value="Ada B")), (2, "Ada B", 2))
    eq("a late retry based on an older revision is refused", adm("POST", "/suite/api/event", first)[0], 409)
    eq("the newer text survives the stale request", send(dict(first, revision=1, key="edit2", value="Ada B")), (2, "Ada B", 2))

def exercise_hidden_folder(adm, dee, sql):
    section("Recursive document visibility")
    # Only the first 64 folders inherit access. Even an upload owned by
    # the caller must not appear through an inaccessible subfolder.
    assert sql("""insert into pp_folder(id,name,parent,created_by)
        select 'deep-'||i, 'Shelf', case when i>1 then 'deep-'||(i-1) end,
               case when i=1 then 'dee' else 'admin' end from generate_series(1,65)i;
        insert into pp_object(uuid,kind,name,parent,path,xml,data) values
        ('deep-denied','documentFolder','Restricted','deep-1','restricted.xml','','{"roles":{"viewer":{"users":["admin"]}}}');
        insert into pp_document(id,name,size,folder,bytes,created_by) values
        ('deep-owned','Owned',0,'deep-denied','','dee'),
        ('deep-open','Open',0,'deep-64','','dee'),('deep-hidden','Hidden',0,'deep-65','','dee'),
        ('deep-private','Private',0,'deep-64','','admin')""")
    def files(root,who=dee):
        expr = f'getdocumentinternalidsfromfolder(tofolder("deep-{root}"),true)'
        return who("POST","/suite/api/studio/test",dict(expression=expr))[1]["value"]
    eq("the restricted folder has an upload", files("denied",adm), ["deep-owned"])
    eq("an explicit folder restriction hides even the caller's file",files("denied"),[])
    eq("only the accessible upload appears", files(1), ["deep-open"])
    eq("a hidden subfolder stays hidden", files(65), [])
    listing = 'length(getsubfoldersfromfolder(tofolder("deep-1"),true))'
    eq("folder picker stops before the hidden child", dee("POST","/suite/api/studio/test",dict(expression=listing))[1]["value"], 63)
    assert sql("update pp_object set deleted=true,rev=nextval('pp_rev') where uuid='deep-denied'; delete from pp_document where id in ('deep-open','deep-hidden','deep-private','deep-owned'); delete from pp_folder where id in (select 'deep-'||i from generate_series(1,65)i)")

def exercise_limits(adm, dee, sql, year, ids):
    section("Function result limits and pooled sessions")
    assert sql("""
        create function appdata.bulk_rows(n int) returns table(payload text) language sql stable as $$
            select repeat('x',1048576) from generate_series(1,n) $$;
        create function appdata.bulk_json(n int) returns table(payload text, extra point) language sql stable as $$
            select repeat('x',1048576),point(1,2) from generate_series(1,n) $$;
        create procedure appdata.change_session(in fail boolean, out clean boolean) language plpgsql as $$
        begin
            clean := current_setting('application_name') <> 'leftover' and current_setting('statement_timeout') <> '7s';
            perform set_config('application_name','leftover',false);
            perform set_config('statement_timeout','7s',false);
            if fail then raise exception 'oops'; end if;
        end $$;
    """)
    for name in ["bulk_rows","bulk_json"]:
        expr = f'a!executeStoredProcedureForQuery(dataSource:"appdata",procedureName:"{name}",inputs:a!storedProcedureInput("n",8)).error'
        eq(name+" counts all eight encoded rows",adm("POST","/suite/api/studio/test",dict(expression=expr))[1].get("value"),
           "Stored function results exceed 8 MiB")
    for fail in ["false","false","true","false"]:
        screen = Screen(adm,kind="preview",expression=f"""a!localVariables(local!result,
            {{a!buttonWidget(label:"Run",saveInto:a!executeStoredProcedureOnSave(dataSource:"appdata",
                procedureName:"change_session",inputs:a!storedProcedureInput("fail",{fail}),
                onSuccess:a!save(local!result,if(fv!parameters.clean,"clean","dirty")),
                onError:a!save(local!result,fv!errorMessage))),
              a!textField(label:"Result",readOnly:true,value:local!result)}})""")
        assert screen.send("Run")[0]==200
        eq("session after checkout",find(screen.ui,labelled("Result"))["value"],
           "Stored procedure execution failed" if fail=="true" else "clean")
    assert sql("drop function appdata.bulk_rows,appdata.bulk_json; drop procedure appdata.change_session")

    section("Current values at the calculation limit")
    assert sql(f"""insert into appdata.rtc_item(id,box,delta,cf_stamp,cf_risky)
        select g,9,g,0,{year} from generate_series(4,40000) g""")
    stamp = "'recordType!RTC Item.fields.stamp'"
    key = "'recordType!RTC Item.fields.id'"
    page = f"pagingInfo:a!pagingInfo(1,2,a!sortInfo({stamp},false))"
    start = time.monotonic()
    eq("filter and sort use the current stamp",ids(adm,"Item",f'filters:a!queryFilter({stamp},">",{year+39997}),'+page),[40000,39999])
    total = f"""a!queryRecordType(recordType:'recordType!RTC Item',fields:a!aggregationFields(
        measures:a!measure(function:"SUM",field:{stamp},alias:"s")),pagingInfo:a!pagingInfo(1,1)).data.s"""
    eq("total uses all current stamps",adm("POST","/suite/api/studio/test",dict(expression=total))[1].get("value"),
       [40000*year + 40000*40001//2])
    # Check row security at the candidate limit, including a sort in the same query.
    assert sql(f"""insert into appdata.rtc_item(id,box,delta,cf_stamp,cf_risky)
        select g,9,g,0,{year} from generate_series(40001,100000) g""")
    eq("failed row stays hidden at the limit",ids(dee,"Item",f"pagingInfo:a!pagingInfo(1,4,a!sortInfo({key},true))"),[1,2,4,5])
    eq("row rule and live sort together",ids(dee,"Item",page),[100000,99999])
    print(f"  up to 100,000 records, four queries in {time.monotonic()-start:.2f}s")
    assert sql(f"insert into appdata.rtc_item(id,box,delta,cf_stamp,cf_risky) values(100001,9,100001,0,{year})")
    terms = f'{{a!queryFilter({stamp},">",{year}),a!queryFilter({key},">=",100000)}}'
    for who in [adm,dee]:
        eq("stored conjunct narrows before calculation",ids(who,"Item",f'filters:a!queryLogicalExpression(operator:"AND",filters:{terms}),'+page),
           [100001,100000])
    eq("above the limit an ordinary filter keeps its snapshot fallback",
       ids(adm,"Item",f'filters:a!queryFilter({stamp},">",{year+99997}),'+page),[])
    for op in ["OR","NAND"]:
        expr = f"""a!queryRecordType(recordType:'recordType!RTC Item',
            filters:a!queryLogicalExpression(operator:"{op}",filters:{terms}),{page}).data.id"""
        r = dee("POST","/suite/api/studio/test",dict(expression=expr))[1]
        check("a mixed "+op+" cannot narrow the rule","limited to 100000 records" in json.dumps(r),r)

def exercise_live_fields(adm, dee, made, sql, sql_one):
    import xml.etree.ElementTree as ET
    section("Read-time fields in relationships, row rules and downloads")
    studio = "/suite/api/studio/"
    key = dict(name="id",type="Integer",key=True)
    box = made("RTC Box","rtc_box",[key])
    item = made("RTC Item","rtc_item",[key,dict(name="box",type="Integer"),dict(name="delta",type="Integer")])
    def update(obj, **lists):
        path = studio+"objects/"+obj["uuid"]
        c,r = adm("PUT",path,dict(version=adm("GET",path)[1]["version"],lists=lists))
        assert c == 200,r
    update(box,relationships=[{"name":"items","type":"ONE_TO_MANY","target":item["uuid"],
        "from":box["data"]["fields"][0]["uuid"],"to":item["data"]["fields"][1]["uuid"]}])
    live = dict(name="stamp",type="Integer",custom=True,expr="year(today()) + rv!record['recordType!RTC Item.fields.delta']")
    update(item,fields=item["data"]["fields"]+[live])
    year = time.gmtime().tm_year
    assert sql("insert into appdata.rtc_box values(1),(2); insert into appdata.rtc_item(id,box,delta) values (1,1,1),(2,2,2)")
    field = "'recordType!RTC Item.fields.stamp'"
    related = "'recordType!RTC Box.relationships.items.fields.stamp'"
    def ids(who, name, extra):
        expr = f"a!queryRecordType(recordType:'recordType!RTC {name}',{extra}).data.id"
        # A debug build beside other builds can need more than the 15 seconds. Refusing is right then, so ask again
        for _ in range(4):
            r = who("POST",studio+"test",dict(expression=expr))[1]
            if "took longer than" not in str(r.get("error")): break
        return r.get("value")
    def stale():
        # Publishing fields queues a backfill. Let it finish before simulating an old snapshot.
        assert until(lambda: sql_one(f"select count(*) from pp_job where kind='recalc' and payload->>'recordType'='{item['uuid']}'")=="0")
        assert sql(f"update appdata.rtc_item set cf_stamp={year}+3-id")
    stale()
    eq("filter parents by current child",ids(adm,"Box",f'filters:a!queryFilter({related},"=",{year+2}),pagingInfo:a!pagingInfo(1,5)'),[2])
    eq("order parents by current child",ids(adm,"Box",f'pagingInfo:a!pagingInfo(1,5,a!sortInfo({related},false))'),[2,1])
    total = dict(name="total",type="Integer",custom=True,expr=f'a!measure(function:"SUM",field:{related})')
    update(box,fields=box["data"]["fields"]+[total])
    stale()
    by_total = "pagingInfo:a!pagingInfo(1,5,a!sortInfo('recordType!RTC Box.fields.total',false))"
    eq("sort by a sum of current child values",ids(adm,"Box",by_total),[2,1])
    totals = "a!queryRecordType(recordType:'recordType!RTC Box',pagingInfo:a!pagingInfo(1,5,a!sortInfo('recordType!RTC Box.fields.id',true))).data.total"
    eq("project a sum of current child values",adm("POST",studio+"test",dict(expression=totals))[1].get("value"),[year+1,year+2])
    update(box,fields=box["data"]["fields"])
    path = studio+"objects/"+item["uuid"]
    grid = f"""a!gridField(data:'recordType!RTC Item',columns:{{a!gridColumn(label:"Stamp",value:fv!row[{field}])}})"""
    c,r = adm("PUT",path,dict(version=adm("GET",path)[1]["version"],change=dict(fields=dict(listViewTemplateExpr=grid))))
    assert c == 200,r
    update(item,rowSecurity=[dict(everyone=True,expr=f'a!queryFilter({field},"=",{year+2})')])
    stale()
    eq("row rule uses current values",ids(dee,"Item","pagingInfo:a!pagingInfo(1,5)"),[2])
    eq("row rule also applies through the relationship",ids(dee,"Box",f'filters:a!queryFilter({related},"not null"),pagingInfo:a!pagingInfo(1,5)'),[2])
    x = Screen(dee,kind="preview",expression=f"""a!gridField(data:'recordType!RTC Item',showExportButton:true,pageSize:1,
        columns:{{a!gridColumn(label:"Stamp",value:fv!row[{field}])}})""")
    url = "/suite/api/grids/export?screen="+enc(x.r["screen"])+"&id="+enc(x.ui["#id"])
    expected = [["Stamp"],[str(year+2)]]
    eq("CSV uses current visible rows",list(csv.reader(io.StringIO(dee.raw("GET",url)[1].decode("utf-8-sig")))),expected)
    with zipfile.ZipFile(io.BytesIO(dee.raw("GET",url+"&format=xlsx")[1])) as book:
        sheet = ET.fromstring(book.read("xl/worksheets/sheet1.xml"))
        eq("Excel uses current visible rows",[[c.findtext(".//{*}t") for c in row] for row in sheet.findall(".//{*}row")],expected)
    listing = Screen(dee,kind="recordList",type=item["uuid"])
    record_url = f"/suite/api/records/{item['uuid']}/export?screen={listing.r['screen']}"
    exported = list(csv.reader(io.StringIO(dee.raw("GET",record_url)[1].decode("utf-8-sig"))))
    eq("record list CSV has the visible current value",exported,expected)
    with zipfile.ZipFile(io.BytesIO(dee.raw("GET",record_url+"&format=xlsx")[1])) as book:
        sheet = ET.fromstring(book.read("xl/worksheets/sheet1.xml"))
        eq("record list Excel agrees with CSV",[[c.findtext(".//{*}t") for c in row] for row in sheet.findall(".//{*}row")],exported)
    eq("downloads leave snapshots intact",sql_one("select cf_stamp from appdata.rtc_item where id=2"),str(year+1))
    group = adm("POST",studio+"objects",dict(kind="group",name="RTC Auditors"))[1]["uuid"]
    update(item,fieldSecurity={item["data"]["fields"][2]["uuid"]:[group]})
    stale()
    eq("row rule can still use its own hidden input",ids(dee,"Item","pagingInfo:a!pagingInfo(1,5)"),[2])
    eq("a filter cannot probe the hidden field",ids(dee,"Item",f'filters:a!queryFilter({field},"=",{year+1}),pagingInfo:a!pagingInfo(1,5)'),[2])
    rows = dee("POST",studio+"test",dict(expression="a!queryRecordType(recordType:'recordType!RTC Item',pagingInfo:a!pagingInfo(1,5)).data"))[1]["value"]
    check("hidden inputs and their calculations stay hidden", all("delta" not in r and "stamp" not in r for r in rows), rows)
    update(item,fieldSecurity={})
    stamp = next(f for f in adm("GET",studio+"objects/"+item["uuid"])[1]["data"]["fields"] if f["name"]=="stamp")
    update(box,relationships=[{"name":"dated","type":"ONE_TO_MANY","target":item["uuid"],
        "from":box["data"]["fields"][0]["uuid"],"to":stamp["uuid"]}])
    assert sql(f"insert into appdata.rtc_box values({year+1}),({year+2})")
    stale()
    dated = "'recordType!RTC Box.relationships.dated.fields.id'"
    eq("join by a calculated field",ids(adm,"Box",f'filters:a!queryFilter({dated},"=",2),pagingInfo:a!pagingInfo(1,5)'),[year+2])
    expr = f"a!queryRecordByIdentifier(recordType:'recordType!RTC Box',identifier:{year+2},fields:{{{dated}}}).dated.id"
    eq("attached children use the same key", adm("POST",studio+"test",dict(expression=expr))[1].get("value"), [2])

    # What a rule can't be sure of stays hidden
    ready = lambda uid: until(lambda: sql_one(f"select count(*) from pp_job where kind='recalc' and payload->>'recordType'='{uid}'")=="0")
    F, B = "recordType!RTC Item.fields.", "recordType!RTC Box."
    nested = "a!forEach({0,1},{fv!item*2+1,fv!item*2+2})"
    ids_of = lambda who, name, op, v: ids(who,name,f"filters:a!queryFilter('recordType!RTC {name}.fields.id',\"{op}\",{v}),pagingInfo:a!pagingInfo(1,5,a!sortInfo('recordType!RTC {name}.fields.id',true))")
    eq("a loop in a loop gives one list of values to leave out", (ids_of(adm,"Item","not in",nested),ids_of(adm,"Item","in",nested)), ([],[1,2]))
    risky = dict(name="risky",type="Integer",custom=True,expr=f"if(rv!record['{F}delta']=3,error(\"no\"),year(today()))")
    update(item,rowSecurity=[],fields=item["data"]["fields"]+[live,risky]); assert ready(item["uuid"])
    update(item,rowSecurity=[dict(everyone=True,expr=f"a!queryFilter('{F}risky',\"=\",{year})")]); assert ready(item["uuid"])
    assert sql(f"insert into appdata.rtc_item(id,box,delta) values (3,1,3); update appdata.rtc_item set cf_risky={year}")
    every = "pagingInfo:a!pagingInfo(1,5,a!sortInfo('%s',true))"
    eq("a row whose value fails is hidden, whatever was saved", ids(dee,"Item",every % (F+"id")), [1,2])
    exercise_limits(adm, dee, sql, year, ids)
    r = dee("POST",studio+"test",dict(expression="a!queryRecordType(recordType:'recordType!RTC Item',pagingInfo:a!pagingInfo(1,5)).data.id"))[1]
    check("too many rows to work out are refused with a reason", "limited to 100000 records" in json.dumps(r), r)
    update(item,events=True)
    changed = lambda n: Screen(dee,kind="preview",expression=f"a!eventHistoryListField(recordType:'recordType!RTC Item',recordIdentifier:{n})").ui
    assert sql_one(f"select count(*) from appdata.rtc_item where id=100001") == "1"
    check("history works out its own record only", "events" in changed(100001) and not changed(100001).get("unavailable"), changed(100001))
    eq("a filter brings them within reach", ids_of(dee,"Item","in","{1,3,10}"), [1,10])
    assert sql("delete from appdata.rtc_item where id>=4")
    found = [f["text"] for f in adm("GET",studio+"health")[1]["findings"] if f["uuid"]==item["uuid"]]
    check("Design Guidance warns before that happens", any("uses risky" in t for t in found), found)
    now = adm("GET",studio+"objects/"+item["uuid"])[1]["data"]["fields"]
    link = dict(type="ONE_TO_MANY",target=item["uuid"]); at = {f["name"]:f["uuid"] for f in now}; me = box["data"]["fields"][0]["uuid"]
    update(item,rowSecurity=[])
    update(box,relationships=[dict(name="items",**link,**{"from":me,"to":at["box"]})],rowSecurity=[dict(everyone=True,expr=f"a!queryFilter('{B}relationships.items.fields.risky',\"<>\",0)")])
    r = dee("POST",studio+"test",dict(expression="a!queryRecordType(recordType:'recordType!RTC Box',pagingInfo:a!pagingInfo(1,5)).data.id"))[1]
    check("a related row whose value fails stops the rule", "row rule" in json.dumps(r), r)
    assert sql("delete from appdata.rtc_item where id=3")
    r = ids(dee,"Box",every % (B+"fields.id")); check("and it works without that row", isinstance(r,list) and 1 in r and 2 in r, r)
    count = dict(name="held",type="Integer",custom=True,expr=f"a!measure(function:\"COUNT\",field:'{B}relationships.items.fields.id')")
    full = dict(name="full",type="Text",custom=True,expr=f"if(and(year(today())>1,rv!record['{B}fields.held']>0),\"Full\",\"Empty\")")
    update(box,rowSecurity=[],fields=box["data"]["fields"]+[count,full]); ready(box["uuid"])
    eq("a field that counts related records keeps the count in filters", ids(dee,"Box",f"filters:a!queryFilter('{B}fields.full',\"=\",\"Full\"),"+every % (B+"fields.id")), [1,2])

    staff = made("RTC Staff","rtc_staff",[key,dict(name="boss",type="Integer")])
    at = [f["uuid"] for f in staff["data"]["fields"]]; S = "recordType!RTC Staff."
    update(staff,relationships=[{"name":"team","type":"ONE_TO_MANY","target":staff["uuid"],"from":at[0],"to":at[1]}])
    update(staff,fields=staff["data"]["fields"]+[dict(name="thisYear",type="Integer",custom=True,expr="year(today())"),
        dict(name="reports",type="Integer",custom=True,expr=f"a!measure(function:\"COUNT\",field:'{S}relationships.team.fields.id')")]); ready(staff["uuid"])
    update(staff,rowSecurity=[dict(everyone=True,expr=f"a!queryFilter('{S}fields.thisYear',\"=\",{year})")]); ready(staff["uuid"])
    assert sql("insert into appdata.rtc_staff(id,boss) values (1,null),(2,1),(3,1)")
    def reports(extra): return dee("POST",studio+"test",dict(expression=f"a!queryRecordType(recordType:'recordType!RTC Staff',{extra}).data.reports"))[1].get("value")
    one = f"filters:a!queryFilter('{S}fields.id',\"=\",1),pagingInfo:a!pagingInfo(1,5"
    eq("a count of the same record type doesn't depend on the filter", (reports("pagingInfo:a!pagingInfo(1,1)"),reports(one+")")), ([2],[2]))
    eq("nor when sorted by it", reports(one+f",a!sortInfo('{S}fields.reports',false))"), [2])

def styled_book(adm, fmt="00000", formula="Sales!A2+1", validation="Prices", accent="123456", face="First"):
    book = io.BytesIO()
    with zipfile.ZipFile(book,"w",zipfile.ZIP_DEFLATED) as z:
        z.writestr("xl/workbook.xml", '<workbook xmlns:r="urn:r"><sheets><sheet name="Sales" r:id="a"/></sheets><definedNames><definedName name="Prices">Sales!$A$2</definedName><definedName name="Lost">Absent!A1</definedName></definedNames></workbook>')
        z.writestr("xl/_rels/workbook.xml.rels", '<Relationships><Relationship Id="a" Target="worksheets/sheet1.xml"/><Relationship Id="t" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme" Target="theme/theme1.xml"/></Relationships>')
        colors = "".join(f'<a:{slot}><a:srgbClr val="{accent if slot == "accent1" else "777777"}"/></a:{slot}>' for slot in
            "dk1 lt1 dk2 lt2 accent1 accent2 accent3 accent4 accent5 accent6 hlink folHlink".split())
        z.writestr("xl/theme/theme1.xml", f"""<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:themeElements>
            <a:clrScheme name="Colors">{colors}</a:clrScheme><a:fontScheme name="Faces"><a:majorFont><a:latin typeface="Heading"/></a:majorFont>
            <a:minorFont><a:latin typeface="{face}"/></a:minorFont></a:fontScheme><a:fmtScheme name="Test"/></a:themeElements></a:theme>""")
        z.writestr("xl/styles.xml", f"""<styleSheet><numFmts><numFmt numFmtId="164" formatCode="{fmt}"/>
            <numFmt numFmtId="165" formatCode="dd-mmm-yyyy"/></numFmts><fonts><font><b/><color theme="4" tint="-0.5"/><scheme val="minor"/></font></fonts>
            <cellXfs><xf/><xf fontId="0" numFmtId="164"><alignment horizontal="right"/></xf><xf numFmtId="165"/></cellXfs><dxfs count="1"><dxf><font><b/></font></dxf></dxfs></styleSheet>""")
        z.writestr("xl/worksheets/sheet1.xml", """<worksheet><cols><col min="1" max="2" width="23" customWidth="1"/></cols>
            <sheetData><row><c t="inlineStr"><is><t>{{title}}</t></is></c></row>
            <row><c s="1"><v>37</v></c><c s="2"><v>45292</v></c><c><f>"""+formula+"""</f><v>38</v></c></row>
            </sheetData><conditionalFormatting sqref="A2"><cfRule type="expression" priority="1" dxfId="0"><formula>Sales!A2=Prices</formula></cfRule></conditionalFormatting>
            <dataValidations count="2"><dataValidation type="list" sqref="A3"><formula1>"""+validation+"""</formula1></dataValidation>
            <dataValidation type="list" sqref="A4"><formula1>Lost</formula1></dataValidation></dataValidations></worksheet>""")
    return 'todocument("'+adm.upload("styles.xlsx",book.getvalue())+'")'

def exercise_excel_styles(adm, plugin_step, sql, sql_one):
    import xml.etree.ElementTree as ET
    section("Style indices, formulas and Excel templates")
    template = styled_book(adm)
    params = dict(Template=template,Data='a!map(title:"=5+2")',Documents="{"+styled_book(adm,"0.00",accent="0080FF",face="Second")+"}",Name='"Styled"')
    run = plugin_step("MergeExcelDocuments",params)
    assert run["status"]=="completed",run
    doc = sql_one("select id from pp_document where name='Styled'")
    with zipfile.ZipFile(io.BytesIO(adm.raw("GET","/suite/api/documents/"+doc)[1])) as archive:
        parse = lambda part: ET.fromstring(archive.read("xl/"+part+".xml"))
        eq("Excel recalculates on open",parse("workbook").find("{*}calcPr").get("fullCalcOnLoad"),"1")
        names = [(n.get("name"),n.text) for n in parse("workbook").findall(".//{*}definedName")]
        eq("only local ranges survive and follow the sheets",names,[("Prices","Sales!$A$2"),("Prices_2","'Sales (2)'!$A$2")])
        styles = parse("styles")
        eq("template theme travels with workbook",parse("theme/theme1").find(".//{*}minorFont/{*}latin").get("typeface"),"First")
        eq("differential formats",len(styles.find("{*}dxfs")),2)
        for i,fmt,formula in [(1,"00000","Sales!A2+1"),(2,"0.00","'Sales (2)'!A2+1")]:
            sheet = parse(f"worksheets/sheet{i}")
            name, ref = names[i-1]
            rule = sheet.find(".//{*}cfRule")
            eq("conditional format follows sheet and name",(rule.get("dxfId"),rule.findtext("{*}formula")),(str(i-1),ref.replace("$","")+"="+name))
            validations = sheet.find("{*}dataValidations")
            eq("validation count and list",(validations.get("count"),len(validations),validations.findtext(".//{*}formula1")),("1",1,name))
            preview = adm("GET",f"/suite/api/documents/{doc}?preview=sheet&tab={i-1}")[1]
            eq("preview keeps cached results",preview["rows"][1][2],"38")
            check("preview explains dropped references","omitted" in preview.get("warning",""))
            eq("column width",sheet.find(".//{*}col").get("width"),"23")
            eq("local formula follows renamed sheet",sheet.findtext(".//{*}f"),formula)
            cell = sheet.find(".//{*}c[@r='A2']")
            xf = styles.find("{*}cellXfs")[int(cell.get("s"))]
            font = styles.find("{*}fonts")[int(xf.get("fontId"))]
            check("bold cell",font.find("{*}b") is not None)
            if i == 1:
                eq("template font keeps its scheme",font.find("{*}scheme").get("val"),"minor")
                eq("template color stays live",font.find("{*}color").attrib,dict(theme="4",tint="-0.5"))
            else:
                eq("later theme tint becomes RGB",font.find("{*}color").attrib,dict(rgb="FF004080"))
                eq("later font uses its own face",font.find("{*}name").get("val"),"Second")
                check("first scheme cannot override later face",font.find("{*}scheme") is None)
            eq("alignment",xf.find("{*}alignment").get("horizontal"),"right")
            eq("style resolves to its own code",styles.find(".//{*}numFmt[@numFmtId='"+xf.get("numFmtId")+"']").get("formatCode"),fmt)
        eq("template inputs stay text",parse("worksheets/sheet1").findtext(".//{*}t"),"=5+2")
    fallback = plugin_step("MergeExcelDocuments",dict(Template=styled_book(adm,accent="broken"),Name='"Fallback"'))
    eq("bad theme still merges",fallback["status"],"completed")
    doc = sql_one("select id from pp_document where name='Fallback'")
    warning = adm("GET",f"/suite/api/documents/{doc}?preview=sheet")[1]["warning"]
    check("theme and omission notices both survive","default Office theme" in warning and "omitted" in warning)
    bad = plugin_step("MergeExcelDocuments",dict(Template=styled_book(adm,formula="[Other.xlsx]Sales!A2"),Name='"Rejected"'))
    eq("external reference refused",bad["status"],"paused")
    bad = plugin_step("MergeExcelDocuments",dict(Template=styled_book(adm,validation="Absent!A1+_xlfn.IMAGE(A1)"),Name='"Rejected validation"'))
    eq("unsafe validation refused even with missing sheet",bad["status"],"paused")
    assert sql("create table appdata.wr_excel(id integer primary key, code text, stamp text)")
    run = plugin_step("ImportExceltoDB",dict(Document=template,StartRow="1",TableName='"wr_excel"',Columns='{"code","stamp","id"}'))
    assert run["status"]=="completed",run
    eq("custom number and date formats in text columns",sql_one("select code,stamp,id from appdata.wr_excel"),"00037|01-Jan-2024|38")

def exercise_mapped_excel(adm, plugin_step, sql, sql_one):
    section("Import a workbook by header name")
    assert sql("create table appdata.rtc_hours(id integer primary key, shift_date date, starts time, fraction numeric, approved boolean)")
    def load(flag, mapping='a!map(Code:"id",Day:"shift_date",Clock:"starts",Share:"fraction",Ready:"approved")'):
        book = io.BytesIO()
        with zipfile.ZipFile(book,"w",zipfile.ZIP_DEFLATED) as z:
            z.writestr("xl/workbook.xml", '<workbook xmlns:r="urn:rels"><sheets><sheet name="Hours" r:id="r1"/></sheets></workbook>')
            z.writestr("xl/_rels/workbook.xml.rels", '<Relationships><Relationship Id="r1" Target="worksheets/sheet1.xml"/></Relationships>')
            def row(values):
                return "<row>"+"".join(f'<c t="str"><v>{v}</v></c>' if isinstance(v,str) else f'<c><v>{v}</v></c>' for v in values)+"</row>"
            z.writestr("xl/worksheets/sheet1.xml","<worksheet><sheetData>"+row(["Times"])+
                row(["Ignore"," Ready ","Share","Day","Clock","code"])+
                row(["note","Yes","12.5%",45292,0.25,11])+row(["note",flag,0.75,45293,0.5,12])+"</sheetData></worksheet>")
        doc = adm.upload("hours.xlsx",book.getvalue())
        return plugin_step("ImportExceltoDB",dict(Document=f'todocument("{doc}")',TableName='"rtc_hours"',StartRow="1",ColumnMapping=mapping))
    bad = load("later")
    check("bad value reports sheet coordinates",bad["status"]=="paused" and "Row 4, column 2 (approved)" in str(bad),bad)
    eq("no partial import",sql_one("select count(*) from appdata.rtc_hours"),"0")
    eq("missing header rejected",load("no",'a!map(Absent:"id")')["status"],"paused")
    again = load("no",'a!map(Code:"id",Share:"ID")')
    check("two sources cannot overwrite the same column",again["status"]=="paused" and "duplicate import column" in str(again),again)
    run = load("no")
    check("named import completes",run["status"]=="completed",run)
    duplicate = load("no")
    check("duplicate key reports the mapped column",duplicate["status"]=="paused" and "Row 3, column 6 (id)" in str(duplicate),duplicate)
    eq("typed dates, times, fractions and flags",sql_one("select id,shift_date,starts,fraction::float8,approved from appdata.rtc_hours order by id"),
       "11|2024-01-01|06:00:00|0.125|t\n12|2024-01-02|12:00:00|0.75|f")

def process_priority(adm, app):
    section("Process properties")
    path = "/suite/api/studio/objects"
    code, created = adm("POST", path, dict(kind="processModel", name="Round trip priority", app=app))
    assert code == 200, created
    path += "/" + created["uuid"]
    obj = adm("GET", path)[1]
    for priority in (0, 2, None):
        obj["model"]["priority"] = priority
        eq("save process priority", adm("PUT", path, dict(version=obj["version"], model=obj["model"]))[0], 200)
        obj = adm("GET", path)[1]
        eq("reopen process priority", obj["model"].get("priority"), priority)

def exercise_crossing_uploads(adm, b, sql, sql_one):
    section("Two forms that replace the same two documents")
    one, two = [adm.upload(n+".txt",b"first") for n in ("cross-one","cross-two")]
    def form(x, y):
        s = Screen(adm,kind="preview",expression=f"""a!localVariables(local!x: null, local!y: null, {{
            a!fileUploadField(label: "X", target: todocument("{x}"), value: local!x, saveInto: local!x),
            a!fileUploadField(label: "Y", target: todocument("{y}"), value: local!y, saveInto: local!y),
            a!buttonWidget(label: "Keep", saveInto: a!submitUploadedFiles())}})""")
        for label in "XY": assert s.send(label,[adm.upload("new.txt",b"new")])[0] == 200
        return s
    codes = []
    for _ in range(8):
        forms = [form(one,two),form(two,one)]
        codes += race(0,1,lambda i: forms[i].send("Keep",node=(adm.node,b)[i])[0])
    eq("both go through, in whatever order they name them",codes,[200]*16)
    eq("and every file became a version",sql_one(f"select string_agg(version::text,',') from pp_document where id in ('{one}','{two}')"),"17,17")
    assert sql(f"delete from pp_document where id in ('{one}','{two}')")

def exercise_random_writes(adm, b, sql, sql_one):
    import hashlib, random
    section("Web API and task saves during process control")
    seed = 72913
    rng = random.Random(seed)
    objects = "/suite/api/studio/objects"
    def make(kind, name, **kw):
        code, result = adm("POST",objects,dict(kind=kind,name=name,**kw))
        assert code == 200, result
        return objects+"/"+result["uuid"]
    record = make("recordType","RW Entry",table="rw_entry",fields=[
        dict(name="id",type="Integer",key=True),dict(name="amount",type="Integer")])
    obj = adm("GET",record)[1]
    assert adm("PUT",record,dict(version=obj["version"],lists=dict(events=True)))[0]==200
    journal = "pp_events_"+hashlib.sha256(obj["uuid"].encode()).hexdigest()[:40]
    assert sql("alter table appdata.rw_entry add check(amount>0)")
    # The first insert must roll back too when the second amount is rejected.
    make("webApi","RW_Post",url="rw-post",method="POST",expression="""a!writeRecords(
        records:{'recordType!RW Entry'(amount:1),'recordType!RW Entry'(amount:tointeger(http!request.body))},
        onSuccess:a!httpResponse(statusCode:201,body:"saved"),onError:a!httpResponse(statusCode:422,body:"invalid"))""")

    path = make("processModel","RW Tasks")
    obj = adm("GET",path)[1]
    graph = obj["model"]
    def step(i,kind,to,**kw):
        return dict(id=i,kind=kind,name=f"Entry {i}",x=100*i,y=100,to=[dict(to=t) for t in to],**kw)
    # Each race permits either serial order. The rounds between races have only one legal outcome.
    rounds = [(None,[200]),("pause",[200,423]),(None,[423]),("resume",[200,423]),
              (None,[200]),("cancel",[200,409]),(None,[409])]
    amounts = rng.sample(range(10,100),len(rounds))
    graph["nodes"] = [step(0,"core.0",range(1,len(rounds)+1))]
    for i, amount in enumerate(amounts,1):
        form = f"""a!formLayout(buttons:a!buttonLayout(primaryButtons:a!buttonWidget(label:"Post",
            submit:true,saveInto:a!writeRecords(records:'recordType!RW Entry'(amount:{amount})))))"""
        graph["nodes"].append(step(i,"internal.17",[9],assignees=[dict(kind="user",value="admin")],
            notify=False,form=dict(expression=form,inputs=[])))
    graph["nodes"].append(step(9,"core.1",[]))
    code, saved = adm("PUT",path,dict(version=obj["version"],model=graph))
    assert code==200, saved
    code, run = adm("POST",path+"/start",dict(inputs={}))
    assert code==200, run
    pid = run["id"]
    tasks = json.loads(sql_one(f"select json_object_agg(node,id) from pp_task where process={pid}"))
    screens = {int(i):Screen(adm,kind="task",id=tid) for i,tid in tasks.items()}
    order = sorted(screens)
    assert order == list(range(1,len(rounds)+1)),tasks
    rng.shuffle(order)
    expected, completed = [], []
    a = adm.node
    with ThreadPoolExecutor(4) as pool:
        for i,(action,allowed) in zip(order,rounds):
            nodes = [a,b]
            rng.shuffle(nodes)
            values = [rng.randrange(100,1000),rng.choice([-1,rng.randrange(100,1000)])]
            gate = Barrier(4 if action else 3)
            def call(fn,*args,**kw):
                gate.wait(timeout=5)
                return fn(*args,**kw)
            posts = [pool.submit(call,adm,"POST","/suite/webapi/rw-post",str(v).encode(),node=n)
                     for n,v in zip(nodes,values)]
            task = pool.submit(call,screens[i].send,"Post",node=nodes[0])
            if action:
                control = pool.submit(call,adm,"POST",f"/suite/api/admin/processes/{pid}/{action}",{},node=nodes[1])
                assert control.result()[0]==200,(seed,i,action,control.result())
            code, result = task.result()
            assert code in allowed,(seed,i,action,code,result)
            if code==200:
                assert result.get("done"),result
                completed.append(i)
                expected.append(amounts[i-1])
            for post,v in zip(posts,values):
                assert post.result()==((201,"saved") if v>0 else (422,"invalid")),(seed,i,v,post.result())
                if v>0: expected.extend([1,v])
    eq("only successful submissions completed",sql_one(f"""select string_agg(node::text,',' order by node)
        from pp_task where process={pid} and status='completed'"""),",".join(map(str,sorted(completed))))
    eq("cancellation closed every other task",sql_one(f"""select status,held_by,
        (select count(*) from pp_task where process={pid} and status='cancelled') from pp_process where id={pid}"""),
        f"cancelled|{{}}|{len(rounds)-len(completed)}")
    eq("both nodes' writes match the accepted amounts",json.loads(sql_one(
        "select json_agg(amount order by amount) from appdata.rw_entry")),sorted(expected))
    eq("the journal balances with one creation per row",sql_one(f"""select count(*),count(distinct record_id),
        sum((changes->'amount'->>'new')::int),bool_and(operation='Created' and
            (changes->'amount'->>'new')::int is not distinct from r.amount)
        from {journal} j left join appdata.rw_entry r on r.id=j.record_id::int"""),
        f"{len(expected)}|{len(expected)}|{sum(expected)}|t")

def exercise_history_and_waits(adm, ben, sql, sql_one, designer):
    section("Admin history beyond the first page")
    for name in ("outbox","jobs","logins","deployments","processes","audit"):
        eq(name+" history is private",ben("GET",f"/suite/api/admin/{name}?page=1&q=admin")[0],403)
    # Identical timestamps, including deployments whose IDs are not sequential.
    marker = "Page%_"+sql_one("select coalesce(max(id),0) from pp_audit")+"!"
    assert sql("""
        insert into pp_outbox(recipients,subject,body,status) select 'a@example.test','Page%_ '||i,'old mail','sent' from generate_series(1,51) i;
        insert into pp_outbox(recipients,subject,body,status) values ('b@example.test','Page%_','other','held'),('c@example.test','PageXX','other','sent');
        insert into pp_job(kind,payload,run_at) select 'Page%_ '||i,'{}',now()+interval '1 day' from generate_series(1,51) i;
        insert into pp_login(username,ip,ok) select 'unlisted-secret','Page%_ '||i,false from generate_series(1,51) i;
        insert into pp_deployment(id,kind,name,status,by) select 'page-'||i,'export','Page%_ '||i,'COMPLETED','admin' from generate_series(1,51) i;
        insert into pp_process(model,model_version,name,status,pvs,state,initiator) select 'page-test',1,'Page%_ '||i,'completed','{}','{}','admin' from generate_series(1,51) i;
        insert into pp_audit(username,action,detail) select 'admin','edit','Page%_ '||i from generate_series(1,51) i;
        insert into pp_audit(username,action,detail) values ('admin','sign-in','Page%_');
    """.replace("Page%_",marker).replace("PageXX",marker.replace("%_","XX")))
    base = "/suite/api/admin/"
    for name, status in (("outbox","sent"),("jobs","waiting"),("logins","failed"),("deployments","COMPLETED"),("processes","completed"),("audit","")):
        url = base+name+"?page=1&q="+enc(marker.lower())+"&status="+status
        c, first = adm("GET",url)
        assert c == 200, first
        eq(name+" flags older matches", (len(first["rows"]),bool(first["next"])), (50,True))
        if name == "outbox":
            assert sql(f"insert into pp_outbox(recipients,subject,body,status) values ('a@example.test','{marker} newer','new','sent')")
        c, last = adm("GET",url+"&before="+enc(first["next"]))
        assert c == 200, last
        ids = [x["id"] for x in first["rows"]+last["rows"]]
        eq(name+" ends without gaps or duplicates", (len(ids),len(set(ids)),last["next"]), (51,51,None))
        eq(name+" rejects a broken cursor",adm("GET",url+"&before=bad")[0],400)
    pid = sql_one("select max(id) from pp_process where model='page-test'")
    for q in ("51 ADMIN", "admin "+pid, pid, "51"):
        found = adm("GET",base+"processes?page=1&q="+enc(q))[1]["rows"]
        check("process search includes "+q, any(str(p["id"])==pid for p in found))
    eq("search cannot reveal masked login names",adm("GET",base+"logins?page=1&q=unlisted-secret")[1]["rows"],[])
    eq("mail body can find older mail",len(adm("GET",base+"outbox?page=1&q=old%20mail")[1]["rows"]),50)
    check("overview explains missing public address","server.url" in adm("GET",base+"overview")[1]["urlWarning"])
    check("checkup flags missing public address",any(f["check"]=="Missing server.url" for f in adm("GET",base+"health")[1]["findings"]))
    setup = adm("GET",base+"outbox?page=1")[1]["setup"]
    check("held mail explains configuration and restart","PAPILLON_SMTP_HOST" in setup and "restart" in setup)
    assert sql("""with m as (insert into pp_outbox(recipients,subject,body,status,error)
        values ('a@example.test','Retry check','test','queued','Refused: b@example.test') returning id)
        insert into pp_job(kind,payload,run_at,error) select 'email-full',jsonb_build_object('id',id),now()+interval '1 day','SMTP offline' from m""")
    def retry():
        return adm("GET",base+"outbox?page=1&q=SMTP%20offline")[1]["rows"][0]
    m = retry()
    check("queued mail shows both errors and retry",m["jobError"]=="SMTP offline" and m["retryAt"] and m["error"]=="Refused: b@example.test",m)
    check("overview flags delivery problems",adm("GET",base+"overview")[1]["mailFailures"]>0)
    assert sql("update pp_job set run_at='infinity' where error='SMTP offline'")
    eq("exhausted delivery has no next attempt",retry()["retryAt"],None)
    assert sql("delete from pp_job where error='SMTP offline'; delete from pp_outbox where subject='Retry check'")
    eq("legacy calls still return a list",type(adm("GET",base+"outbox")[1]),list)
    assert sql(f"""delete from pp_outbox where starts_with(subject,'{marker}') or subject='{marker.replace("%_","XX")}';
        delete from pp_job where starts_with(kind,'{marker}');
        delete from pp_login where username='unlisted-secret'; delete from pp_deployment where id like 'page-%';
        delete from pp_process where model='page-test'""")

    section("Publish while a process is waiting")
    import random
    from copy import deepcopy
    objects = "/suite/api/studio/objects"
    def step(i, kind, to, **kw):
        return dict(id=i,kind=kind,name=f"Wait {i}",x=60+i*100,y=100,to=[dict(to=t) for t in to],**kw)
    def task(i, to, **kw):
        return step(i,"internal.17",to,assignees=[dict(kind="user",value="admin")],notify=False,
            form=dict(expression='a!formLayout(buttons:a!buttonLayout(primaryButtons:a!buttonWidget(label:"Done",submit:true)))',inputs=[]),**kw)
    def publish(path, graph):
        obj = adm("GET",path)[1]
        c, x = adm("PUT",path,dict(version=obj["version"],model=graph))
        assert c == 200, x
        return adm("GET",path)[1]
    def model(name, nodes):
        c, x = adm("POST",objects,dict(kind="processModel",name=name))
        assert c == 200, x
        path = objects+"/"+x["uuid"]
        graph = adm("GET",path)[1]["model"]
        graph["nodes"] = nodes
        return path, publish(path,graph)["model"]
    child, _ = model("Version child",[step(0,"core.0",[11]),task(11,[12]),step(12,"core.1",[])])
    section("Pause a process tree")
    def control(pid, action, who=adm):
        return who("POST",f"/suite/api/processes/{pid}/{action}",{})[0]
    def start(path):
        code, run = adm("POST",path+"/start",dict(inputs={}))
        assert code == 200, run
        return run["id"]
    def process(pid):
        return adm("GET",base+f"processes/{pid}")[1]
    def tasks(pid):
        return json.loads(sql_one(f"select json_object_agg(node,id) from pp_task where process={pid} and status='assigned'"))
    sub = step(1,"internal.38",[2],sub=dict(model=child.split("/")[-1],asynchronous=False,inputs=[],outputs=[]))
    tree, _ = model("Pause tree",[step(0,"core.0",[1]),sub,step(2,"core.1",[])])
    pid = start(tree)
    cid = int(sql_one(f"select id from pp_process where parent={pid}"))
    eq("a reader cannot pause", control(pid,"pause",ben),403)
    assert sql("insert into pp_node(name,address,roles,version,started_at,seen_at) values ('old-pause-test','','engine','old',now(),now())")
    try:
        eq("wait for the last old node to drain",control(pid,"pause"),409)
    finally:
        assert sql("delete from pp_node where name='old-pause-test'")
    eq("independent child pause",control(cid,"pause"),200)
    eq("pause the whole tree",control(pid,"pause"),200)
    assert sql("""do $$ begin
        insert into pp_node(name,address,roles,version,started_at,seen_at) values ('old-pause-test','','engine','old',now(),now());
        raise exception 'old node joined';
        exception when raise_exception then if sqlerrm not like 'Upgrade this node%' then raise; end if;
        end $$""")
    eq("cannot resume through an ancestor pause",control(cid,"resume"),409)
    eq("resume the parent",control(pid,"resume"),200)
    eq("the child keeps its own pause",process(cid)["held"],True)
    assert control(pid,"pause")==200
    before = process(pid)["state"]
    eq("cancel a paused child",adm("POST",base+f"processes/{cid}/cancel",{})[0],200)
    eq("no parent step ran",process(pid)["state"],before)
    assert control(pid,"resume")==200
    eq("parent receives the cancellation",process(pid)["status"],"paused")
    assert control(pid,"pause")==200
    eq("retry cannot unpause",adm("POST",base+f"processes/{pid}/retry",{})[0],423)
    eq("still manually paused",process(pid)["held"],True)
    assert control(pid,"resume")==200
    eq("resume does not retry",process(pid)["status"],"paused")
    eq("no child recreated",sql_one(f"select count(*) from pp_process where parent={pid}"),"1")
    eq("one audit per successful control",sql_one(f"select count(*) from pp_audit where target='{pid}' and action in ('process-pause','process-resume')"),"6")
    assert adm("POST",base+f"processes/{pid}/cancel",{})[0]==200

    draft = task(1,[2])
    draft["form"]["expression"] = 'a!localVariables(local!v,a!formLayout(contents:a!textField(label:"Draft",value:local!v,saveInto:local!v),buttons:a!buttonLayout(primaryButtons:a!buttonWidget(label:"Done",submit:true))))'
    path, _ = model("Pause draft",[step(0,"core.0",[1]),draft,step(2,"core.1",[])])
    pid = start(path)
    form = Screen(adm,kind="task",id=tasks(pid)["1"])
    assert form.send("Draft","keep me")[0]==200
    assert control(pid,"pause")==200
    eq("the open form cannot submit",form.send("Done")[0],423)
    assert control(pid,"resume")==200
    code, refreshed = adm("POST","/suite/api/event",dict(screen=form.r["screen"],revision=form.r["revision"],id="",refresh=True))
    assert code==200, refreshed
    eq("draft is still on the screen",find(refreshed["ui"],labelled("Draft"))["value"],"keep me")
    form.r["revision"] = refreshed["revision"]
    eq("the same form submits after resume",form.send("Done")[0],200)

    wait, _ = model("Pause deliveries",[step(0,"core.0",[1,2,3]),
        task(1,[4],escalations=[dict(amounts=[["days","1"]],priority="high",reassign=[],email=[],message="")]),
        step(2,"core.7",[4],timers=[dict(amounts=[["days","1"]])]),
        step(3,"papillon.receive-message",[4],params=[dict(name="Correlation",type="Any Type",expr='"hold-key"')]),
        step(4,"core.1",[])])
    # A pre-upgrade process has no saved zone. The submitter must not
    # replace the initiator's clock or move an already queued timer.
    legacy = start(wait)
    zone = sql_one("select quote_literal(zone) from pp_user where username='ben'")
    timer = f"select run_at from pp_job where kind='timer' and payload->>'process'='{legacy}'"
    original = sql_one(timer)
    assert original and process(legacy)["state"]["zone"]
    try:
        assert sql(f"""update pp_user set zone='Australia/Lord_Howe' where username='ben';
            update pp_process set initiator='ben',state=state-'zone' where id={legacy}""")
        assert Screen(adm,kind="task",id=tasks(legacy)["1"]).send("Done")[0]==200
        eq("legacy wait pins the initiator zone",process(legacy)["state"]["zone"],"Australia/Lord_Howe")
        eq("queued timer keeps its instant",sql_one(timer),original)
    finally:
        assert sql(f"update pp_user set zone={zone} where username='ben'")
        assert adm("POST",base+f"processes/{legacy}/cancel",{})[0]==200
    pid = start(wait)
    tid = tasks(pid)["1"]
    before = process(pid)["state"]
    assert control(pid,"pause")==200
    eq("upgrade explains that it must wait",adm("POST",base+f"processes/{pid}/upgrade",{})[0],423)
    eq("paused task stays visible",next(t for t in adm("GET","/suite/api/home")[1]["tasks"] if t["id"]==tid)["processPaused"],True)
    eq("task explains the pause",Screen(adm,kind="task",id=tid).r["task"]["processPaused"],True)
    sender = Screen(adm,kind="preview",expression=f'a!buttonWidget(label:"Send",saveInto:a!sendMessage(processModel:"{wait.split("/")[-1]}",correlation:"hold-key",body:"kept"))')
    assert sender.send("Send")[0]==200
    due = f"payload->>'process'='{pid}'"
    assert sql(f"update pp_job set run_at=now() where {due}")
    time.sleep(1.2)
    eq("pause preserves all three jobs without retries",sql_one(f"select string_agg(kind,',' order by kind),sum(attempts) from pp_job where {due}"),"escalation,message,timer|0")
    eq("nothing advanced",process(pid)["state"],before)
    # An old node that comes back after the pause writes without looking at it
    move = f"update pp_process set state=jsonb_set(state,'{{done}}','[9]') where id={pid}"
    check("the database holds a paused process still",not sql(move))
    eq("a stale node moved nothing",process(pid)["state"],before)
    check("new secret keys may rewrite it",sql(f"begin; set local papillon.rekey='on'; {move}; rollback"))
    assert control(pid,"resume")==200
    assert until(lambda: sql_one(f"select count(*) from pp_job where {due}")=="0")
    eq("the escalation ran",sql_one(f"select priority from pp_task where id={tid}"),"0")
    assert Screen(adm,kind="task",id=tid).send("Done")[0]==200
    eq("timer and message both arrived",process(pid)["status"],"completed")

    # A cancelled child reports an error when its parent resumes. It must
    # not discard the message already accepted on the parallel branch.
    both, _ = model("Pause parallel results",[step(0,"core.0",[1,3]),sub,step(2,"core.1",[]),
        step(3,"papillon.receive-message",[2],params=[dict(name="Correlation",type="Any Type",expr='"two"')])])
    pid = start(both)
    cid = int(sql_one(f"select id from pp_process where parent={pid}"))
    assert control(pid,"pause")==200
    assert adm("POST",base+f"processes/{cid}/cancel",{})[0]==200
    sender = Screen(adm,kind="preview",expression=f'a!buttonWidget(label:"Send",saveInto:a!sendMessage(processModel:"{both.split("/")[-1]}",correlation:"two",body:"ready"))')
    assert sender.send("Send")[0]==200
    eq("parallel message queued",sql_one(f"select count(*) from pp_job where kind='message' and payload->>'process'='{pid}'"),"1")
    assert control(pid,"resume")==200
    assert until(lambda: sql_one(f"select count(*) from pp_job where kind='message' and payload->>'process'='{pid}'")=="0")
    eq("only the child failure remains",[t["state"] for t in process(pid)["state"]["tokens"]],["error"])
    assert adm("POST",base+f"processes/{pid}/cancel",{})[0]==200

    # Replay the same generated order with and without pauses at arbitrary waits.
    for seed in (23,67,105):
        rng = random.Random(seed)
        branches = list(range(2,rng.randrange(5,9)))
        rng.shuffle(branches)
        path, _ = model(f"Pause order {seed}",[step(0,"core.0",branches+[1]),sub | dict(to=[dict(to=10)]),
            *(task(i,[10]) for i in branches),step(10,"core.1",[])])
        order = branches+[11]
        rng.shuffle(order)
        pauses = set(rng.sample(order,rng.randrange(1,len(order)+1)))
        def replay(held):
            pid = start(path)
            cid = int(sql_one(f"select id from pp_process where parent={pid}"))
            work = tasks(pid) | tasks(cid)
            for i in order:
                form = Screen(adm,kind="task",id=work[str(i)])
                if held and i in pauses:
                    assert control(pid,"pause")==200
                    eq(f"{seed} task {i} blocked",form.send("Done")[0],423)
                    assert control(pid,"resume")==200
                assert form.send("Done")[0]==200
            return [(p["status"],p["state"]["done"],p["variables"]) for p in map(process,(pid,cid))]
        plain = replay(False)
        eq(f"{seed} both processes finished",[p[0] for p in plain],["completed","completed"])
        eq(f"{seed} pausing does not change results",replay(True),plain)

    section("Bulk process controls")
    endpoint = "/suite/api/studio/monitor/processes"
    def bulk(action, ids, who=adm):
        code, result = who("POST",endpoint,dict(action=action,ids=ids))
        assert code==200, result
        return result
    def matching(q, status="", who=adm):
        code, result = who("GET",endpoint+"?q="+enc(q)+"&status="+status)
        assert code==200, result
        return result["processes"]
    queue, _ = model("Bundle queue",[step(0,"core.0",[1]),task(1,[2]),step(2,"core.1",[])])
    roles = {"ADMIN_OWNER":{"users":["admin","dee"]}}
    assert adm("PUT",queue,dict(version=2,roles=roles))[0]==200
    ids = [start(queue) for _ in range(3)]
    other = start(tree)
    app = adm("POST","/suite/api/studio/apps",dict(name="Bundle review",prefix="BQR"))[1]["uuid"]
    assert adm("POST",f"/suite/api/studio/apps/{app}/members",dict(uuid=queue.split("/")[-1]))[0]==200
    scoped = endpoint+"?app="+app
    eq("application filter",sorted(p["id"] for p in adm("GET",scoped)[1]["processes"]),ids)
    result = adm("POST",scoped,dict(action="pause",ids=[ids[2],other]))[1]
    eq("even an administrator stays in the chosen application",[x["ok"] for x in result["results"]],[True,False])
    eq("monitor shows the pause",next(p for p in adm("GET","/suite/api/studio/monitor?app="+app)[1]["processes"] if p["id"]==ids[2])["held"],True)
    assert control(ids[2],"resume")==200
    eq("ordinary user cannot run a batch",ben("POST",endpoint,dict(action="cancel",ids=ids))[0],403)
    for invalid in ([],ids*2,ids+[0],list(range(1,1002))):
        eq("invalid selection refused before writes",adm("POST",endpoint,dict(action="cancel",ids=invalid))[0],400)
    eq("filter by model",sorted(p["id"] for p in matching("bundle QUEUE","active")),ids)
    result = bulk("pause",[ids[0],other],designer)
    eq("check each model independently",[r["ok"] for r in result["results"]],[True,False])
    eq("paused filter",[p["id"] for p in matching("Bundle queue","held")],[ids[0]])
    eq("no access through an ID",process(other)["held"],False)
    eq("only the paused process resumes",bulk("resume",ids)["done"],1)
    # An actual SQL exception after the first commit must leave both neighbours intact.
    assert sql(f"""create function test_refuse_pause() returns trigger language plpgsql as $$
        begin raise exception 'fixture failure'; end $$;
        create trigger test_refuse_pause before update of held_by on pp_process
        for each row when (new.id={ids[1]}) execute function test_refuse_pause()""")
    try:
        pause = dict(action="pause",ids=ids,key=f"pause-{other}")
        code, result = adm("POST",endpoint,pause)
        assert code == 200, result
        eq("two successes and a refusal",(result["done"],result["refused"]),(2,1))
        eq("separate commits around the error",[process(i)["held"] for i in ids],[True,False,True])
        eq("the summary identifies each outcome",[(x["id"],x["ok"]) for x in result["results"]],list(zip(ids,[True,False,True])))
    finally:
        assert sql("drop trigger test_refuse_pause on pp_process; drop function test_refuse_pause()")
    eq("the same refusal survives removal of the trigger",adm("POST",endpoint,pause),(200,result | dict(replayed=True)))
    # One process is in the middle of a slow step
    from concurrent.futures import ThreadPoolExecutor
    with ThreadPoolExecutor(1) as pool:
        slow = pool.submit(sql,f"begin; select 1 from pp_process where id={ids[1]} for update; select pg_sleep(5); commit")
        assert until(lambda: sql_one("select count(*) from pg_stat_activity where query like '%pg_sleep(5)%' and pid<>pg_backend_pid()")!="0")
        began = time.time()
        busy = bulk("resume",ids)["results"][1]
        check("a busy process is skipped, not waited for",not busy["ok"] and time.time()-began<4.5 and not slow.done(),busy)
        assert slow.result()
    assert control(ids[0],"pause")==control(ids[2],"pause")==200
    cid = int(sql_one(f"select id from pp_process where parent={other}"))
    assert control(cid,"pause")==control(other,"pause")==200
    eq("the child shows the ancestor pause",process(cid)["parentPaused"],True)
    result = bulk("resume",[cid,other])
    eq("resume parents first and report in selection order",[(r["id"],r["ok"]) for r in result["results"]],[(cid,True),(other,True)])
    eq("cancel one child",bulk("cancel",[cid])["done"],1)
    result = bulk("retry",[ids[0],other,ids[1]])
    eq("retry only a failed process",[r["ok"] for r in result["results"]],[False,True,False])
    check("different reasons for refusals","paused" in result["results"][0]["message"] and "no failed" in result["results"][2]["message"],result)
    eq("retry made one replacement child",sql_one(f"select count(*) from pp_process where parent={other} and status='active'"),"1")
    eq("cancel paused and running processes",bulk("cancel",ids+[other])["done"],4)
    eq("repeat cancellation reports all ended",bulk("cancel",ids)["refused"],3)
    eq("no selected task stays open",sql_one(f"select count(*) from pp_task where process=any(array{ids}) and status='assigned'"),"0")
    eq("audit successful cancellations",sql_one(f"select count(*) from pp_audit where action='process-cancel' and target=any(array{[str(i) for i in ids]})"),"3")

    # A step which stops again is still eligible on the second click.
    broken = task(1,[2])
    broken["name"] = '=error("try later")'
    path, _ = model("Retry twice",[step(0,"core.0",[1]),broken,step(2,"core.1",[])])
    stopped = [start(path),start(path)]
    retry = dict(action="retry",ids=stopped+[other],key=f"retry-{other}")
    with ThreadPoolExecutor(2) as pool:
        replies = list(pool.map(lambda _: adm("POST",endpoint,retry),range(2)))
    eq("overlapping retries share the result",*[r[1].get("results") for r in replies])
    code, answer = replies[0]
    assert code==200, answer
    eq("only the two stopped steps ran",answer["done"],2)
    eq("lost reply is returned again, and says so",adm("POST",endpoint,retry),(200,answer | dict(replayed=True)))
    for change in (dict(action="cancel"),dict(ids=stopped[::-1])):
        eq("cannot change a keyed request",adm("POST",endpoint,{**retry,**change})[0],409)
    eq("cannot change a keyed request's application",adm("POST",scoped,retry)[0],409)
    eq("another account cannot read the result",designer("POST",endpoint,retry)[1]["done"],0)
    eq("invalid key",adm("POST",endpoint,dict(retry,key="x"*65))[0],400)
    def tries():
        return sql_one(f"select count(*) from pp_audit where action='process-retry' and target=any(array{list(map(str,stopped))})")
    eq("one attempt per step",tries(),"2")
    eq("a deliberate retry runs again",adm("POST",endpoint,dict(retry,key=f"next-{other}"))[1]["done"],2)
    eq("two attempts per step",tries(),"4")
    bulk("cancel",stopped)

    # The filtered query looks past the dashboard's 300 rows. Keep just IDs and names in the fixture.
    model_id = queue.split("/")[-1]
    marker = "BQR limit " + str(other) + " "
    assert sql(f"""insert into pp_process(model,model_version,name,status,pvs,state,initiator,ended_at)
        select '{model_id}',2,'{marker}'||i,'completed','{{}}','{{}}','admin',now() from generate_series(1,1001) i""")
    try:
        cap = adm("GET",scoped+"&q="+enc(marker)+"&status=completed")[1]
        eq("show truncation at 1,000",(len(cap["processes"]),cap["more"]),(1000,True))
        eq("narrowing finds the oldest row",matching(marker+"1", "completed")[-1]["name"],marker+"1")
    finally:
        assert sql(f"delete from pp_process where model='{model_id}' and starts_with(name,'{marker}')")

    section("Publish while a process is waiting")
    for seed, sequential in ((107,True), (831,False)):
        rng = random.Random(seed)
        branches = [1,5,6,7,8,13]
        rng.shuffle(branches)
        path, original = model(f"Version waits {seed}",[
            step(0,"core.0",branches),task(1,[2],quickTask=True),task(2,[3]),
            step(3,"internal.16",[4]),step(4,"internal.16",[10],join="all"),step(5,"internal.16",[4]),
            step(6,"core.7",[9],timers=[dict(amounts=[["days","1"]])]),
            step(7,"internal.38",[9],sub=dict(model=child.split("/")[-1],asynchronous=False,inputs=[],outputs=[])),
            step(8,"internal.16",[9],timers=[dict(amounts=[["days","1"]])],
                repeat=dict(amounts=[["hours","1"]],end="count",value="2")),
            step(9,"core.1",[]),step(10,"internal.16",[9]),
            task(13,[9],multi=dict(kind=2,sequential=sequential,expr='{1,2,3}'))])
        c, x = adm("POST",path+"/start",dict(inputs={}))
        assert c == 200, x
        pid = x["id"]
        url = base+f"processes/{pid}"
        def read(): return adm("GET",url)[1]
        def snapshot():
            return json.loads(sql_one(f"""with runs as (select * from pp_process where id={pid} or parent={pid})
                select json_build_array((select json_agg(r order by id) from runs r),
                    (select json_agg(t order by id) from pp_task t where process in (select id from runs)),
                    (select json_agg(j order by id) from pp_job j where payload->>'process'='{pid}'),
                    (select count(*) from pp_audit where action='process-upgrade' and target='{pid}'))"""))
        eq(f"{seed} join already holds one input",read()["state"]["arrived"],{"4":[5]})
        # Each publication is based on the running version. Removing the quick
        # offer must fail even before anyone has opened a copy.
        changes = [1,2,6,7,8,13,"timer","count","batch","incoming","detour"]
        rng.shuffle(changes)
        before = snapshot()
        for change in changes:
            graph = deepcopy(original)
            nodes = {n["id"]:n for n in graph["nodes"]}
            if isinstance(change,int):
                graph["nodes"].remove(nodes[change])
                for n in graph["nodes"]:
                    for edge in n["to"]:
                        if edge["to"] == change: edge["to"] = nodes[change]["to"][0]["to"]
            elif change == "timer": nodes[6]["timers"][0]["amounts"][0][1] = "2"
            elif change == "batch": nodes[13]["multi"]["sequential"] = not sequential
            elif change == "count": nodes[8]["repeat"]["value"] = "3"
            elif change == "incoming": nodes[3]["to"][0]["to"] = 9
            # Same direct predecessors, but no way left to reach the second one.
            else: nodes[2]["to"][0]["to"] = 9
            rev = publish(path,graph)
            c, err = adm("POST",url+f'/upgrade?version={rev["version"]}',{})
            check(f"{seed} explains refusal of {change}",c == 400 and any(w in str(err).lower() for w in ("step","waiting","gateway")),err)
            if c != 400: break
        eq(f"{seed} all refused versions leave runs, tasks, jobs and upgrade audit alone",snapshot(),before)
        if c != 400: continue
        c, quick = adm("POST",f"/suite/api/processes/{pid}/quick/1",{})
        assert c == 200, quick
        # Move live steps and replace the unused tail several times. Only
        # the final tail can run, and exactly once, after the second arrival.
        first = rng.choice([t for t in before[1] if t["node"] == 13])
        advance = rng.randrange(2)
        for turn in range(3):
            if turn == advance:
                assert Screen(adm,kind="task",id=first["id"]).send("Done")[0] == 200
            open_state = read()["state"]
            graph = deepcopy(original)
            graph["nodes"] = [n for n in graph["nodes"] if n["id"] != 10]
            tail = rng.sample(range(20+turn*10,30+turn*10),rng.randint(1,4))
            for n in graph["nodes"]:
                n["y"] = rng.randrange(1,8)*80
                if n["id"] == 4: n["to"] = [dict(to=tail[0])]
            graph["nodes"].extend(step(i,"internal.16",[j]) for i,j in zip(tail,tail[1:]+[9]))
            rng.shuffle(graph["nodes"])
            rev = publish(path,graph)
            c, x = adm("POST",url+f'/upgrade?version={rev["version"]}',{})
            assert c == 200, (seed,turn,x)
            eq(f"{seed} move {turn} preserves tokens, arrivals and history",read()["state"],open_state)
        runs, tasks, jobs, count = snapshot()
        eq(f"{seed} one child, same timers, one audit per upgrade",(len(runs),jobs,count),(2,before[2],3))
        tasks = [t for t in tasks if t["status"] in ("assigned","accepted")]
        eq(f"{seed} no orphan or duplicate tasks",sorted((t["process"],t["node"],t["token"]) for t in tasks),
            sorted((r["id"],t["node"],t["id"]) for r in runs for t in r["state"]["tokens"] if t["state"]=="task"))
        rng.shuffle(tasks)
        for t in tasks:
            screen = Screen(adm,kind="task",id=t["id"])
            assert screen.send("Done")[0] == 200, (seed,t)
        if sequential:
            pending = [t for t in snapshot()[1] if t["status"] == "assigned"]
            eq("only the last queued instance is left",[t["node"] for t in pending],[13])
            assert Screen(adm,kind="task",id=pending[0]["id"]).send("Done")[0] == 200
        # Deliver each old wake-up twice, then advance the second repeat.
        due = f"payload->>'process'='{pid}' and kind in ('timer','delay')"
        assert sql(f"insert into pp_job(kind,payload,run_at) select kind,payload,run_at from pp_job where {due}; update pp_job set run_at=now() where {due}")
        assert until(lambda: read()["state"]["done"].get("8")==1,5)
        # Move the waiting repeat between its two executions. No completed
        # node in the newly published version should be entered again.
        again = deepcopy(rev["model"])
        next(n for n in again["nodes"] if n["id"] == 8)["x"] += rng.randint(1,100)
        rev = publish(path,again)
        eq(f"{seed} upgrade before last occurrence",adm("POST",url+f'/upgrade?version={rev["version"]}',{})[0],200)
        assert sql(f"update pp_job set run_at=now() where {due}")
        assert until(lambda: read()["status"]=="completed",5)
        expected = {str(i):1 for i in [0,1,2,3,4,5,6,7]+tail}
        expected.update({"8":2,"9":6,"13":1})
        eq(f"{seed} no lost or repeated task instances",sorted((t["node"],t["status"]) for t in snapshot()[1]),
            [(node,"completed") for node in (1,2,11,13,13,13)])
        eq(f"{seed} each branch runs once and the repeat runs twice",read()["state"]["done"],expected)

    section("Going back to a shared task")
    c, team = adm("POST",objects,dict(kind="group",name=f"Back reviewers {pid}",
        members=[dict(id=u,group=False) for u in ("admin","ben","zed")]))
    assert c == 200, team
    first = task(1,[2],allowsBack=True)
    first.update(name="Group review",notify=True,assignees=[dict(kind="group",value=team["uuid"])])
    first["to"][0]["chained"] = True
    before_mail = int(sql_one("select coalesce(max(id),0) from pp_outbox"))
    path, _ = model("Group back",[step(0,"core.0",[1]),first,task(2,[3]),step(3,"core.1",[])])
    c, x = adm("POST",path+"/start",dict(inputs={}))
    assert c == 200, x
    tid = int(sql_one(f"""select id from pp_task where process={x["id"]}"""))
    def notices():
        return sorted(m["to"] for m in adm("GET",base+"outbox?page=1&q=Group%20review")[1]["rows"]
            if m["subject"] == "New task: Group review" and m["id"] > before_mail)
    initial = notices()
    before_mail = int(sql_one("select max(id) from pp_outbox"))
    check("the original assignment notifies both reviewers",{"ben@example.com","zed@example.com"} <= set(initial),initial)
    assert adm("POST",f"/suite/api/tasks/{tid}/accept",{})[0]==200
    c, result = Screen(adm,kind="task",id=tid).send("Done")
    assert c == 200 and result.get("nextTask"), result
    c, back = adm("POST",f'/suite/api/tasks/{result["nextTask"]}/back',{})
    assert c == 200, back
    reopened = back["task"]
    eq("reopened task is already private",sql_one(f"select status,owner,notify from pp_task where id={reopened}"),"accepted|admin|t")
    eq("going back sends no new group mail",notices(),[])
    assert adm("POST",f"/suite/api/tasks/{reopened}/return",{})[0]==200
    eq("explicit return still notifies the group",notices(),initial)
    assert adm("POST",base+f'processes/{x["id"]}/cancel',{})[0]==200

    section("PowerPoint text preview")
    data = io.BytesIO()
    with zipfile.ZipFile(data,"w",zipfile.ZIP_DEFLATED) as z:
        z.writestr("ppt/slides/slide1.xml",'<sld show="0"><p><t>Hidden</t></p></sld>')
        z.writestr("ppt/slides/slide2.xml",'<sld><sp><nvSpPr><nvPr><ph type="title"/></nvPr></nvSpPr>'
            '<txBody><p><r><t>Report</t></r></p></txBody></sp><p><pPr lvl="2"/><r><t>&lt;img&gt;</t></r></p></sld>')
        z.writestr("ppt/slides/slide3.xml",'<sld><p><r><t>Closing</t></r></p></sld>')
        z.writestr("ppt/notesSlides/notesSlide2.xml","<notes><p><t>Private</t></p></notes>")
    docs = "/suite/api/documents/"
    url = docs+adm.upload("Review.PPTX",data.getvalue())
    eq("slides require download access",ben("GET",url+"?preview=slides")[0],403)
    eq("ordered visible cards with title and bullet level",adm("GET",url+"?preview=slides"),(200,dict(more=False,slides=[
        dict(number=2,title="Report",paragraphs=[dict(level=2,bullet=True,text="<img>")]),
        dict(number=3,title="",paragraphs=[dict(level=0,bullet=False,text="Closing")])])))
    eq("plain text also omits notes and hidden slides",adm.raw("GET",url+"?preview=1")[1],b"Report\n<img>\nClosing")
    eq("the download stays intact",adm.raw("GET",url)[1],data.getvalue())
    eq("slide preview checks the extension",adm("GET",docs+adm.upload("Review.txt",b"Text")+"?preview=slides")[0],400)
    check("broken deck suggests download","Download" in adm("GET",docs+adm.upload("Broken.pptx",b"bad")+"?preview=slides")[1]["note"])

def exercise_stopped_processes(adm, ben, sql, sql_one):
    section("Processes that stop or wait say so")
    S = "/suite/api/studio/"
    def step(i, kind, name, to, **k): return dict(dict(id=i,kind=kind,name=name,x=100*i+60,y=100,params=[],outputs=[],to=[dict(to=t) for t in to]),**k)
    def model(name, nodes):
        c, r = adm("POST", S+"objects", dict(kind="processModel", name=name)); assert c == 200, r
        return r["uuid"], change(r["uuid"], nodes)
    def change(uuid, nodes):
        o = adm("GET", S+"objects/"+uuid)[1]
        c, r = adm("PUT", S+"objects/"+uuid, dict(version=o["version"], model=dict(o["model"], nodes=nodes))); assert c == 200, r
        return r["version"]
    def nodes(expr): return [step(0,"core.0","Start",[1]), step(1,"internal.16","Load parts",[2],outputs=[dict(target="",expr=expr)]), step(2,"core.1","End",[])]
    broken, first = model("Stops at once", nodes('error("No parts here")'))
    c, run = adm("POST", f"{S}objects/{broken}/start", dict(inputs={})); assert c == 200, run
    pid = run["id"]
    eq("a process that fails at once is stopped", sql_one(f"select status from pp_process where id={pid}"), "paused")
    second = change(broken, nodes('"fixed"'))
    view = adm("GET", f"/suite/api/processes/{pid}/repair")[1]
    eq("Repair knows both versions", (view["version"], view["latest"]), (first, second))
    child, _ = model("Waiting child", [step(0,"core.0","Start",[1]), step(1,"internal.17","Check credit",[2],
        assignees=[dict(kind="user",value="ben")],form=dict(expression='a!textField(label:"Note")',inputs=[])), step(2,"core.1","End",[])])
    parent, _ = model("Waiting parent", [step(0,"core.0","Start",[1]), step(1,"internal.38","Ask",[2],sub=dict(model=child,wait=True,inputs=[],outputs=[])), step(2,"core.1","End",[])])
    c, run = adm("POST", f"{S}objects/{parent}/start", dict(inputs={})); assert c == 200, run
    kid = int(sql_one(f"select id from pp_process where parent={run['id']}"))
    above, below = (adm("GET", f"{S}process/{i}")[1] for i in (run["id"], kid))
    eq("a parent names the subprocess it waits for", above["steps"][-1]["child"], dict(id=kid, name="Waiting child"))
    eq("and the subprocess its parent", below["parent"], run["id"])
    who = sql_one("select coalesce(nullif(trim(first_name||' '||last_name),''),username) from pp_user where username='ben'")
    eq("an open task says who has it", below["steps"][-1]["people"], [who])
    task = int(sql_one(f"select id from pp_task where process={kid}"))
    assert sql(f"update pp_task set deadline='2026-01-02 03:04Z' where id={task}")
    check("its form knows the deadline", Screen(ben,kind="task",id=task).r["task"]["deadline"].startswith("2026-01-02T03:04"))
    eq("cancel the subprocess", adm("POST", f"/suite/api/admin/processes/{kid}/cancel")[0], 200)
    c, said = ben("POST", "/suite/api/screen", dict(kind="task", id=task))
    check("a cancelled task isn't called finished", c == 409 and "cancelled" in said["error"], (c, said))


def exercise_process_leftovers(adm, ben, zed, sql, sql_one):
    """What older nodes and other processes leave behind for a running process."""
    section("Jobs and tasks an older node left, and processes that cancel each other")
    base = "/suite/api/studio/objects"
    def step(i, kind, name, to, **k): return dict(dict(id=i,kind=kind,name=name,x=100*i+60,y=100,params=[],outputs=[],to=[dict(to=t) for t in to]),**k)
    P = lambda n, e: dict(name=n,type="Any Type",expr=e)
    def model(name, nodes, pvs=()):
        c, r = adm("POST",base,dict(kind="processModel",name=name)); assert c == 200, r
        path = base+"/"+r["uuid"]; o = adm("GET",path)[1]; m = o["model"]
        m["pvs"] = [dict(name=n,type=t,parameter=True,required=False,hidden=False,value=None) for n,t in pvs]; m["nodes"] = nodes
        c, x = adm("PUT",path,dict(version=o["version"],model=m)); assert c == 200, x
        return r["uuid"]
    def start(uid):
        c, r = adm("POST",f"{base}/{uid}/start",dict(inputs={})); assert c == 200, r
        return r["id"]

    # An older node counted this job as unknown nine times. Its first real failure is the first
    job = "payload->>'process'='left over'"
    assert sql("""insert into pp_job(kind,payload,run_at,attempts,error) values ('timer','{"process":"left over"}',now(),9,'unknown job timer')""")
    until(lambda: sql_one(f"select error from pp_job where {job}")=="bad job",10)
    eq("tries on nodes that don't know a job aren't failures",sql_one(f"select attempts,isfinite(run_at),error from pp_job where {job}"),"1|t|bad job")
    assert sql(f"delete from pp_job where {job}")

    # An older node's escalation gives a task to other people, but leaves who had it first
    user = lambda *l: [dict(kind="user",value=u) for u in l]
    shared = model("LEFT Task",[step(0,"core.0","Start",[1]),step(1,"internal.17","Left task",[2],assignees=user("ben","ana")),step(2,"core.1","End",[])])
    def escalated():
        pid = start(shared); task = sql_one(f"select id from pp_task where process={pid}")
        eq("accept it",ben("POST",f"/suite/api/tasks/{task}/accept",{})[0],200)
        assert sql(f"""delete from pp_task_assignee where task={task}; update pp_task set status='assigned',owner=null,return_groups='{{}}' where id={task};
            insert into pp_task_assignee values ({task},'user','zed'),({task},'user','dee')""")
        return task
    people = lambda task: sql_one(f"select string_agg(kind||':'||id,',' order by id) from pp_task_assignee where task={task}")
    task = escalated(); path = f"/suite/api/tasks/{task}/"
    eq("one of the new people accepts and returns it",(zed("POST",path+"accept",{})[0],zed("POST",path+"return",{})[0]),(200,200))
    eq("it goes back to the new people",people(task),"user:dee,user:zed")
    task = escalated()
    assert sql(f"delete from pp_task_assignee where task={task} and id='dee'")
    eq("a single new person has nobody to return it to",Screen(zed,kind="task",id=int(task)).r["task"]["return"],False)
    task = escalated()
    assert sql(f"""delete from pp_task_assignee where task={task} and id='dee'; update pp_task set status='accepted',owner='zed',return_groups='{{left-group}}' where id={task}""")
    eq("return one that was also accepted there",zed("POST",f"/suite/api/tasks/{task}/return",{})[0],200)
    eq("it goes back to the new group",people(task),"group:left-group")
    assert sql(f"update pp_process set status='cancelled' where model='{shared}'; update pp_task set status='cancelled' where process in (select id from pp_process where model='{shared}')")

    # Two processes that cancel each other, both already running when they try
    maker = model("LEFT Folder",[step(0,"core.0","Start",[1]),step(1,"internal.9","Make",[2],params=[P("FolderName",'"left folder"')]),step(2,"core.1","End",[])])
    start(maker); folder = sql_one("select id from pp_folder where name='left folder'")
    duel = model("LEFT Duel",[step(0,"core.0","Start",[1]),step(1,"core.7","Wait",[2],timers=[dict(amounts=[["days","1"]],to=None,absolute="")]),
        step(2,"internal.9","Make",[3],params=[P("FolderName",'"left "&pp!id'),P("ParentFolder",f'"{folder}"')]),
        step(3,"a!cancelProcess","Cancel the other",[4],params=[P("ProcessId","pv!other")]),step(4,"core.1","End",[])],[("other","Integer")])
    one, other = start(duel), start(duel)
    for x, y in ((one,other),(other,one)): assert sql(f"update pp_process set pvs=jsonb_set(pvs,'{{other}}','{y}') where id={x}")
    with ThreadPoolExecutor(1) as pool:
        hold = pool.submit(sql,f"begin; select 1 from pp_folder where id='{folder}' for update; select pg_sleep(3); commit")
        time.sleep(.5)
        assert sql(f"update pp_job set run_at=now() where kind='timer' and payload->>'process' in ('{one}','{other}')")
        time.sleep(1.5)
        eq("both are under way",sql_one("select count(*) from pg_stat_activity where wait_event_type='Lock' and query like '%pp_folder%key share%'"),"2")
        assert hold.result()
    result = f"select string_agg(status,',' order by status) from pp_process where id in ({one},{other})"
    check("one of two processes that cancel each other wins",until(lambda: sql_one(result)=="cancelled,completed",10),sql_one(result))

def exercise_unused_files(adm, designer, sql, sql_one):
    section("Files nothing uses")
    path = "/suite/api/admin/unused-files"
    eq("only administrators see them", (designer("GET",path)[0],designer("POST",path+"/delete",dict(ids=["x"]))[0]), (403,403))
    names = ["alone","fresh","row","array","json","process","versioned","upper","deep","last"]
    files = {n: designer.upload(n+".txt",n.encode()) for n in names}
    ids = "','".join(files.values())
    def listed():
        c,r = adm("GET",path); assert c == 200,r
        return sorted(f["name"] for f in r["files"] if f["id"] in files.values())
    eq("nothing uploaded in the last week is listed",listed(),[])
    assert sql(f"update pp_document set created_at=now()-interval '30 days' where id in ('{ids}') and id<>'{files['fresh']}'")
    assert sql("create table appdata.uf_use (id int primary key, doc text, more text[], extra jsonb)")
    assert sql(f"""insert into appdata.uf_use values (1,'{files["row"]}',null,null),(2,null,array['x','{files["array"]}'],null),
        (3,null,null,'{{"a":[{{"$obj":"document","id":"{files["json"]}"}}]}}'),(4,'see /suite/api/documents/{files["upper"].upper()} there',null,null)""")
    assert sql(f"insert into pp_setting values ('uf.test','\"{files['process']}\"')")
    wide = ", ".join(f"c{i} text" for i in range(120))
    assert sql(f"create domain appdata.uf_one as jsonb") and sql("create domain appdata.uf_two as appdata.uf_one")
    assert sql(f"create table appdata.uf_wide (m text, deep appdata.uf_two, {wide})")
    assert sql(f"""insert into appdata.uf_wide (m,deep,c119) values ('x','["{files["deep"]}"]','{files["last"]}')""")
    c,r = adm("GET",path); mine = [f for f in r["files"] if f["id"] in files.values()]
    eq("only files that no table mentions are listed",sorted(f["name"] for f in mine),["alone.txt","versioned.txt"])
    eq("with who uploaded them and their size",[(f["by"],f["size"]) for f in mine if f["name"]=="alone.txt"],[("dee",5)])
    assert sql(f"update pp_document set version=2,version_at=now() where id='{files['versioned']}'")
    eq("a file replaced this week isn't",listed(),["alone.txt"])
    c,r = adm("POST",path+"/delete",dict(ids=list(files.values())+["nothing"]))
    eq("deleting keeps everything in use",(c,r),(200,dict(deleted=1,kept=10)))
    eq("and the rest are still there",sql_one(f"select count(*) from pp_document where id in ('{ids}')"),"9")
    check("the audit names the file",sql_one(f"select detail from pp_audit where action='unused-file-deleted' and target='{files['alone']}'")=="alone.txt, uploaded by dee")
    eq("a broken request is refused",(adm("POST",path+"/delete",dict(ids="x"))[0],adm("POST",path+"/delete",dict(ids=[]))[0]),(400,400))
    assert sql("drop table appdata.uf_use") and sql("drop table appdata.uf_wide") and sql("drop domain appdata.uf_two") and sql("drop domain appdata.uf_one")
    assert sql("delete from pp_setting where key='uf.test'")

def exercise_search_pages(designer, sql):
    section("Record search, sorting and row rules")
    studio = "/suite/api/studio/"
    fields = [dict(name="id",type="Integer",key=True),dict(name="title",type="Text"),
              dict(name="owner",type="User"),dict(name="rank",type="Integer")]
    c, obj = designer("POST",studio+"objects",dict(kind="recordType",name="BXP Box",table="bxp_box",fields=fields))
    assert c == 200,obj
    path = studio+"objects/"+obj["uuid"]
    assert sql("""insert into appdata.bxp_box values (1,'Oak','dee',10),(2,'OAK','other',1),
        (3,'Oak','dee',2),(4,'Ash%_','dee',2),(5,'Elm','dee',null),(6,'Fir','dee',-12)""")
    def query(text="", start=1, batch=3, sort=""):
        src = f"""a!queryRecordType(recordType:'recordType!BXP Box',searchText:"{text}",fetchTotalCount:true,
            pagingInfo:a!pagingInfo({start},{batch}{sort}))"""
        c,r = designer("POST",studio+"test",dict(expression=src))
        assert c == 200,r
        v = r["value"]
        return v["totalCount"],v["identifiers"]
    eq("mixed case across a page",query("oak",2,2),(3,[2,3]))
    rule = """a!queryFilter('recordType!BXP Box.fields.owner',"=",loggedInUser())"""
    version = designer("GET",path)[1]["version"]
    c,r = designer("PUT",path,dict(version=version,lists=dict(rowSecurity=[dict(everyone=True,expr=rule)])))
    assert c == 200,r
    eq("count excludes a matching hidden row",query("oak"),(2,[1,3]))
    eq("empty late page keeps the visible count",query("oak",3),(2,[]))
    eq("search another text field",query("DEE",batch=0),(5,[]))
    eq("literal wildcard characters",query("%_"),(1,[4]))
    eq("negative integer substring",query("-12"),(1,[6]))
    eq("no matches across fields",query("oakdee"),(0,[]))
    order = ",a!sortInfo('recordType!BXP Box.fields.rank',true)"
    eq("numeric sort with null first",query(sort=order),(5,[5,6,3]))
    eq("key resolves a tie across pages",query(start=4,sort=order),(5,[4,1]))

def exercise_export_text(adm, sql):
    section("Spreadsheet text and dates")
    fields = [dict(name="id",type="Integer",key=True),dict(name="memo",type="Text"),dict(name="day",type="Date")]
    c,obj = adm("POST","/suite/api/studio/objects",dict(kind="recordType",name="BXP Note",table="bxp_note",fields=fields))
    assert c == 200,obj
    values = ["=1+2","+22","-09","@name"," +4*2","-3+4","00012","12345678901234567890",'A & "B"\r\nC\rD\nE']
    assert sql("insert into appdata.bxp_note values "+",".join(f"({i},'{s}','2024-02-29')" for i,s in enumerate(values,1)))
    x = Screen(adm,kind="preview",expression="""a!gridField(showExportButton:true,pageSize:3,data:'recordType!BXP Note',
        columns:{a!gridColumn(label:"@Memo",value:fv!row['recordType!BXP Note.fields.memo']),
                 a!gridColumn(label:"Day",value:fv!row['recordType!BXP Note.fields.day'])})""")
    assert x.status == 200,x.r
    url = "/suite/api/grids/export?screen="+enc(x.r["screen"])+"&id="+enc(x.ui["#id"])
    c,data,_ = adm.raw("GET",url)
    assert c == 200,data[:200]
    expected = [["'@Memo","Day"]]+[[("'" if i in (0,3,4,5) else "")+s,"2024-02-29"] for i,s in enumerate(values)]
    eq("CSV protects text that would run as a formula, and headers",list(csv.reader(io.StringIO(data.decode("utf-8-sig"),newline=""))),expected)
    c,data,_ = adm.raw("GET",url+"&format=xlsx")
    assert c == 200,data[:200]
    import xml.etree.ElementTree as ET
    with zipfile.ZipFile(io.BytesIO(data)) as book:
        sheet = ET.fromstring(book.read("xl/worksheets/sheet1.xml"))
        check("worksheet contains no formulas",sheet.find(".//{*}f") is None)
        cells = sheet.findall(".//{*}c")
        check("all exported cells are text",len(cells)==20 and all(v.get("t")=="inlineStr" for v in cells))
    doc = adm.upload("notes.xlsx",data)
    c,r = adm("POST","/suite/api/studio/test",dict(expression=f'readexcelsheet(todocument("{doc}"),0).result'))
    assert c == 200,r
    eq("Excel reader preserves text, dates and line endings",[row["values"] for row in r["value"]],
       [["@Memo","Day"]]+[[s,"2024-02-29"] for s in values])

def exercise_large_screens(adm):
    from large_screens import screens
    section("Saving one field on a large screen")
    for name, expression in screens():
        screen = Screen(adm, kind="preview", expression=expression)
        eq(name + " opens", screen.status, 200)
        eq(name + " saves", screen.send("Entry", "Moved")[0], 200)
        eq(name + " echoes the edit", find(screen.ui, labelled("Entry"))["value"], "Moved")
        if name == "edit":
            rows = screen.ui[0]["rows"]
            eq("only the first cell changed", [r["contents"]["value"] for r in rows], ["Moved"] + [""] * 199)


if __name__ == "__main__":
    name = f"papillon-e2e-{os.getpid()}"
    nodes = []
    try:
        if not ENGINE: sys.exit("Podman or Docker is needed for the test database")
        sp.run([ENGINE, "run", "-d", "--rm", "--name", name, "-e", "POSTGRES_USER=papillon", "-e", "POSTGRES_PASSWORD=test", "-e", "POSTGRES_DB=dev", "-p", "127.0.0.1::5432", IMAGE], check=True, stdout=sp.DEVNULL)
        DBPORT = int(sp.run([ENGINE, "port", name, "5432"], check=True, capture_output=True, text=True).stdout.split(":")[-1])
        def database_dump():
            return sp.check_output([ENGINE, "exec", name, "pg_dump", "-h", "127.0.0.1", "-U", "papillon", "-d", "dev"])
        def psql(q, database="dev"):
            return sp.run([ENGINE, "exec", name, "psql", "-v", "VERBOSITY=verbose", "-h", "127.0.0.1", "-U", "papillon", "-d", database, "-c", q], capture_output=True, text=True)
        sql = lambda q: psql(q).returncode == 0
        sql_one_prod = lambda q: sp.run([ENGINE, "exec", name, "psql", "-h", "127.0.0.1", "-U", "papillon", "-d", "prod", "-tAc", q], capture_output=True, text=True).stdout.strip()
        sql_one = lambda q, database="dev": sp.run([ENGINE, "exec", name, "psql", "-h", "127.0.0.1", "-U", "papillon", "-d", database, "-tAc", q], env={**os.environ, "PGPASSWORD": "test"}, capture_output=True, text=True).stdout.strip()
        if not until(lambda: sql("select 1"), 60): sys.exit("The test database didn't start")
        sql("create database prod")
        # pg_dump comes from the same image, so nothing needs installing
        (TMP / "bin").mkdir()
        for t in ("pg_dump", "pg_restore", "psql"):
            f = TMP / "bin" / t; f.write_text(f'#!/bin/sh\nexec "{ENGINE}" run --rm {"-i " if t == "psql" else ""}--network host --security-opt label=disable -e PGPASSWORD -e PGHOST -e PGPORT -e PGUSER -e PGDATABASE -v "{TMP}:{TMP}" {IMAGE} {t} "$@"\n'); f.chmod(0o755)
        exercise_console_package()
        exercise_packages()
        exercise_pressure()
        main()
    except AssertionError as e: check("the scenario ran to the end", False, e); import traceback; traceback.print_exc()
    finally:
        if os.environ.get("KEEP"): print(f"\nLeft running: {TMP}, container {name}")
        else:
            for h in TMP.iterdir():
                if (h / "conf").is_dir(): sp.run([BIN, "stop"], env={**os.environ, "PAPILLON_HOME": str(h)}, capture_output=True)
            sp.run([ENGINE, "rm", "-f", name], capture_output=True) if ENGINE else None
            if not failed: shutil.rmtree(TMP, ignore_errors=True)
            else: print(f"\nLogs are in {TMP}")
    print(f"\n{passed} passed, {len(failed)} failed" + "".join(f"\n  {f}" for f in failed)); sys.exit(bool(failed))
