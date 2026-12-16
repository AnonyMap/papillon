"""Small Designer client for the Common Ground and Northline package builders."""
import json, os, sys, urllib.request, urllib.error

URL, KEY = os.environ.get("PAPILLON_URL", "http://localhost:8080"), os.environ["PAPILLON_API_KEY"]

def call(method, path, body=None, raw=False):
    r = urllib.request.Request(f"{URL}/suite/api/studio/{path}", method=method, data=None if body is None else json.dumps(body).encode(),
                               headers={"appian-api-key": KEY, "content-type": "application/json"})
    try:
        d = urllib.request.urlopen(r, timeout=60).read()
    except urllib.error.HTTPError as e:
        sys.exit(f"{method} {path}: {e.read().decode()}")
    return d if raw else json.loads(d)
