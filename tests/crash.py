#!/usr/bin/env python3
"""People keep working while the nodes, or with DATABASE=1 the database, are killed. Every request must end up saved, exactly once.

Used by tests/crash.sh, and by tests/upgrade.sh, which sets NEW_IMAGE to replace each node once instead. Each change carries a key and is sent again until it is answered, as the browser does."""
import http.client, json, os, subprocess, sys, threading, time, uuid
from datetime import date, timedelta
from pathlib import Path
sys.path.insert(0, str(Path(__file__).parent.parent / "tools"))
from load import component

HOST, PORT, ENGINE, NAME, SECONDS = sys.argv[1], int(sys.argv[2]), sys.argv[3], sys.argv[4], int(sys.argv[5])
PASSWORD = os.environ["PAPILLON_LOAD_PASSWORD"]
over = threading.Event(); sent, again, wrong = [], [0], []


class Person:
    def __init__(self, name):
        self.name, self.headers = name, {"Content-Type": "application/json"}
        r, cookie = self.call("login", dict(username=name, password=PASSWORD))
        self.headers.update({"Cookie": cookie.split(";")[0], "X-CSRF": r["csrf"]})

    def call(self, path, body=None):
        until = time.time() + 60
        while True:
            try:
                c = http.client.HTTPConnection(HOST, PORT, timeout=20)
                c.request("GET" if body is None else "POST", "/suite/api/" + path, None if body is None else json.dumps(body), self.headers)
                r = c.getresponse(); raw = r.read(); cookie = r.getheader("Set-Cookie", ""); c.close()
                if r.status == 200: return json.loads(raw), cookie
                if r.status not in (502, 503, 504): raise RuntimeError(f"{self.name} {path}: HTTP {r.status} {raw[:200]}")
            except (OSError, http.client.HTTPException): pass
            if time.time() > until: raise RuntimeError(f"{self.name} {path}: no answer for a minute")
            again[0] += 1; time.sleep(0.2)

    def event(self, screen, label, value=None):
        r, _ = self.call("event", dict(screen=screen["screen"], revision=screen.get("revision", 0), id=component(screen["ui"], label)["#id"], value=value, key=uuid.uuid4().hex))
        if r.get("problems"): raise RuntimeError(f"{label}: {r['problems']}")
        if r.get("ui"): screen.update(ui=r["ui"], revision=r["revision"])
        return r

    def work(self):
        while not over.is_set():
            title = "Crash " + uuid.uuid4().hex
            form, _ = self.call("screen", dict(kind="page", site="equipment", page="new"))
            for label, value in [("Title", title), ("Category", 1), ("Quantity", 1), ("Estimated cost", 1500),
                                 ("Needed by", (date.today() + timedelta(days=7)).isoformat()), ("Reason", "Crash test")]: self.event(form, label, value)
            if self.event(form, "Send request").get("done") is not True: raise RuntimeError("The form didn't finish")
            sent.append(title)
            mine = [t for t in self.call("tasks")[0] if t["process"] == "Request: " + title and t["name"] == "Approve request"]
            if len(mine) != 1: raise RuntimeError(f"{len(mine)} approvals for {title}")
            task, _ = self.call("screen", dict(kind="task", id=mine[0]["id"]))
            self.event(task, "Approve")


def guarded(p):
    try: p.work()
    except Exception as e: wrong.append(str(e)); over.set()


def ask(sql): return subprocess.run([ENGINE, "exec", f"{NAME}-db", "psql", "-U", "papillon", "-d", "papillon", "-tAc", sql], check=True, capture_output=True, text=True).stdout.strip()
def engine(*a): subprocess.run([ENGINE, *a], check=True, stdout=subprocess.DEVNULL)


def replace(node, image):
    """Stops a node as an operator would and starts the new version in its place, with the same settings."""
    old = json.loads(subprocess.run([ENGINE, "inspect", node], check=True, capture_output=True, text=True).stdout)[0]["Config"]["Env"]
    settings = [x for e in old if e.startswith("PAPILLON_") for x in ("-e", e)]
    engine("stop", "-t", "60", node); engine("rm", node)
    engine("run", "-d", "--name", node, "--network", NAME, "--network-alias", "node-" + node[-1], *settings, image)


people = [Person(f"load{i}") for i in range(1, 7)]
threads = [threading.Thread(target=guarded, args=(p,)) for p in people]
for t in threads: t.start()
end, kills, new = time.time() + SECONDS, 0, os.environ.get("NEW_IMAGE")
database = os.environ.get("DATABASE") == "1"
started = {n: subprocess.run([ENGINE, "inspect", "-f", "{{.State.StartedAt}}", f"{NAME}-{n}"], check=True, capture_output=True, text=True).stdout for n in "ab"}
while (kills < 2 if new else time.time() < end) and not over.is_set():
    node = f"{NAME}-{'ab'[kills % 2]}"
    if new: time.sleep(10); replace(node, new)
    elif database and kills % 2:
        # As a failover or a firewall would: every connection breaks, in the middle of whatever it was doing
        time.sleep(4); ask("select count(pg_terminate_backend(pid)) from pg_stat_activity where pid<>pg_backend_pid() and backend_type='client backend'")
    elif database: time.sleep(4); engine("kill", "-s", "KILL", NAME + "-db"); time.sleep(5); engine("start", NAME + "-db")
    else: time.sleep(4); engine("kill", "-s", "KILL", node); time.sleep(3); engine("start", node)
    kills += 1
    # Both nodes stay up without the database, and work again by themselves
    if database:
        up = {n: subprocess.run([ENGINE, "inspect", "-f", "{{.State.StartedAt}}", f"{NAME}-{n}"], check=True, capture_output=True, text=True).stdout for n in "ab"}
        if up != started: wrong.append("a node restarted")
    # The other node is next: give this one time to come back
    for _ in range(60):
        if subprocess.run([ENGINE, "exec", node, "papillon", "health"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL).returncode == 0: break
        time.sleep(0.5)
    time.sleep(10 if new else 2)
over.set()
for t in threads: t.join()
time.sleep(5)


print(f"{len(sent)} requests by {len(people)} people, {kills} nodes {'replaced' if new else 'or connections killed' if database else 'killed'}, {again[0]} calls sent again")
rows = dict(x.rsplit("|", 1) for x in ask("select title||'|'||count(*) from appdata.eq_request where title like 'Crash %' group by title").splitlines())
runs = dict(x.rsplit("|", 1) for x in ask("select name||'|'||count(*)||' '||string_agg(status,',') from pp_process where name like 'Request: Crash %' group by name").splitlines())
missing = [t for t in sent if t not in rows]
double = [t for t, n in rows.items() if n != "1"] + [t for t, n in runs.items() if not n.startswith("1 ")]
unfinished = [t for t in sent if runs.get("Request: " + t) != "1 completed"]
for what, found in [("errors", wrong), ("requests lost", missing), ("requests saved twice", double), ("processes not finished", unfinished)]:
    print(f"  {'FAIL' if found else 'ok  '}  {what}: {len(found)} {found[:3] if found else ''}")
if not sent or not kills or wrong or missing or double or unfinished: sys.exit(1)
