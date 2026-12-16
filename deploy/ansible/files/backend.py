#!/usr/bin/python3
"""Gate one rolling restart on the local HAProxy admin socket."""
import csv
import io
import socket
import sys
import time


def request(command):
    with socket.socket(socket.AF_UNIX) as sock:
        sock.settimeout(5)
        sock.connect("/run/haproxy/papillon.sock")
        sock.sendall((command + "\n").encode())
        sock.shutdown(socket.SHUT_WR)
        with sock.makefile() as stream:
            return stream.read().strip()


def servers():
    rows = csv.DictReader(io.StringIO(request("show stat").removeprefix("# ")))
    return {r["svname"]: r for r in rows if r["pxname"] == "papillon" and r["type"] == "2"}


def healthy(row):
    return row["status"] == "UP" and row["check_status"] == "L7OK" and row["check_code"] == "200"


def transition(node, state):
    rows = servers()
    if node not in rows:
        sys.exit(f"Missing backend {node}")
    if state == "maint" and not any(healthy(r) for n, r in rows.items() if n != node):
        sys.exit(f"Cannot take {node} offline without another healthy server")
    reply = request(f"set server papillon/{node} state {state}")
    if reply:
        sys.exit(reply)
    for _ in range(90):
        row = servers()[node]
        if state == "maint":
            if row["status"] == "MAINT" and int(row["scur"]) == int(row["qcur"]) == 0:
                return
        elif healthy(row):
            return
        time.sleep(1)
    sys.exit(f"{node} failed to reach {state}, status {row['status']}")


if __name__ == "__main__":
    transition(*sys.argv[1:])
