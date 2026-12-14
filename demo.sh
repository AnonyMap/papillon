#!/usr/bin/env bash
# Starts a complete Papillon to try out: PostgreSQL, two nodes, a load balancer, a sample application and four people.
#   ./demo.sh          start (or update after changing the code)
#   ./demo.sh stop     stop and delete everything it made, including its data
# It listens on this computer only. PORT=9000 ./demo.sh picks another port.
set -euo pipefail
cd "$(dirname "$0")"
E=${CONTAINER_ENGINE:-$(command -v podman || command -v docker)} || { echo "Podman or Docker is needed."; exit 1; }
PORT=${PORT:-8080} N=${DEMO_NAME:-papillon-demo} PW=papillon-demo
clean() { $E rm -f $N-lb $N-a $N-b $N-db >/dev/null 2>&1 || true; }
if [ "${1:-start}" = stop ]; then clean; $E volume rm $N-db >/dev/null 2>&1 || true; $E network rm $N >/dev/null 2>&1 || true; echo "The demo is gone."; exit; fi
[ "${1:-start}" = start ] || { echo "Use: ./demo.sh [start|stop]"; exit 1; }

echo "Building Papillon (a few minutes the first time)..."
log=$(mktemp); $E build -f deploy/Containerfile -t localhost/papillon . >"$log" 2>&1 || { tail -30 "$log"; exit 1; }; rm -f "$log"
clean; $E network inspect $N >/dev/null 2>&1 || $E network create $N >/dev/null
echo "Starting PostgreSQL, two nodes and a load balancer..."
$E run -d --name $N-db --network $N --network-alias db -v $N-db:/var/lib/postgresql/data -e POSTGRES_USER=papillon -e POSTGRES_PASSWORD=$PW -e POSTGRES_DB=papillon docker.io/library/postgres:17 >/dev/null
node() { $E run -d --name $N-$1 --network $N --network-alias node-$1 -e PAPILLON_NODE_NAME=node-$1 -e PAPILLON_DB_HOST=db -e PAPILLON_DB_PASSWORD=$PW -e PAPILLON_ADMIN_PASSWORD=$PW \
  -e PAPILLON_SECRET_KEY=ZGVtby1vbmx5LWRlbW8tb25seS1kZW1vLW9ubHktISE= -e PAPILLON_SERVER_TRUSTED_PROXY=true localhost/papillon >/dev/null; }
node a; node b
ready() { for _ in $(seq 60); do $E exec "$1" papillon health >/dev/null 2>&1 && return; sleep 1; done; $E logs --tail 20 "$1"; echo "$1 didn't start."; exit 1; }
ready $N-a; ready $N-b
$E run -d --name $N-lb --network $N -p 127.0.0.1:"$PORT":8080 -v "$PWD/deploy/haproxy.cfg:/usr/local/etc/haproxy/haproxy.cfg:ro,z" docker.io/library/haproxy:3.2-alpine >/dev/null

if ! $E exec $N-a papillon user list | grep -q '^ana'; then
  echo "Deploying the sample application..."
  KEY=$($E exec $N-a papillon key add demo-setup --user admin | grep -oE '\S{30,}' | head -1)
  $E exec -e PAPILLON_API_KEY="$KEY" $N-a papillon deploy import /usr/share/papillon/examples/equipment-requests.zip --name "Equipment Requests" | grep -E "FAILED|COMPLETED"
  person() { echo $PW | $E exec -i $N-a papillon user add "$@" --password-stdin >/dev/null; }
  person ana --first-name Ana --last-name Moreau --email ana@example.com --group "EQ Users"
  person ben --first-name Ben --last-name Okafor --email ben@example.com --group "EQ Approvers" --group "EQ Users"
  person dee --first-name Dee --last-name Larsen --email dee@example.com --role designer
  $E exec -i $N-db psql -q -v ON_ERROR_STOP=1 -U papillon papillon <<'SQL'
set search_path to appdata;
insert into eq_category(name, active) values ('Laptops', true), ('Monitors', true), ('Phones', true), ('Furniture', true);
insert into eq_request(title, categoryid, quantity, cost, neededby, reason, status, requestedby, createdon) values
 ('Two monitors for support', 2, 2, 420, current_date + 20, 'The team shares one today', 'Approved', 'ana', now() - interval '6 days'),
 ('Laptop for a new starter', 1, 1, 1450, current_date + 10, 'Starts next month', 'Approved', 'ana', now() - interval '4 days'),
 ('Standing desks', 4, 6, 3900, current_date + 60, 'Requested in the survey', 'Rejected', 'ben', now() - interval '3 days'),
 ('On-call phone', 3, 1, 380, current_date + 5, 'The old one broke', 'Approved', 'ben', now() - interval '1 day');
SQL
fi
cat <<T

Papillon is running at http://localhost:$PORT

  Sign in as   Password          To see
  ana          $PW     the application, as someone who asks for equipment
  ben          $PW     the application, as an approver
  dee          $PW     Designer, as a designer
  admin        $PW     everything, with the admin console

docs/EVALUATE.md has a guided tour. ./demo.sh stop removes it all.
T
