#!/usr/bin/env python3
"""Sends damaged requests to every address the server's source names, signed in as an administrator, and expects a
clear refusal each time: no crash, no "something went wrong", no database error.

Usage: tests/damaged.py [requests, 10000 by default] [seed]. Needs cargo build, and Podman or Docker for a throwaway PostgreSQL."""
import http.client, json, os, random, re, shutil, socket, subprocess as sp, sys, tempfile, time, uuid
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from urllib.parse import quote

ROOT = Path(__file__).resolve().parent.parent
BIN = ROOT / "target/debug/papillon"
COUNT, SEED = int((sys.argv + ["", ""])[1] or 10000), int((sys.argv + ["", ""])[2] or 1)
ENGINE = os.environ.get("CONTAINER_ENGINE") or shutil.which("podman") or shutil.which("docker")
SOURCE = {p.name: p.read_text() for p in (ROOT / "crates/server/src").glob("*.rs")}
# Left alone because they sign the test out, change who may sign in, or reach other machines
SKIP = re.compile(r"/(login|logout|password|two-step|idps|settings/\w|oauth|zone|scim|reset)|/admin/users/admin")
PREFIX = {"http.rs": "", "studio.rs": "studio/", "design.rs": "studio/", "admin.rs": "admin/"}


def routes():
    """Every (method, path parts) in the source. A part in quotes is itself, any other is an ID or a name."""
    out = set()
    for f, prefix in PREFIX.items():
        for methods, path in re.findall(r'\(((?:"[A-Z]+"(?: \| )?)+), \[([^\]]*)\]\)', SOURCE[f]):
            parts = re.findall(r'"([^"]+)"', path) if " @ (" in path else None
            parts = [x.strip() for x in re.sub(r"\w+ @ \(([^)]*)\)", lambda m: m[1].split("|")[0], path).split(",") if x.strip() and ".." not in x]
            for m in re.findall(r"[A-Z]+", methods): out.add((m, prefix, tuple(parts)))
    return sorted(out)


# Names the server looks for in what it is sent, so a request gets past the first check now and then
KEYS = sorted({k for t in SOURCE.values() for k in re.findall(r'(?:\bj|\bb|body|meta|\bs|\bq)(?:\[|\(|\.q\()"([A-Za-z_]\w*)"', t)})
ODD = ["", " ", "a\0b", "\0", "\ud83e\udd8b" * 40, "x" * 9000, "'; drop table pp_user; --", "../../etc/passwd", "%", "\\", "0", "-1", "9" * 30, "1e999", "NaN", "null",
       "2026-02-30", "0001-01-01T00:00:00Z", "999999-12-31", "#\"" + "0" * 36 + "\"", "=now()", "=1/0", "a!textField(", "ri!x", "=" + "(" * 300, "true", "UTC", "admin", "Asia/Nowhere",
       0, -1, 1, 2**31, 2**63, -2**63, 2**64, 1.5, 1e308, True, False, None, [], {}, [[]], [None], {"": None}, {"#t": "Date", "#v": "x"}, {"#t": "nope"}, {"#id": 1}]


