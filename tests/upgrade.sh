#!/usr/bin/env bash
# Starts the demo with an older version, then replaces its two nodes with this one, one after the other, while six
# people submit and approve requests. Nothing may be lost or done twice, also while both versions run together.
# Not part of tests/all.sh: it builds two versions.
#   tests/upgrade.sh FOLDER   the older version's source, for example from: git archive main | tar -x -C FOLDER
set -euo pipefail
cd "$(dirname "$0")/.."
old=$(cd "${1:?Give the folder with the older source}" && pwd)
E=${CONTAINER_ENGINE:-$(command -v podman || command -v docker)}
export DEMO_NAME=${DEMO_NAME:-papillon-upgrade} PORT=${PORT:-18098}
N=$DEMO_NAME new=localhost/$DEMO_NAME-new; export PAPILLON_IMAGE=localhost/$DEMO_NAME-old
trap './demo.sh stop >/dev/null' EXIT; ./demo.sh stop >/dev/null
log=$(mktemp); $E build -f deploy/Containerfile -t "$new" . >"$log" 2>&1 || { tail -30 "$log"; exit 1; }; rm -f "$log"
"$old/demo.sh" >/dev/null
export PAPILLON_LOAD_PASSWORD; PAPILLON_LOAD_PASSWORD=$(python3 -c 'import secrets; print(secrets.token_urlsafe(18))')
for i in 1 2 3 4 5 6; do printf '%s\n' "$PAPILLON_LOAD_PASSWORD" | $E exec -i "$N-a" papillon user add "load$i" --password-stdin --group "EQ Users" --group "EQ Approvers" >/dev/null; done
export NEW_IMAGE=$new
python3 tests/crash.py 127.0.0.1 "$PORT" "$E" "$N" 60
echo "Versions and errors after the upgrade:"
$E exec "$N-db" psql -U papillon -d papillon -tAc "select name||' '||version||' '||(seen_at > now()-interval '30 seconds') from pp_node order by name"
for n in a b; do if $E logs "$N-$n" 2>&1 | grep -E 'ERROR|panicked' | head -5 | grep .; then echo "  FAIL  node $n logged errors"; exit 1; fi; done
echo "  ok    no errors in either node's log"
