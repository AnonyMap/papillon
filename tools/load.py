#!/usr/bin/env python3
"""Exercise an application on a disposable server: Equipment Requests by default, or any application with --scenario. Creates real data."""
import argparse
import http.client
import json
import math
import os
import sys
import time
import uuid
from collections import defaultdict
from concurrent.futures import ThreadPoolExecutor
from datetime import date, timedelta
from threading import Event
from urllib.parse import urlsplit


def component(ui, label):
    if isinstance(ui, dict):
        if ui.get("label") == label and "#id" in ui:
            return ui
        ui = list(ui.values())
    if isinstance(ui, list):
        for item in ui:
            found = component(item, label)
            if found:
                return found
    return None


class Session:
    def __init__(self, url, username):
        connection = http.client.HTTPSConnection if url.scheme == "https" else http.client.HTTPConnection
        self.conn = connection(url.hostname, url.port, timeout=30)
        self.username = username
        self.headers = {"Content-Type": "application/json"}
        self.samples = defaultdict(list)

    def call(self, label, path, body=None):
        data = None if body is None else json.dumps(body).encode()
        start = time.perf_counter()
        self.conn.request("GET" if data is None else "POST", "/suite/api/" + path, data, self.headers)
        response = self.conn.getresponse()
        raw = response.read()
        elapsed = time.perf_counter() - start
        if response.status != 200:
            raise RuntimeError(f"{self.username} {path} returned HTTP {response.status}")
        result = json.loads(raw)
        if path == "login":
            cookie = response.getheader("Set-Cookie", "").split(";")[0]
            if not cookie or not result.get("csrf"):
                raise RuntimeError(f"{self.username} needs a local password login without a second step")
            self.headers.update({"Cookie": cookie, "X-CSRF": result["csrf"]})
        if label:
            self.samples[label].append(elapsed * 1000)
        return result

    def event(self, screen, operation, label, value=None):
        control = component(screen["ui"], label)
        if not control:
            raise RuntimeError(f"Missing control {label}")
        result = self.call(operation, "event", dict(screen=screen["screen"], revision=screen.get("revision", 0),
                                                    id=control["#id"], value=value))
        if result.get("problems"):
            raise RuntimeError(f"Validation blocked {label}")
        if operation == "edit":
            screen.update(ui=result["ui"], revision=result["revision"])
        elif result.get("done") is not True:
            raise RuntimeError(f"{label} did not complete")

    def cycle(self):
        title = "Load " + uuid.uuid4().hex
        self.call("site", "site/equipment")
        self.call("dashboard", "screen", dict(kind="page", site="equipment", page="dashboard"))
        self.call("record list", "screen", dict(kind="page", site="equipment", page="requests"))
        form = self.call("open form", "screen", dict(kind="page", site="equipment", page="new"))
        for label, value in [("Title", title), ("Category", 1), ("Quantity", 1), ("Estimated cost", 1500),
                             ("Needed by", (date.today() + timedelta(days=7)).isoformat()), ("Reason", "Load test")]:
            self.event(form, "edit", label, value)
        self.event(form, "process start", "Send request")

        # All approvers see the same queue. Match both the process and its form.
        tasks = self.call("tasks", "tasks")
        matches = [t for t in tasks if t["process"] == "Request: " + title and t["name"] == "Approve request"]
        if len(matches) != 1:
            raise RuntimeError(f"Expected one approval for {title}. Check the process in Monitor and EQ Approvers membership")
        task = self.call("open task", "screen", dict(kind="task", id=matches[0]["id"]))
        if (component(task["ui"], "Request") or {}).get("value") != title:
            raise RuntimeError("Unexpected task contents. Refusing approval")
        self.event(task, "task submit", "Approve")