class Server:
    def __init__(self):
        self.tmp = Path(tempfile.mkdtemp(prefix="papillon-damaged-")); self.name = "papillon-damaged-" + uuid.uuid4().hex[:8]
        sp.run([ENGINE, "run", "-d", "--rm", "--name", self.name, "-p", "127.0.0.1::5432", "-e", "POSTGRES_USER=papillon", "-e", "POSTGRES_PASSWORD=test", "docker.io/library/postgres:17",
                "-c", "fsync=off"], check=True, stdout=sp.DEVNULL)
        db = sp.run([ENGINE, "port", self.name, "5432"], check=True, capture_output=True, text=True).stdout.split(":")[-1].strip()
        with socket.socket() as s: s.bind(("127.0.0.1", 0)); self.port = s.getsockname()[1]
        self.env = {**{k: v for k, v in os.environ.items() if not k.startswith("PAPILLON_")}, "PAPILLON_HOME": str(self.tmp)}
        until = time.time() + 40
        while sp.run([ENGINE, "exec", self.name, "pg_isready", "-h", "127.0.0.1", "-U", "papillon"], capture_output=True).returncode:
            if time.time() > until: raise SystemExit("PostgreSQL didn't start")
            time.sleep(.3)
        self.cli("configure", "--unattended", *[x for k, v in {"server.port": self.port, "db.host": "127.0.0.1", "db.port": db, "db.name": "papillon", "db.user": "papillon",
                 "db.password": "test", "node.name": "a", "log.stdout": "false"}.items() for x in ("--set", f"{k}={v}")])
        self.cli("migrate"); self.cli("user", "add", "admin", "--role", "admin", "--password-stdin", stdin=PASSWORD + "\n")
        self.log = open(self.tmp / "out.log", "wb"); self.p = sp.Popen([str(BIN), "serve"], env=self.env, stdout=self.log, stderr=self.log)

    def cli(self, *a, stdin=None):
        r = sp.run([str(BIN), *a], env=self.env, input=stdin, capture_output=True, text=True, timeout=120)
        if r.returncode: raise SystemExit(f"papillon {a[0]}: {r.stdout}{r.stderr}")
        return r.stdout

    def call(self, method, path, body=None, headers={}):
        c = http.client.HTTPConnection("127.0.0.1", self.port, timeout=60)
        c.request(method, path, body, headers); r = c.getresponse(); raw = r.read(); cookie = r.getheader("Set-Cookie", ""); c.close()
        return r.status, raw, cookie

    def sign_in(self):
        s, raw, cookie = self.call("POST", "/suite/api/login", json.dumps({"username": "admin", "password": PASSWORD}), {"Content-Type": "application/json"})
        if s != 200: raise SystemExit(f"Can't sign in: {s} {raw[:200]}")
        return {"Cookie": cookie.split(";")[0], "X-CSRF": json.loads(raw)["csrf"], "Content-Type": "application/json"}

    def stop(self):
        self.p.terminate()
        try: self.p.wait(20)
        except sp.TimeoutExpired: self.p.kill()
        sp.run([ENGINE, "stop", "-t", "1", self.name], capture_output=True); shutil.rmtree(self.tmp, ignore_errors=True)


