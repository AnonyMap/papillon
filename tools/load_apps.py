#!/usr/bin/env python3
"""python3 tools/load_apps.py [binary] — disposable e2e database, three sample apps."""
import os, re, shutil, statistics, subprocess, sys, time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tests"))
import e2e as t

name = f"papillon-load-{os.getpid()}"
def sql(query):
    return subprocess.check_output([t.ENGINE, "exec", name, "psql", "-XqAt", "-v", "ON_ERROR_STOP=1",
        "-h", "127.0.0.1", "-U", "papillon", "-d", "dev", "-c", query], text=True).strip()

def measure(client, **args):
    samples = []
    for _ in range(12):
        start = time.perf_counter()
        screen = t.Screen(client, **args)
        samples.append((time.perf_counter() - start)*1000)
        assert screen.status == 200 and screen.ui, screen.r
    print(args["kind"], round(statistics.median(samples[2:]), 2), "ms", len(screen.text()), "chars")

def load(node):
    def cli(*args):
        result = node.cli(*args)
        if result.returncode: raise RuntimeError(result.stderr)
        return result.stdout
    node.configure().check_returncode()
    cli("start")
    node.cli("user","add","admin","--role","admin","--password-stdin",stdin="benchmark password 9\n").check_returncode()
    key = re.search(r"\S{30,}", cli("key","add","load","--user","admin"))[0]

    apps = [("case-management","cm_case","cases","team-cases"),
            ("common-ground","gf_proposal","grants","overview"),
            ("building-compliance","bc_site","compliance","dashboard")]
    for app, table, site, page in apps:
        root = t.ROOT / "examples" / app
        result = cli("deploy","import",root.with_suffix(".zip"),"--name",app,"--url",node.url,"--key",key)
        assert "COMPLETED" in result, result
        sql(root.with_suffix(".sql").read_text())
    sql("""insert into appdata.cm_case(id,number,title,casetypeid,status,priority,openedby,requester,team,openedat)
        select i,'R-'||i,'Repair '||i,(select id from appdata.cm_case_type where name='Repair'),
        'Open','Normal','rita','rita',(select uuid from pp_object where name='CM North Team'),now()
        from generate_series(1,3000) i""")
    for table, n in [("gf_proposal",8),("bc_site",6)]:
        sql(f"""insert into appdata.{table}
            select (jsonb_populate_record(null::appdata.{table}, to_jsonb(t)||jsonb_build_object('id',i))).*
            from generate_series({n+1},3000) i join appdata.{table} t on t.id=1+(i-1)%{n}""")
    for user in ("ivan", "nora", "rita"):
        cli("user", "add", user, "--first-name", user.title(), "--last-name", "Test")
    sql("analyze")
    users = iter([("nate","CM North Team"), ("val","GF Trustees"), ("carla","BC Compliance Officers")])
    for (app,table,site,page),record in zip(apps,["CM Case","GF Proposal","BC Site"]):
        print(app,sql(f"select count(*) from appdata.{table}"),"rows")
        uuid = sql(f"select uuid from pp_object where kind='recordType' and name='{record}'")
        user,group = next(users)
        extra = ["--group","CM Everyone"] if user == "nate" else []
        node.cli("user","add",user,"--group",group,*extra,"--password-stdin",stdin="benchmark password 9\n").check_returncode()
        client = t.Client(node,user,"benchmark password 9")
        measure(client,kind="page",site=site,page=page)
        measure(client,kind="recordList",type=uuid)

def ready():
    try:
        return sql("select 1") == "1"
    except subprocess.CalledProcessError:
        return False

started = False
try:
    subprocess.run([t.ENGINE,"run","-d","--rm","--name",name,"-e","POSTGRES_USER=papillon",
                    "-e","POSTGRES_PASSWORD=test","-e","POSTGRES_DB=dev","-p","127.0.0.1::5432",t.IMAGE],check=True)
    started = True
    t.DBPORT = int(subprocess.check_output([t.ENGINE,"port",name,"5432"],text=True).split(":")[-1])
    if not t.until(ready, 60): raise RuntimeError("Database did not start")
    node = t.Node("load","dev")
    load(node)
finally:
    if "node" in globals(): node.cli("stop")
    if started: subprocess.run([t.ENGINE,"rm","-f",name])
    shutil.rmtree(t.TMP,ignore_errors=True)
