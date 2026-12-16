"""Demand uninterrupted HTTP 200s from both backends during the Ansible roll."""
import http.client
import json
import subprocess
import sys
import time
from urllib.parse import urlsplit

url = urlsplit(sys.argv[1])
seen = set()


def probe():
    conn = http.client.HTTPConnection(url.netloc, timeout=5)
    try:
        conn.request("GET", url.path)
        response = conn.getresponse()
        if response.status != 200:
            raise RuntimeError(f"HTTP {response.status}")
        seen.add(json.load(response)["node"])
    finally:
        conn.close()


probe()
seen.clear()
with subprocess.Popen(sys.argv[2:]) as play:
    count = 0
    try:
        while play.poll() is None:
            probe()
            count += 1
            time.sleep(0.05)
    except BaseException:
        play.terminate()
        raise
    if play.returncode:
        sys.exit(play.returncode)
if seen != {"web1", "web2"}:
    sys.exit(f"Expected traffic on both web nodes, saw {seen}")
print(f"{count} successful probes during upgrade")