PASSWORD = "Damaged " + uuid.uuid4().hex + "!9A"
server = Server()
try:
    until = time.time() + 40
    while True:
        try:
            if server.call("GET", "/health/ready")[0] == 200: break
        except OSError: pass
        if time.time() > until or server.p.poll() is not None: raise SystemExit("The server didn't start: " + (server.tmp / "out.log").read_text()[-2000:])
        time.sleep(.3)
    signed = server.sign_in()
    server.cli("deploy", "import", str(ROOT / "examples/equipment-requests.zip"), "--name", "Damaged", "--url", f"http://127.0.0.1:{server.port}",
               "--key", json.loads(server.call("POST", "/suite/api/admin/keys", json.dumps(dict(name="load", username="admin")), signed)[1])["key"])
    get = lambda p: json.loads(server.call("GET", "/suite/api/" + p, headers=signed)[1])
    real = [o["uuid"] for o in get("studio/objects")]
    print(f"{len(real)} objects, {len(routes())} routes, {len(KEYS)} names")
    form = json.loads(server.call("POST", "/suite/api/screen", json.dumps(dict(kind="page", site="equipment", page="new")), signed)[1])
    R = random.Random(SEED)

    def value(r, depth=0):
        x = r.random()
        if x < .5 or depth > 2: return r.choice(ODD)
        if x < .7: return r.choice(real)
        if x < .8: return form.get("screen")
        if x < .9: return [value(r, depth + 1) for _ in range(r.randrange(4))]
        return {r.choice(KEYS): value(r, depth + 1) for _ in range(r.randrange(8))}

    def request(r):
        method, prefix, parts = r.choice(ALL)
        near = NEAR[prefix or parts[0]]
        path = "/suite/api/" + prefix + "/".join(p.strip('"') if p.startswith('"') else quote(str(r.choice(real) if r.random() < .6 else value(r, 3)), safe="", errors="replace") for p in parts)
        if r.random() < .4: path += "?" + "&".join(f"{r.choice(near)}={quote(str(value(r, 3)), safe='', errors='replace')}" for _ in range(r.randrange(1, 5)))
        body = None
        if method != "GET":
            j = {k: value(r) for k in r.sample(near, r.randrange(min(len(near), 14)))} if r.random() < .9 else value(r)
            if (prefix, parts[:1]) == ("", ('"event"',)): j = {"screen": form["screen"], "revision": 0, "id": r.randrange(40), "value": value(r), **(j if isinstance(j, dict) and r.random() < .3 else {})}
            body = json.dumps(j)
            if r.random() < .05: body = body[:r.randrange(len(body) + 1)]
        return method, path, body

    ALL = [x for x in routes() if not SKIP.search("/suite/api/" + x[1] + "/".join(p.strip('"') for p in x[2]))]
    by_file = {p: re.findall(r'"([A-Za-z_]\w{0,30})"', SOURCE[f]) for f, p in PREFIX.items()}
    NEAR = {p: sorted(set(by_file[p]) & set(KEYS)) or KEYS for p in ("studio/", "admin/")}
    for x in ALL: NEAR.setdefault(x[1] or x[2][0], KEYS if x[1] else sorted(set(by_file[""]) & set(KEYS)))
    bad, codes = [], Counter()

    def send(n):
        global signed
        r = random.Random(SEED * 1_000_003 + n); method, path, body = request(r)
        if SKIP.search(path): return
        start = time.time()
        try: status, raw, _ = server.call(method, path, body, signed)
        except (OSError, http.client.HTTPException) as e: status, raw = 0, repr(e).encode()
        took = time.time() - start
        if status == 401: signed = server.sign_in()
        codes[status] += 1
        if status == 0 or status >= 500 or took > 10: bad.append((status, round(took, 1), method, path[:200], (body or "")[:1500], raw[:300].decode("utf-8", "replace")))

    began = time.time()
    with ThreadPoolExecutor(8) as pool: list(pool.map(send, range(COUNT)))
    print(f"{COUNT} requests in {time.time() - began:.0f} s: {dict(sorted(codes.items()))}")

    # Every page of the example applications, with odd values for the fields, grids and buttons it shows
    key = json.loads(server.call("POST", "/suite/api/admin/keys", json.dumps(dict(name="more", username="admin")), signed)[1])["key"]
    for app in ("case-management", "dispatch", "tideworks", "kestrel"):
        server.cli("deploy", "import", str(ROOT / f"examples/{app}.zip"), "--name", app, "--url", f"http://127.0.0.1:{server.port}", "--key", key)
    scim = json.loads(server.call("POST", "/suite/api/admin/scim", json.dumps(dict(name="Odd")), signed)[1])["token"]
    from_api = lambda p: json.loads(server.call("GET", "/suite/api/" + p, headers=signed)[1])
    signed = server.sign_in()
    stubs = [o["uuid"] for o in from_api("studio/objects") if o["kind"] == "site"]
    sites = {}
    for u in stubs:
        d = from_api("studio/objects/" + u)["data"]
        stub = d.get("urlStub") or d.get("url")
        found = from_api(f"site/{stub}")
        def flat(l):
            for x in l:
                if x.get("url") and not x.get("pages"): yield x["url"]
                yield from flat(x.get("pages") or x.get("children") or [])
        sites[stub] = list(flat(found.get("pages", [])))
    targets = [(site, page) for site, pages in sites.items() for page in pages]
    if len(targets) < 10: raise SystemExit(f"Too few pages to test: {sites}")

    def parts(v):
        if isinstance(v, dict):
            if "#id" in v: yield v
            for x in v.values(): yield from parts(x)
        elif isinstance(v, list):
            for x in v: yield from parts(x)

    def note(status, took, method, path, body, raw):
        codes[status] += 1
        if status == 0 or status >= 500 or took > 10: bad.append((status, round(took, 1), method, path[:200], (body or "")[:1500], raw[:300].decode("utf-8", "replace")))

    def timed(method, path, body, headers):
        start = time.time()
        try: status, raw, _ = server.call(method, path, body, headers)
        except (OSError, http.client.HTTPException) as e: status, raw = 0, repr(e).encode()
        note(status, time.time() - start, method, path, body, raw)
        try: return status, json.loads(raw)
        except ValueError: return status, {}

    def visit(n):
        r = random.Random(SEED * 7_000_003 + n); site, page = targets[n % len(targets)]
        status, screen = timed("POST", "/suite/api/screen", json.dumps(dict(kind="page", site=site, page=page)), signed)
        for _ in range(12):
            shown = list(parts(screen.get("ui")))
            if not shown: return
            c = r.choice(shown); body = dict(screen=screen["screen"], revision=screen.get("revision", 0), id=c["#id"])
            x = r.random()
            if x < .6: body["value"] = r.choice([value(r), len(r.choice(["a", "ab"])), [1], [0, 1, 1], str(r.randrange(99))])
            elif x < .75: body["grid"] = r.choice([value(r), {"start": value(r)}, {"sort": [value(r)]}, {"start": 1, "search": value(r), "filters": value(r)}])
            else: body.update({k: value(r) for k in r.sample(["submit", "suggest", "page", "historyPage", "order", "key", "openIn", "refresh", "pageWidth", "draft", "value"], 2)})
            status, now = timed("POST", "/suite/api/event", json.dumps(body), signed)
            if status == 200 and now.get("ui"): screen.update(ui=now["ui"], revision=now.get("revision", 0))

    def provision(n):
        r = random.Random(SEED * 9_000_011 + n); method = r.choice(["GET", "POST", "PUT", "PATCH", "DELETE"]); kind = r.choice(["Users", "Groups", "Bulk", "Schemas", "Me"])
        names = ["schemas", "userName", "name", "active", "emails", "externalId", "displayName", "members", "Operations", "op", "path", "value", "givenName", "familyName", "primary", "groups"]
        odd = lambda: {k: value(r) for k in r.sample(names, r.randrange(1, 9))}
        body = {**odd(), **({"Operations": [{"op": r.choice(["add", "replace", "remove", 1]), "path": r.choice(["active", "members", "emails[type eq \"work\"].value", "members[value eq \"", "", value(r)]), "value": value(r)} for _ in range(3)]} if method == "PATCH" else {})}
        path = f"/suite/scim/v2/{kind}" + (f"/{quote(str(r.choice(['admin', 'nobody', value(r, 3)])), safe='', errors='replace')}" if r.random() < .6 else "")
        if method == "GET": path += "?filter=" + quote(str(r.choice(['userName eq "a"', 'userName eq "', "a co 1 and (", 'displayName eq "\\"', value(r, 3)])), errors="replace") + f"&startIndex={quote(str(value(r, 3)), errors='replace')}&count={quote(str(value(r, 3)), errors='replace')}"
        # The administrator who runs this test has to stay
        if "admin" in path and method != "GET": return
        timed(method, path, None if method == "GET" else json.dumps(body), {"Authorization": "Bearer " + scim, "Content-Type": "application/scim+json"})

    began, before = time.time(), Counter(codes); visits = max(len(targets), COUNT // 50)
    with ThreadPoolExecutor(8) as pool: list(pool.map(visit, range(visits)))
    print(f"{visits} visits to {len(targets)} pages in {time.time() - began:.0f} s: {dict(sorted((codes - before).items()))}")
    began, before = time.time(), Counter(codes)
    with ThreadPoolExecutor(8) as pool: list(pool.map(provision, range(COUNT // 10)))
    print(f"{COUNT // 10} provisioning requests in {time.time() - began:.0f} s: {dict(sorted((codes - before).items()))}")

    if server.p.poll() is not None: print("FAIL The server stopped"); bad.append(None)
    log = "\n".join(p.read_text("utf-8", "replace") for p in server.tmp.rglob("*.log*") if p.is_file())
    crashes = [l for l in log.splitlines() if "panicked" in l or "stack overflow" in l]
    if os.environ.get("DAMAGED_LOG"): Path(os.environ["DAMAGED_LOG"]).write_text(log)
    seen = set()
    for b in bad:
        if b and (k := (b[0], b[2], re.sub(r"[^/]{30,}|%\w+|\?.*", "~", b[3]))) not in seen: seen.add(k); print("FAIL", *b, sep=" | ")
    for c in sorted(set(crashes)): print("CRASH", c[:300])
    if bad or crashes: sys.exit(f"{len(bad)} bad answers, {len(crashes)} crashes (seed {SEED})")
    print("Damaged requests are refused cleanly")
finally:
    server.stop()