class Scenario(Session):
    """Runs the steps of a JSON scenario instead of the Equipment Requests cycle. See docs/OPERATIONS.md#load-testing."""
    def __init__(self, url, username, steps):
        super().__init__(url, username)
        self.steps = steps

    def cycle(self):
        words = {"uuid": uuid.uuid4().hex, "user": self.username, "today": date.today().isoformat()}
        words.update({f"today+{n}": (date.today() + timedelta(days=n)).isoformat() for n in range(1, 31)})
        fill = lambda v: v.format(**words) if isinstance(v, str) else v
        screens = {}
        for i, step in enumerate(self.steps):
            label = step.get("label") or f"step {i + 1}"
            name = step.get("as", "screen")
            if "site" in step and "page" not in step:
                self.call(label, "site/" + step["site"])
            elif "page" in step:
                screens[name] = self.call(label, "screen", dict(kind="page", site=step["site"], page=step["page"]))
            elif "record" in step:
                screens[name] = self.call(label, "screen", dict(kind="record", type=step["record"], id=fill(step.get("id", 1))))
            elif "fill" in step:
                for control, value in step["fill"].items():
                    self.event(screens[step.get("on", "screen")], "edit", control, fill(value))
            elif "click" in step:
                self.event(screens[step.get("on", "screen")], step.get("expect", "submit"), step["click"])
            elif "task" in step:
                want = {k: fill(v) for k, v in step["task"].items()}
                matches = [t for t in self.call(label, "tasks") if all(t.get(k) == v for k, v in want.items())]
                if len(matches) != 1:
                    raise RuntimeError(f"Expected one task matching {want}, found {len(matches)}")
                screens[name] = self.call(label + " open", "screen", dict(kind="task", id=matches[0]["id"]))
            else:
                raise RuntimeError(f"Step {i + 1} has nothing to do: {step}")


def report(name, values):
    ordered = sorted(values)
    p50, p95, p99 = (ordered[math.ceil(len(ordered) * p / 100) - 1] for p in (50, 95, 99))
    print(f"{name:16} {len(ordered):8d} {p50:9.2f} {p95:9.2f} {p99:9.2f}")


def run(sessions, rounds, password):
    stop = Event()

    def worker(session):
        try:
            for _ in range(rounds):
                if stop.is_set():
                    break
                session.cycle()
        except Exception:
            stop.set()
            raise

    try:
        for session in sessions:
            session.call(None, "login", dict(username=session.username, password=password))
        with ThreadPoolExecutor(max_workers=len(sessions)) as pool:
            start = time.perf_counter()
            list(pool.map(worker, sessions))
            elapsed = time.perf_counter() - start
    finally:
        for session in sessions:
            if "Cookie" in session.headers:
                try:
                    session.call(None, "logout", {})
                except (OSError, http.client.HTTPException, ValueError, RuntimeError):
                    print(f"Could not sign out {session.username}", file=sys.stderr)
            session.conn.close()

    samples = defaultdict(list)
    for session in sessions:
        for label, times in session.samples.items():
            samples[label].extend(times)
    times = [t for group in samples.values() for t in group]
    cycles = rounds * len(sessions)
    print(f"{len(sessions)} users, {cycles} cycles, {len(times)} requests in {elapsed:.3f} s")
    print(f"{len(times)/elapsed:.2f} requests/s, {cycles/elapsed:.2f} cycles/s")
    print("Operation           Count    p50 ms    p95 ms    p99 ms")
    for label, values in samples.items():
        report(label, values)
    report("All requests", times)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("url", help="test server, e.g. http://localhost:8080")
    parser.add_argument("--prefix", default="load", help="usernames start with this prefix, then 1, 2, ...")
    parser.add_argument("--users", type=int, default=2, help="concurrent users (for Equipment Requests, EQ Users who are also EQ Approvers)")
    parser.add_argument("--scenario", help="a JSON file of steps to run instead of the Equipment Requests cycle")
    parser.add_argument("--rounds", type=int, default=5, help="cycles per user")
    args = parser.parse_args()
    if args.users < 1 or args.rounds < 1:
        parser.error("users and rounds must be positive")
    url = urlsplit(args.url)
    if url.scheme not in ("http", "https") or not url.hostname or url.username is not None or url.path.strip("/") or url.query or url.fragment:
        parser.error("use an HTTP or HTTPS server address without credentials or a path")
    password = os.getenv("PAPILLON_LOAD_PASSWORD")
    if not password:
        parser.error("set PAPILLON_LOAD_PASSWORD for the test accounts")
    try:
        steps = json.load(open(args.scenario)) if args.scenario else None
        make = (lambda name: Scenario(url, name, steps)) if steps else (lambda name: Session(url, name))
        run([make(f"{args.prefix}{i+1}") for i in range(args.users)], args.rounds, password)
    except (OSError, http.client.HTTPException, ValueError, RuntimeError, KeyError) as error:
        sys.exit(f"Load test incomplete. {error}")


if __name__ == "__main__":
    main()
