#!/usr/bin/env bash
# Kills the demo's two nodes in turn while six people submit and approve requests, then checks that nothing was lost
# or done twice. Not part of tests/all.sh: it starts the demo and takes a few minutes.
#   tests/crash.sh [seconds]
# DATABASE=1 kills the database, and breaks every connection to it, instead of the nodes.
set -euo pipefail
cd "$(dirname "$0")/.."
E=${CONTAINER_ENGINE:-$(command -v podman || command -v docker)}
export DEMO_NAME=${DEMO_NAME:-papillon-crash} PORT=${PORT:-18097}; export PAPILLON_IMAGE=${PAPILLON_IMAGE:-localhost/$DEMO_NAME}
trap './demo.sh stop >/dev/null' EXIT; ./demo.sh stop >/dev/null
./demo.sh > /dev/null
export PAPILLON_LOAD_PASSWORD; PAPILLON_LOAD_PASSWORD=$(python3 -c 'import secrets; print(secrets.token_urlsafe(18))')
for i in 1 2 3 4 5 6; do printf '%s\n' "$PAPILLON_LOAD_PASSWORD" | $E exec -i "$DEMO_NAME-a" papillon user add "load$i" --password-stdin --group "EQ Users" --group "EQ Approvers" >/dev/null; done
python3 tests/crash.py 127.0.0.1 "$PORT" "$E" "$DEMO_NAME" "${1:-60}"
