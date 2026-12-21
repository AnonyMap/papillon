"""Run after cargo build. Uses its own PostgreSQL: a container, or initdb, pg_ctl and psql from PATH."""
import base64
import getpass
import json
import os
from pathlib import Path
import socket
import shutil
import subprocess as sp
import tempfile
import time
import urllib.request
from urllib.error import HTTPError
from concurrent.futures import ThreadPoolExecutor

binary = Path(__file__).resolve().parents[3] / "target/debug/papillon"
with socket.socket() as sock:
    sock.bind(("127.0.0.1", 0))
    port = sock.getsockname()[1]


def cli(*args, pw=None, ok=True, **extra):
    r = sp.run([binary, *args], env={**env, **extra}, input=pw, text=True, capture_output=True, timeout=30)
    assert (r.returncode == 0) == ok, (args, r.stdout, r.stderr)
    return r.stdout if ok else r.stderr


def review(*args, **extra):
    """The security check's report. It exits with an error while any check fails, as they do here."""
    r = sp.run([binary, "security", "check", "--json", *args], env={**env, **extra}, text=True, capture_output=True, timeout=30)
    report = json.loads(r.stdout)
    assert (r.returncode != 0) == any(c["status"] == "fail" for c in report["checks"]), r.stderr
    return report


def sql(stmt):
    return sp.check_output([*psql, "-XAtq", "-v", "ON_ERROR_STOP=1", "-c", stmt], text=True, timeout=30).strip()


def request(path, body=None, headers=None, status=200, method=None):
    req = urllib.request.Request(f"http://127.0.0.1:{port}" + path,
        None if body is None else json.dumps(body).encode(),
        {"Content-Type": "application/json", **(headers or {})}, method=method)
    try:
        response = urllib.request.urlopen(req, timeout=10)
    except HTTPError as e:
        response = e
    data = json.load(response)
    assert response.status == status, (path, response.status, data)
    return data, response.headers


def metric(name):
    with urllib.request.urlopen(f"http://127.0.0.1:{port}/metrics", timeout=10) as r:
        return next(line.split()[-1] for line in r.read().decode().splitlines() if line.startswith(name + " "))


password = "Strong!12345word"
second = "Better!12345word"


def login(name="tester", pw=password, status=200):
    data, h = request("/suite/api/login", {"username": name, "password": pw}, status=status)
    if status == 200:
        return data, {"Cookie": h["set-cookie"].split(";")[0], "X-CSRF": data["csrf"]}


