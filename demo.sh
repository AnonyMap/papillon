#!/usr/bin/env bash
# Starts a complete Papillon to try out: PostgreSQL, two nodes, a load balancer, sample applications and people to sign in as.
#   ./demo.sh            the simple demo: Equipment Requests, Case Management, Common Ground, Northline, Pressroom, Ledger Lane, Dispatch, Night Orchard and Tideworks (or update after changing the code)
#   ./demo.sh advanced   adds Building Compliance: inspections, findings and certificates for buildings, with its own people
#   ./demo.sh stop       stop and delete everything it made, including its data
# It listens on this computer only. PORT=9000 ./demo.sh picks another port.
# DEMO_NAME and PAPILLON_IMAGE name its containers and image, so two copies can run side by side.
set -euo pipefail
cd "$(dirname "$0")"
E=${CONTAINER_ENGINE:-$(command -v podman || command -v docker)} || { echo "Podman or Docker is needed."; exit 1; }
PORT=${PORT:-8080} N=${DEMO_NAME:-papillon-demo} PW=papillon-demo IMG=${PAPILLON_IMAGE:-localhost/papillon}
clean() { $E rm -f $N-lb $N-a $N-b $N-db >/dev/null 2>&1 || true; }
if [ "${1:-start}" = stop ]; then clean; $E volume rm $N-db >/dev/null 2>&1 || true; $E network rm $N >/dev/null 2>&1 || true; echo "The demo is gone."; exit; fi
case "${1:-start}" in start|simple) ADVANCED=;; advanced) ADVANCED=1;; *) echo "Use: ./demo.sh [simple|advanced|stop]"; exit 1;; esac

command -v python3 >/dev/null || { echo "Install Python 3 to set up the demo portals."; exit 1; }

# Only pass AI settings to the two disposable nodes when explicitly requested.
ai=()
if [ "${DEMO_AI:-}" = 1 ]; then
  : "${PAPILLON_AI_PROVIDER:?Set PAPILLON_AI_PROVIDER for DEMO_AI=1}"
  for key in PROVIDER MODEL URL API_KEY REGION; do
    var=PAPILLON_AI_$key
    if [ -n "${!var:-}" ]; then ai+=(-e "$var"); fi
  done
fi

echo "Building Papillon (a few minutes the first time)..."
log=$(mktemp); $E build -f deploy/Containerfile -t "$IMG" . >"$log" 2>&1 || { tail -30 "$log"; exit 1; }; rm -f "$log"
clean; $E network inspect $N >/dev/null 2>&1 || $E network create $N >/dev/null
echo "Starting PostgreSQL, two nodes and a load balancer..."
$E run -d --name $N-db --network $N --network-alias db -v $N-db:/var/lib/postgresql/data -e POSTGRES_USER=papillon -e POSTGRES_PASSWORD=$PW -e POSTGRES_DB=papillon docker.io/library/postgres:17 >/dev/null
node() { $E run -d --name $N-$1 --network $N --network-alias node-$1 -e PAPILLON_DEMO_IMAGES=/usr/share/papillon/images -e PAPILLON_NODE_NAME=node-$1 -e PAPILLON_DB_HOST=db -e PAPILLON_DB_PASSWORD=$PW -e PAPILLON_ADMIN_PASSWORD=$PW \
  -e PAPILLON_SECRET_KEY=ZGVtby1vbmx5LWRlbW8tb25seS1kZW1vLW9ubHktISE= -e PAPILLON_SERVER_TRUSTED_PROXY=true ${ai[@]+"${ai[@]}"} "$IMG" >/dev/null; }
node a; node b
ready() { for _ in $(seq 60); do $E exec "$1" papillon health >/dev/null 2>&1 && return; sleep 1; done; $E logs --tail 20 "$1"; echo "$1 didn't start."; exit 1; }
ready $N-a; ready $N-b
$E run -d --name $N-lb --network $N -p 127.0.0.1:"$PORT":8080 -v "$PWD/deploy/haproxy.cfg:/usr/local/etc/haproxy/haproxy.cfg:ro,z" docker.io/library/haproxy:3.2-alpine >/dev/null

