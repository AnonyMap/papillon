#!/usr/bin/env bash
# PostgreSQL failover: a primary and a streaming standby in containers, one Papillon node that lists both in
# db.host. Stops the primary while requests keep arriving, promotes the standby, and checks Papillon carries
# on writing to it without a restart, as it must after a managed database's or Patroni's failover.
# Needs Podman or Docker and target/debug/papillon. Not part of tests/all.sh: it takes about two minutes.
#   tests/failover.sh [path to papillon]
set -euo pipefail
cd "$(dirname "$0")/.."
E=${CONTAINER_ENGINE:-$(command -v podman || command -v docker)}
BIN=$(realpath "${1:-target/debug/papillon}")
T=$(mktemp -d -p "${TMPDIR:-/tmp}" papillon-failover-XXXX) NET=pp-fo-$$ IMG=docker.io/library/postgres:17
PG=$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])')
WEB=$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])')
URL=http://127.0.0.1:$WEB
export PAPILLON_HOME=$T/node
fails=0
ok() { echo "  ok    $1"; }
bad() { echo "  FAIL  $1${2:+: $2}"; fails=$((fails + 1)); }
cleanup() { "$BIN" stop >/dev/null 2>&1 || true; $E rm -f pp-fo-$$-a pp-fo-$$-b >/dev/null 2>&1 || true; $E network rm $NET >/dev/null 2>&1 || true; [ $fails = 0 ] && rm -rf "$T" || echo "Logs are in $T"; }
trap cleanup EXIT
psql_on() { $E exec "pp-fo-$$-$1" psql -U papillon -d papillon -tAc "$2"; }

echo "Starting a primary (127.0.0.2) and a streaming standby (127.0.0.3)"
$E network create $NET >/dev/null
mkdir -p "$T/init"; cat > "$T/init/replication.sh" <<'S'
echo "host replication all all scram-sha-256" >> "$PGDATA/pg_hba.conf"
S
$E run -d --name pp-fo-$$-a --network $NET --security-opt label=disable -p 127.0.0.2:$PG:5432 -v "$T/init:/docker-entrypoint-initdb.d:ro" \
  -e POSTGRES_USER=papillon -e POSTGRES_PASSWORD=test -e POSTGRES_DB=papillon $IMG >/dev/null
for _ in $(seq 60); do psql_on a "select 1" >/dev/null 2>&1 && break; sleep 1; done
sleep 2
$E run -d --name pp-fo-$$-b --network $NET --user postgres -p 127.0.0.3:$PG:5432 -e PGPASSWORD=test $IMG bash -c \
  "until pg_basebackup -h pp-fo-$$-a -U papillon -D /tmp/data -R -X stream 2>/dev/null; do rm -rf /tmp/data; sleep 1; done; chmod 700 /tmp/data; exec postgres -D /tmp/data -c listen_addresses='*'" >/dev/null
for _ in $(seq 60); do [ "$(psql_on a "select count(*) from pg_stat_replication where state='streaming'" 2>/dev/null)" = 1 ] && break; sleep 1; done
[ "$(psql_on a "select count(*) from pg_stat_replication where state='streaming'")" = 1 ] && ok "the standby streams from the primary" || bad "the standby streams from the primary"

echo "Starting Papillon with the standby listed first"
"$BIN" configure --unattended --set server.port=$WEB --set db.host=127.0.0.3,127.0.0.2 --set db.port=$PG --set db.name=papillon --set db.user=papillon \
  --set db.password=test --set log.stdout=false --set server.drain-seconds=0 --set node.name=fo >/dev/null
"$BIN" start >/dev/null
echo "switch over secret 12" | "$BIN" user add admin --role admin --password-stdin >/dev/null
ok "it found the primary behind the standby, and started"
login() { curl -s -c "$T/jar" -H 'content-type: application/json' -d '{"username":"admin","password":"switch over secret 12"}' $URL/suite/api/login | python3 -c 'import json,sys; print(json.load(sys.stdin)["csrf"])'; }
CSRF=$(login)
add() { curl -s -o /dev/null -w '%{http_code}' -b "$T/jar" -H "x-csrf: $CSRF" -H 'content-type: application/json' \
  -d "{\"username\":\"$1\",\"firstName\":\"F\",\"lastName\":\"O\",\"email\":\"$1@example.com\",\"role\":\"user\"}" $URL/suite/api/admin/users; }
[ "$(add before)" = 200 ] && ok "it writes" || bad "it writes"
for _ in $(seq 30); do [ "$(psql_on b "select count(*) from pp_user where username='before'" 2>/dev/null)" = 1 ] && break; sleep 1; done
[ "$(psql_on b "select count(*) from pp_user where username='before'")" = 1 ] && ok "and the write reaches the standby" || bad "and the write reaches the standby"

echo "Failing over: stopping the primary and promoting the standby while requests keep arriving"
( n=0; while [ ! -f "$T/stop" ]; do n=$((n + 1)); echo "$(add "during$n")" >> "$T/codes"; sleep 0.2; done ) &
sleep 2
$E stop -t 5 pp-fo-$$-a >/dev/null
psql_on b "select pg_promote()" >/dev/null
for _ in $(seq 60); do [ "$(add "after$RANDOM")" = 200 ] && break; sleep 1; done
start=$(date +%s); for _ in $(seq 60); do [ "$(add "settled$RANDOM")" = 200 ] && break; sleep 1; done
[ $(( $(date +%s) - start )) -lt 30 ] && ok "writes work again on the promoted standby, without a restart" || bad "writes work again on the promoted standby"
sleep 3; : > "$T/codes.after"; for i in $(seq 20); do add "steady$i" >> "$T/codes.after"; echo >> "$T/codes.after"; done
touch "$T/stop"; wait
[ "$(grep -vc '^200$' "$T/codes.after" || true)" = 0 ] && ok "then every request succeeds" || bad "then every request succeeds" "$(sort "$T/codes.after" | uniq -c | tr '\n' ' ')"
echo "  note  during the switch: $(sort "$T/codes" | uniq -c | tr '\n' ' ')"
[ "$(psql_on b "select count(*) from pp_user where username like 'steady%'")" = 20 ] && ok "the writes are on the new primary" || bad "the writes are on the new primary"
for _ in $(seq 40); do [ "$(psql_on b "select count(*) from pp_node where name='fo' and seen_at > now() - interval '15 seconds'")" = 1 ] && break; sleep 1; done
[ "$(psql_on b "select count(*) from pp_node where name='fo' and seen_at > now() - interval '15 seconds'")" = 1 ] && ok "the node's background work carries on there too" || bad "the node's background work carries on there too"
curl -sf $URL/health/ready >/dev/null && ok "the node reports ready" || bad "the node reports ready"
"$BIN" backup "$T/after.tar" >/dev/null 2>&1 && ok "a backup finds the new primary as well" || { command -v pg_dump >/dev/null && bad "a backup finds the new primary as well" || echo "  skip  backup: pg_dump isn't installed here"; }

echo
[ $fails = 0 ] && echo "Failover works." || { echo "$fails failed"; exit 1; }