def test():
    # A previous installation has unchained audit records and login history.
    sql("""create table pp_audit(id bigserial primary key, at timestamptz not null default now(),
        username text not null, action text not null, target text not null default '', detail text not null default '');
        insert into pp_audit(username,action,at) values('old','legacy',now()-interval '100 days'),
        ('retained','legacy-recent',now())""")
    cli("migrate")
    cli("audit", "verify")
    digest = sql("select digest from pp_audit where id=2")
    assert len(digest) == 64
    cli("migrate")
    assert sql("select digest from pp_audit where id=2") == digest
    cli("user", "add", "weak", "--password-stdin", pw="lowercaseonly", ok=False)
    cli("user", "add", "tester", "--password-stdin", pw=password)
    cli("user", "add", "past", "--expires", "2000-01-01", "--password-stdin", pw=password)
    cli("user", "add", "future", "--expires", "2099-01-01", "--password-stdin", pw=password)
    for user in ("dormant", "emergency", "boss"):
        cli("user", "add", user, "--role", "admin" if user == "boss" else "user")
    sql("update pp_user set created_at=now()-interval '36 days' where username in ('boss','emergency','dormant')")
    cli("user", "add", "operator", "--role", "admin", "--password-stdin", pw=password)
    server = sp.Popen([binary, "serve"], env=env)
    try:
        for _ in range(100):
            if server.poll() is not None:
                raise RuntimeError("server exited")
            if sql("select active from pp_user where username='dormant'") == "f":
                break
            time.sleep(.1)
        assert sql("select string_agg(username,',' order by username) from pp_user where not active") == "dormant,past"
        assert sql("select count(*) from pp_audit where action='user-deactivate'") == "2"
        assert sql("select count(*) from pp_audit where action='account-expiry'") == "2"
        assert sql("select count(*) from pp_audit where action='legacy'") == "0"
        assert sql("select digest from pp_audit where id=2") == digest
        login("past", status=401)
        key = cli("key", "add", "automation", "--user", "future").strip()
        request("/suite/api/me", headers={"appian-api-key": key})
        _, future = login("future")
        sql("update pp_user set expires_on=current_date-1 where username='future'")
        request("/suite/api/me", headers=future, status=401)
        request("/suite/api/me", headers={"appian-api-key": key}, status=401)
        cli("key", "add", "expired", "--user", "future", ok=False)
        key_id = sql("select id from pp_api_key where username='future'")
        cli("key", "revoke", key_id)
        assert key not in sql("select string_agg(target||detail,',') from pp_audit")
        temp = cli("user", "reset", "emergency").split("One-time password: ")[1].strip()
        data, temporary = login("emergency", temp)
        assert data["user"]["must_change"]
        request("/suite/api/password", {"old": temp, "new": password}, temporary)
        first, old = login()
        assert first["signIn"] == {"at": None, "failed": 0}
        login(pw="bad", status=401)
        data, recent = login()
        assert data["signIn"]["at"] and data["signIn"]["failed"] == 1
        _, current = login()
        request("/suite/api/me", headers=old, status=401)
        request("/suite/api/me", headers=recent)
        change = {"old": password, "new": second}
        request("/suite/api/password", change, current, 400)
        sql("update pp_user set password_at=now()-interval '61 days' where username='tester'")
        data, current = login()
        assert data["user"]["must_change"]
        request("/suite/api/task-email", headers=current, status=403)
        request("/suite/api/password", change, current)
        sql("update pp_user set password_at=now()-interval '2 days' where username='tester'")
        request("/suite/api/password", {"old": second, "new": password}, current, 400)
        cli("user", "reset", "tester", "--password-stdin", pw=password, ok=False)
        request("/suite/api/logout", {}, current)
        request("/suite/api/me", headers=current, status=401)
        with ThreadPoolExecutor(3) as workers:
            list(workers.map(lambda _: login(pw=second), range(3)))
        assert sql("select count(*) from pp_session where username='tester'") == "2"
        cli("audit", "verify")
        for profile in ("dod", "fedramp-moderate"):
            report = review("--profile", profile)
            states = {r["name"]: r["status"] for r in report["checks"]}
            assert report["profile"] == profile and states["https"] == "fail" and states["audit"] == "pass"
            assert states["sessions"] == "pass" and states["notice"] == "fail"
            assert states["idle"] == "fail" and states["passwords"] == "fail"
            assert states["lockout"] == ("fail" if profile == "dod" else "pass")
            # boss is an administrator nobody has used for 36 days
            assert states["ai"] == "pass" and states["inactive"] == "warn"
            assert "boss" in next(r for r in report["checks"] if r["name"] == "inactive")["detail"]
            assert states["siem"] in ("pass", "warn", "fail") and "fips" in states
        cli("security", "check", ok=False)
        cli("security", "check", "--profile", "unknown", ok=False)
        # Hiding the password form still allows native passwords.
        report = review(PAPILLON_LOGIN_PASSWORDS="false")
        assert next(r for r in report["checks"] if r["name"] == "passwords")["status"] == "fail"
        report = review(PAPILLON_SERVER_URL="https://127.0.0.1:1",
            PAPILLON_LOGIN_NOTICE="Acceptable use", PAPILLON_PASSWORD_MIN_LENGTH="15",
            PAPILLON_SESSION_IDLE_MINUTES="15", PAPILLON_SESSION_ADMIN_IDLE_MINUTES="15",
            PAPILLON_LOGIN_MAX_FAILURES="3", PAPILLON_AI_PROVIDER="openai", PAPILLON_AI_MODEL="test", PAPILLON_AI_URL="https://example.org", PAPILLON_AI_CALLS_PER_USER_HOUR="0")
        states = {r["name"]: r["status"] for r in report["checks"]}
        assert states["https"] == "warn"  # Nothing answers there
        assert all(states[key] == "pass" for key in ("notice", "passwords", "idle", "lockout"))
        assert states["ai"] == "fail"
        _, admin = login("operator")
        path = "/suite/api/admin/settings/login.notice"
        request(path, {"value": "System use notice"}, admin, method="PUT")
        report = review()
        assert next(r for r in report["checks"] if r["name"] == "notice")["status"] == "pass"
        request(path, headers=admin, method="DELETE")
        # What changed is in the chain, without the new email address
        request("/suite/api/admin/users/tester", {"role": "designer", "email": "t@example.org"}, admin, method="PUT")
        assert sql("select detail from pp_audit where action='user-change' order by id desc limit 1") == "role user to designer, email changed"
        assert sql("select detail from pp_audit where action='setting.change' order by id desc limit 1") == "System use notice"
        # Expiry dates can change after the account is made
        users = "/suite/api/admin/users/"
        request(users + "tester", {"expires": "2000-01-01"}, admin, status=400, method="PUT")
        request(users + "tester", {"expires": "soon"}, admin, status=400, method="PUT")
        request(users + "operator", {"expires": "2099-01-01"}, admin, status=400, method="PUT")
        request(users + "operator", {"role": "designer"}, admin, status=400, method="PUT")
        request(users + "tester", {"expires": "2099-01-01"}, admin, method="PUT")
        assert sql("select detail from pp_audit where action='user-change' order by id desc limit 1") == "expires none to 2099-01-01"
        request(users + "tester", {"email": "t2@example.org"}, admin, method="PUT")
        assert sql("select expires_on from pp_user where username='tester'") == "2099-01-01"
        request(users + "tester", {"expires": ""}, admin, method="PUT")
        assert sql("select expires_on is null from pp_user where username='tester'") == "t"
        sql("update pp_user set expires_on=current_date-1,active=false where username='future'")
        # The form sends a passed date back unchanged
        request(users + "future", {"expires": sql("select expires_on from pp_user where username='future'"), "department": "Stores"}, admin, method="PUT")
        # Turning an expired account back on clears the old date, and the record says so
        request(users + "future", {"active": True}, admin, method="PUT")
        assert sql("select active and expires_on is null from pp_user where username='future'") == "t"
        assert " to none" in sql("select detail from pp_audit where action='user-change' order by id desc limit 1")
        # Basic calls: one record an hour, and the failures stay for the next browser sign-in
        basic = lambda pw: {"Authorization": "Basic " + base64.b64encode(f"tester:{pw}".encode()).decode()}
        request("/suite/webapi/none", headers=basic("wrong"), status=401)
        for _ in range(3):
            request("/suite/webapi/none", headers=basic(second), status=404)
        assert sql("select count(*) from pp_audit where username='tester' and target='basic'") == "1"
        assert login(pw=second)[0]["signIn"]["failed"] == 1
        token = request("/suite/api/admin/scim", {"name": "Directory"}, admin)[0]["token"]
        assert token not in sql("select string_agg(target||detail,',') from pp_audit")
        assert sql("select detail from pp_audit where action='scim-token-create'") == "Directory"
        # An audited transaction that stays open doesn't keep others from signing in
        slow = sp.Popen([*psql, "-XAtq", "-c", "begin; insert into pp_audit(username,action) values('slow','open')",
                         "-c", "select pg_sleep(6)", "-c", "commit"], stdout=sp.DEVNULL)
        while sql("select count(*) from pg_stat_activity where query like 'select pg_sleep%'") == "0":
            time.sleep(.05)
        began = time.monotonic()
        login(pw=second)
        assert time.monotonic() - began < 4 and slow.poll() is None
        assert slow.wait(20) == 0
        cli("audit", "verify")
        assert sql("select max(chain_pos)=(select chain_pos from pp_audit where username='slow') from pp_audit") == "t"
        revoked = cli("key", "add", "revoked", "--user", "tester").strip()
        _, leaving = login(pw=second)
        cli("user", "add", "departed", "--password-stdin", pw=password)
        _, departed = login("departed")
        cli("user", "add", "prober", "--password-stdin", pw=password)
        failures = lambda: int(metric("papillon_audit_failures_total"))
        assert failures() == 0
        old_sessions = sql("select string_agg(hash,',' order by hash) from pp_session")
        sql("alter table pp_audit add constraint reject_audit check(false) not valid")
        request(path, {"value": "Must roll back"}, admin, status=500, method="PUT")
        assert sql("select count(*) from pp_setting where key='config.login.notice'") == "0"
        cli("user", "add", "rollback", ok=False)
        assert sql("select count(*) from pp_user where username='rollback'") == "0"
        login(pw=second, status=500)
        assert request("/health/ready")[0]["auditWarning"]
        assert sql("select string_agg(hash,',' order by hash) from pp_session") == old_sessions
        # Taking access away works without a record. Anything else sent along doesn't
        request("/suite/api/logout", {}, leaving)
        request("/suite/api/me", headers=leaving, status=401)
        users = "/suite/api/admin/users/departed"
        request(users, {"active": False, "role": "designer"}, admin, status=500, method="PUT")
        request("/suite/api/me", headers=departed)
        request(users, {"active": False}, admin, method="PUT")
        request("/suite/api/me", headers=departed, status=401)
        key_id = sql("select id from pp_api_key where name='revoked'")
        request("/suite/api/admin/keys/" + key_id, headers=admin, method="DELETE")
        request("/suite/api/me", headers={"appian-api-key": revoked}, status=401)
        assert sql("select count(*) from pp_audit where action='api-key-delete' and target='%s'" % key_id) == "0"
        assert failures() >= 5
        sql("alter table pp_audit drop constraint reject_audit")
        # The alarm ends once a record has been linked into the chain after it. The count stays
        _, ending = login(pw=second)
        def warning_ends():
            for _ in range(40):
                if not request("/health/ready")[0]["auditWarning"]: return True
                login("prober")
                time.sleep(0.5)
        assert warning_ends() and failures() >= 5
        # Linking at commit can fail after the row went in. The action is undone and the alarm raised
        before = failures()
        sql("alter table pp_audit_head add constraint stuck check(pos < 0) not valid")
        login("prober", status=500)
        assert request("/health/ready")[0]["auditWarning"] and failures() > before
        # An insert alone doesn't end it
        login("prober", status=500)
        assert request("/health/ready")[0]["auditWarning"]
        sql("alter table pp_audit_head drop constraint stuck")
        assert warning_ends()
        # The same when the chain itself can't be linked
        sql("alter table pp_audit_head rename to hidden_head")
        sql("create view pp_audit_head as select * from hidden_head where false")
        request("/suite/api/admin/zone", {"zone": "GMT"}, admin, status=400, method="PUT")
        request("/suite/api/logout", {}, ending)
        request("/suite/api/me", headers=ending, status=401)
        sql("drop view pp_audit_head")
        sql("alter table hidden_head rename to pp_audit_head")
        cli("audit", "verify")
        # A record added behind the chain's back is found
        sql("alter table pp_audit disable trigger pp_chain_insert")
        row = sql("insert into pp_audit(username,action) values('x','unlinked') returning id")
        sql("alter table pp_audit enable trigger pp_chain_insert")
        assert f"row {row}" in cli("audit", "verify", ok=False)
        sql(f"delete from pp_audit where id={row}")
        cli("audit", "verify")
        row = sql("update pp_audit set detail='changed' where chain_pos=(select min(chain_pos) from pp_audit) returning id")
        assert f"row {row}" in cli("audit", "verify", ok=False)
        # Migration must never silently repair a changed row.
        cli("migrate")
        report = review()
        assert next(r for r in report["checks"] if r["name"] == "audit")["status"] == "fail"
        sql("update pp_audit set detail='' where id=2")
        cli("audit", "verify")
        tail = sql("delete from pp_audit where chain_pos=(select max(chain_pos) from pp_audit) returning id")
        assert f"row {tail}" in cli("audit", "verify", ok=False)
        print("Security workflows passed")
    finally:
        server.terminate()
        server.wait(timeout=15)