# Share one short-lived credential across imports. The CLI prints only the secret,
# so use a unique name to look up its ID even when setup exits early.
KEY=
revoke_setup_key() {
  local id
  id=$($E exec "$N-a" papillon key list | awk -v name="$setup_name" '$2 == name {print $1}')
  if [[ -n "$id" ]]; then
    $E exec "$N-a" papillon key revoke "$id" >/dev/null
  fi
}
setup_key() {
  if [[ -z "$KEY" ]]; then
    setup_name="demo-$(python3 -c 'import secrets; print(secrets.token_hex(8))')"
    trap revoke_setup_key EXIT
    KEY=$($E exec "$N-a" papillon key add "$setup_name" --user admin --days 1)
  fi
}
person() { echo $PW | $E exec -i $N-a papillon user add "$@" --password-stdin >/dev/null; }
if ! $E exec $N-a papillon user list | grep -q '^ana'; then
  echo "Deploying the sample applications..."
  setup_key
  $E exec -e PAPILLON_API_KEY="$KEY" $N-a papillon deploy import /usr/share/papillon/examples/equipment-requests.zip --name "Equipment Requests" | grep -E "FAILED|COMPLETED"
  $E exec -e PAPILLON_API_KEY="$KEY" $N-a papillon deploy import /usr/share/papillon/examples/case-management.zip --name "Case Management" | grep COMPLETED
  person ana --first-name Ana --last-name Moreau --email ana@example.com --group "EQ Users"
  person ben --first-name Ben --last-name Okafor --email ben@example.com --group "EQ Approvers" --group "EQ Users"
  person dee --first-name Dee --last-name Larsen --email dee@example.com --role designer
  person rita --first-name Rita --last-name Gomez --email rita@example.com --group "CM Requesters" --group "CM Everyone"
  person nate --first-name Nate --last-name Osei --email nate@example.com --group "CM North Team" --group "CM Everyone"
  person wendy --first-name Wendy --last-name Shah --email wendy@example.com --group "CM Maintenance" --group "CM Everyone"
  person maria --first-name Maria --last-name Costa --email maria@example.com --group "CM Facilities" --group "CM Everyone"
  $E exec -i $N-db psql -q -v ON_ERROR_STOP=1 -U papillon papillon <examples/equipment-requests.sql
  $E exec -i $N-db psql -q -v ON_ERROR_STOP=1 -U papillon papillon <examples/case-management.sql
fi
# Service accounts mark completed imports. Retry publication separately after an interruption.
published() {
  $E exec $N-db psql -U papillon -d papillon -Atc "select 1 from pp_object where kind='portal' and name='$1' and not deleted and data->>'published'='true'" | grep -qx 1
}
if ! published "Common Ground Fund"; then
  setup_key
  if ! $E exec $N-a papillon user list | grep -q '^intake'; then
    echo "Deploying Common Ground..."
    $E exec -e PAPILLON_API_KEY="$KEY" $N-a papillon deploy import /usr/share/papillon/examples/common-ground.zip --name "Common Ground" | grep COMPLETED
    person jo --email jo@example.com --first-name Jo --last-name Park --group "GF Neighbors"
    person lou --email lou@example.com --first-name Lou --last-name Silva --group "GF Finance"
    person val --email val@example.com --first-name Val --last-name Singh --group "GF Trustees"
    $E exec -i $N-db psql -q -v ON_ERROR_STOP=1 -U papillon papillon <examples/common-ground.sql
    $E exec $N-a papillon user add intake --group "GF Intake" >/dev/null
  fi
  NO_PROXY=localhost,127.0.0.1 no_proxy=localhost,127.0.0.1 PAPILLON_URL="http://localhost:$PORT" PAPILLON_API_KEY="$KEY" python3 tools/open_grants.py
fi
if ! published "Northline"; then
  setup_key
  if ! $E exec $N-a papillon user list | grep -q '^bulletin'; then
    echo "Deploying Northline..."
    $E exec -e PAPILLON_API_KEY="$KEY" $N-a papillon deploy import /usr/share/papillon/examples/northline.zip --name Northline | grep COMPLETED
    $E exec -i $N-db psql -q -v ON_ERROR_STOP=1 -U papillon papillon <examples/northline.sql
    $E exec $N-a papillon user add bulletin --group "NL Readers" >/dev/null
  fi
  NO_PROXY=localhost,127.0.0.1 no_proxy=localhost,127.0.0.1 PAPILLON_URL="http://localhost:$PORT" PAPILLON_API_KEY="$KEY" python3 tools/open_grants.py rail
fi
if ! published "Night Orchard"; then
  setup_key
  if ! $E exec $N-a papillon user list | grep -q '^stargazer'; then
    $E exec -e PAPILLON_API_KEY="$KEY" $N-a papillon deploy import /usr/share/papillon/examples/night-orchard.zip --name "Night Orchard" | grep COMPLETED
    $E exec $N-a papillon user add stargazer --group "NO Visitors" >/dev/null
  fi
  NO_PROXY=localhost,127.0.0.1 no_proxy=localhost,127.0.0.1 PAPILLON_URL="http://localhost:$PORT" PAPILLON_API_KEY="$KEY" python3 tools/open_grants.py orchard
fi
if ! $E exec $N-a papillon user list | grep -q '^ira '; then
  setup_key
  $E exec -e PAPILLON_API_KEY="$KEY" $N-a papillon deploy import /usr/share/papillon/examples/tideworks.zip --name Tideworks | grep COMPLETED
  # The account first: it's what marks this block done, so a rerun can't load the rows twice
  person ira --first-name Ira --group "TW Operators"
  $E exec -i $N-db psql -q -v ON_ERROR_STOP=1 -U papillon papillon <examples/tideworks.sql
