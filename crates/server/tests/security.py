"""Run after cargo build, with initdb, pg_ctl and psql on PATH. No shared DB."""
import getpass
import json
import os
from pathlib import Path
import socket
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


def sql(stmt):
    return sp.check_output(["psql", "-XAtq", "-v", "ON_ERROR_STOP=1", "-h", root, "postgres", "-c", stmt], text=True).strip()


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
        insert into pp_audit(username,action,at) values('old','legacy',now()-interval '50 days'),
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
            report = json.loads(cli("security", "check", "--json", "--profile", profile))
            states = {r["name"]: r["status"] for r in report["checks"]}
            assert report["profile"] == profile and states["https"] == "fail" and states["audit"] == "pass"
            assert states["sessions"] == "pass" and states["notice"] == "fail"
            assert states["idle"] == "fail" and states["passwords"] == "fail"
            assert states["lockout"] == ("fail" if profile == "dod" else "pass")
            assert states["ai"] == "pass" and states["inactive"] == "pass"
            assert states["siem"] in ("pass", "warn", "fail") and "fips" in states
        assert "SC-13" in cli("security", "check")
        cli("security", "check", "--profile", "unknown", ok=False)
        # Hiding the password form still allows native passwords.
        report = json.loads(cli("security", "check", "--json", PAPILLON_LOGIN_PASSWORDS="false"))
        assert next(r for r in report["checks"] if r["name"] == "passwords")["status"] == "fail"
        report = json.loads(cli("security", "check", "--json", PAPILLON_SERVER_URL="https://example.org",
            PAPILLON_LOGIN_NOTICE="Acceptable use", PAPILLON_PASSWORD_MIN_LENGTH="15",
            PAPILLON_SESSION_IDLE_MINUTES="15", PAPILLON_SESSION_ADMIN_IDLE_MINUTES="15",
            PAPILLON_LOGIN_MAX_FAILURES="3", PAPILLON_AI_PROVIDER="openai", PAPILLON_AI_MODEL="test", PAPILLON_AI_URL="https://example.org", PAPILLON_AI_CALLS_PER_USER_HOUR="0"))
        states = {r["name"]: r["status"] for r in report["checks"]}
        assert all(states[key] == "pass" for key in ("https", "notice", "passwords", "idle", "lockout"))
        assert states["ai"] == "fail"
        _, admin = login("operator")
        path = "/suite/api/admin/settings/login.notice"
        request(path, {"value": "System use notice"}, admin, method="PUT")
        report = json.loads(cli("security", "check", "--json"))
        assert next(r for r in report["checks"] if r["name"] == "notice")["status"] == "pass"
        request(path, headers=admin, method="DELETE")
        old_sessions = sql("select string_agg(hash,',' order by hash) from pp_session")
        sql("alter table pp_audit add constraint reject_audit check(false) not valid")
        request(path, {"value": "Must roll back"}, admin, status=500, method="PUT")
        assert sql("select count(*) from pp_setting where key='config.login.notice'") == "0"
        cli("user", "add", "rollback", ok=False)
        assert sql("select count(*) from pp_user where username='rollback'") == "0"
        login(pw=second, status=500)
        assert request("/health/ready")[0]["auditWarning"]
        assert sql("select string_agg(hash,',' order by hash) from pp_session") == old_sessions
        sql("alter table pp_audit drop constraint reject_audit")
        row = sql("update pp_audit set detail='changed' where chain_pos=(select min(chain_pos) from pp_audit) returning id")
        assert f"row {row}" in cli("audit", "verify", ok=False)
        # Migration must never silently repair a changed row.
        cli("migrate")
        report = json.loads(cli("security", "check", "--json"))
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
               PAPILLON_SESSION_MAX_CONCURRENT="2", PAPILLON_AUDIT_RETENTION_DAYS="30")
    pg = ["pg_ctl", "-D", root + "/db"]
    sp.run(["initdb", "-D", root + "/db", "-A", "trust", "--locale=C", "-E", "UTF8"], check=True, stdout=sp.DEVNULL)
    sp.run(pg + ["-l", root + "/pg.log", "-o", f"-k {root} -h ''", "start"], check=True)
    try:
        test()
    finally:
        sp.run(pg + ["stop", "-m", "fast"], check=True)