with tempfile.TemporaryDirectory() as root:
    env = {k: v for k, v in os.environ.items() if not k.startswith("PAPILLON_")}
    env.update(PAPILLON_HOME=root, PAPILLON_DB_HOST=root, PAPILLON_DB_USER=getpass.getuser(),
               PAPILLON_DB_NAME="postgres", PAPILLON_SERVER_PORT=str(port), PAPILLON_SERVER_DRAIN_SECONDS="0",
               PAPILLON_SECRET_KEY="isolated test key", PAPILLON_PASSWORD_REQUIRE_CLASSES="4",
               PAPILLON_PASSWORD_HISTORY="5", PAPILLON_PASSWORD_MIN_AGE_DAYS="1", PAPILLON_PASSWORD_MAX_AGE_DAYS="60",
               PAPILLON_ACCOUNT_INACTIVE_DAYS="35", PAPILLON_ACCOUNT_INACTIVE_EXEMPT="Emergency",
               PAPILLON_SESSION_MAX_CONCURRENT="2", PAPILLON_AUDIT_RETENTION_DAYS="90")
    engine = os.environ.get("CONTAINER_ENGINE") or shutil.which("podman") or shutil.which("docker")
    if not shutil.which("initdb"):
        name = f"papillon-security-{os.getpid()}"
        sp.run([engine, "run", "-d", "--rm", "--name", name, "-e", "POSTGRES_PASSWORD=test", "-p", "127.0.0.1::5432",
                "docker.io/library/postgres:17"], check=True, stdout=sp.DEVNULL)
        try:
            mapped = sp.check_output([engine, "port", name, "5432"], text=True).split(":")[-1].strip()
            env.update(PAPILLON_DB_HOST="127.0.0.1", PAPILLON_DB_PORT=mapped, PAPILLON_DB_USER="postgres", PAPILLON_DB_PASSWORD="test")
            psql = [engine, "exec", name, "psql", "-h", "127.0.0.1", "-U", "postgres"]
            # The image's first start is for its own setup and doesn't listen on TCP
            for _ in range(120):
                if sp.run([engine, "exec", name, "pg_isready", "-h", "127.0.0.1"], stdout=sp.DEVNULL).returncode == 0:
                    break
                time.sleep(.25)
            test()
        finally:
            sp.run([engine, "rm", "-f", name], stdout=sp.DEVNULL)
        raise SystemExit
    psql = ["psql", "-h", root, "postgres"]
    pg = ["pg_ctl", "-D", root + "/db"]
    sp.run(["initdb", "-D", root + "/db", "-A", "trust", "--locale=C", "-E", "UTF8"], check=True, stdout=sp.DEVNULL)
    sp.run(pg + ["-l", root + "/pg.log", "-o", f"-k {root} -h ''", "start"], check=True)
    try:
        test()
    finally:
        sp.run(pg + ["stop", "-m", "fast"], check=True)
