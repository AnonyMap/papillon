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


def healthy(row, status="UP"):
    return row["status"] == status and row["check_status"] == "L7OK" and row["check_code"] == "200"


def change(node, action):
    reply = request(f"set server papillon/{node} {action}")
    if reply:
        sys.exit(reply)


def transition(node, state):
    # A balancer the haproxy play hasn't configured yet sends this node no traffic: nothing to gate
    try:
        rows = servers()
    except (FileNotFoundError, ConnectionRefusedError):
        print(f"No HAProxy socket here yet; {node} gets no traffic from this balancer")
        return
    if node not in rows:
        # A new web node isn't in haproxy.cfg until the haproxy play runs, so it has no traffic to drain
        print(f"{node} isn't a backend here yet")
        return
    if state == "maint" and not any(healthy(r) for n, r in rows.items() if n != node):
        sys.exit(f"Cannot take {node} offline without another healthy server")
    if state == "maint":
        change(node, "state maint")
    else:
        # Maintenance suspends checks. Require a new check while traffic stays off.
        change(node, "state drain")
        change(node, "health down")
    for _ in range(90):
        row = servers()[node]
        if state == "maint":
            if row["status"] == "MAINT" and int(row["scur"]) == int(row["qcur"]) == 0:
                return
        elif healthy(row, "DRAIN"):
            change(node, "state ready")
            if healthy(servers()[node]):
                return
            sys.exit(f"{node} was not healthy after rejoining")
        time.sleep(1)
    sys.exit(f"{node} failed to reach {state}, status {row['status']}")


if __name__ == "__main__":
    transition(*sys.argv[1:])