fi
if ! published "Pressroom"; then
  setup_key
  if ! $E exec $N-a papillon user list | grep -q '^printer'; then
    echo "Deploying Pressroom..."
    $E exec -e PAPILLON_API_KEY="$KEY" $N-a papillon deploy import /usr/share/papillon/examples/pressroom.zip --name Pressroom | grep COMPLETED
    $E exec $N-a papillon user add printer --group "PR Readers" >/dev/null
  fi
  NO_PROXY=localhost,127.0.0.1 no_proxy=localhost,127.0.0.1 PAPILLON_URL="http://localhost:$PORT" PAPILLON_API_KEY="$KEY" python3 tools/open_grants.py press
fi
if ! $E exec $N-a papillon user list | grep -q '^ellis'; then
  setup_key
  $E exec -e PAPILLON_API_KEY="$KEY" $N-a papillon deploy import /usr/share/papillon/examples/ledger-lane.zip --name "Ledger Lane" | grep COMPLETED
  person ellis --group "LL Clerks"
fi
if ! $E exec $N-a papillon user list | grep -q '^remy'; then
  setup_key
  $E exec -e PAPILLON_API_KEY="$KEY" $N-a papillon deploy import /usr/share/papillon/examples/dispatch.zip --name Dispatch | grep COMPLETED
  person remy --group "DS Viewers"
fi
if [ -n "$ADVANCED" ] && ! $E exec $N-a papillon user list | grep -q '^carla'; then
  echo "Deploying Building Compliance..."
  setup_key
  $E exec -e PAPILLON_API_KEY="$KEY" $N-a papillon deploy import /usr/share/papillon/examples/building-compliance.zip --name "Building Compliance" | grep -E "FAILED|COMPLETED"
  person carla --first-name Carla --last-name Mendes --email carla@example.com --group "BC Compliance Officers"
  person ivan --first-name Ivan --last-name Petrov --email ivan@example.com --group "BC Inspectors"
  person nora --first-name Nora --last-name Quinn --email nora@example.com --group "BC Inspectors"
  person sam --first-name Sam --last-name Adeyemi --email sam@example.com --group "BC Site Managers"
  person mia --first-name Mia --last-name Novak --email mia@example.com --group "BC Site Managers"
  person erin --first-name Erin --last-name Walsh --email erin@example.com --group "BC Structural Engineers"
  person fred --first-name Fred --last-name Lund --email fred@example.com --group "BC Fire Safety"
  $E exec -i $N-db psql -q -v ON_ERROR_STOP=1 -U papillon papillon <examples/building-compliance.sql >/dev/null
fi
# Demos made before setup keys were revoked kept theirs (demo-setup, demo-grants...): revoke any left
for old in $($E exec "$N-a" papillon key list | awk -v keep="${setup_name:-}" '$2 ~ /^demo-/ && $2 != keep {print $1}'); do
  $E exec "$N-a" papillon key revoke "$old" >/dev/null || true
done
if [[ -n "$KEY" ]]; then
  revoke_setup_key
  trap - EXIT
  unset KEY
fi
cat <<T

Papillon is running at http://localhost:$PORT

  Sign in as   Password          To see
  ana          $PW     the application, as someone who asks for equipment
  ben          $PW     the application, as an approver
  dee          $PW     Designer, as a designer
  admin        $PW     everything, with the admin console

Night Orchard: http://localhost:$PORT/suite/portal/orchard (sky club passes)
Tideworks: sign in as ira at http://localhost:$PORT/suite/sites/tide
Dispatch: sign in as remy at http://localhost:$PORT/suite/sites/county or try /suite/sites/sunny and /suite/sites/vector
Ledger Lane: http://localhost:$PORT/suite/sites/ledger (ellis, invoice intake)
Pressroom: http://localhost:$PORT/suite/portal/press (print shop board)
Northline: http://localhost:$PORT/suite/portal/rail (public transit status)
Common Ground: http://localhost:$PORT/suite/portal/fund (public application)
  jo, lou      score impact and value respectively
  val          trustee: awards grants and issues letters   http://localhost:$PORT/suite/sites/grants

Case Management (docs/CASES.md walks through it):
  rita         requester: opens cases and follows them   http://localhost:$PORT/suite/sites/requests
  nate, wendy  case workers on the North and Maintenance teams   http://localhost:$PORT/suite/sites/cases
  maria        case manager for Buildings: types, fields, task blocks, routing   http://localhost:$PORT/suite/sites/case-setup
T
if $E exec $N-a papillon user list | grep -q '^carla'; then cat <<T
Building Compliance: http://localhost:$PORT/suite/sites/compliance (docs/COMPLIANCE.md walks through it)

  carla        compliance officer: sees every building, schedules inspections, verifies fixes
  ivan, nora   inspectors: carry out inspections
  sam, mia     site managers: see only their own buildings, fix what's found
  erin, fred   structural engineer and fire safety: review critical findings
T
else echo "./demo.sh advanced adds Building Compliance, a much larger example."; fi
echo "docs/EVALUATE.md has a guided tour. ./demo.sh stop removes it all."
