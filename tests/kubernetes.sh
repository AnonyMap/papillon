#!/usr/bin/env bash
# Applies deploy/kubernetes.yaml to a local kind cluster and checks it works.
# Needs kind, kubectl and Podman or Docker. Not part of tests/all.sh: it takes several minutes.
#   tests/kubernetes.sh          make the cluster if needed, then test
#   tests/kubernetes.sh delete   remove the cluster
# Only the image, the database address and the URL differ from the file people use.
set -euo pipefail
cd "$(dirname "$0")/.."
E=${CONTAINER_ENGINE:-$(command -v podman || command -v docker)}
[ "$(basename "$E")" = podman ] && export KIND_EXPERIMENTAL_PROVIDER=podman
CLUSTER=${CLUSTER:-papillon} PORT=${PORT:-18097} IMG=localhost/papillon:k8s
k() { kubectl --context "kind-$CLUSTER" "$@"; }
if [ "${1:-}" = delete ]; then kind delete cluster --name "$CLUSTER"; exit; fi
kind get clusters 2>/dev/null | grep -qx "$CLUSTER" || kind create cluster --name "$CLUSTER"

fails=0
ok() { echo "  ok    $1"; }
bad() { echo "  FAIL  $1"; [ -n "${2:-}" ] && echo "$2" | sed 's/^/        /' | head -20; fails=$((fails + 1)); }
check() { local name=$1; shift; if out=$("$@" 2>&1); then ok "$name"; else bad "$name" "$out"; fi; }
until_ok() { local secs=$1; shift; for _ in $(seq "$secs"); do "$@" >/dev/null 2>&1 && return; sleep 1; done; "$@"; }

echo "Building the image and loading it into the cluster"
$E build -q -f deploy/Containerfile -t $IMG . >/dev/null
tar=$(mktemp); $E save $IMG -o "$tar" >/dev/null; kind load image-archive "$tar" --name "$CLUSTER" >/dev/null; rm -f "$tar"

echo "Starting from an empty database"
k delete namespace papillon database --ignore-not-found --wait >/dev/null
k create namespace database >/dev/null; k create namespace papillon >/dev/null
k -n database apply -f - >/dev/null <<'Y'
apiVersion: apps/v1
kind: Deployment
metadata: { name: postgres }
spec:
  selector: { matchLabels: { app: postgres } }
  template:
    metadata: { labels: { app: postgres } }
    spec:
      containers:
        - name: postgres
          image: docker.io/library/postgres:17
          env: [{ name: POSTGRES_USER, value: papillon }, { name: POSTGRES_PASSWORD, value: k8s-test-pw }, { name: POSTGRES_DB, value: papillon }]
          readinessProbe: { exec: { command: [pg_isready, -U, papillon] }, periodSeconds: 2 }
---
apiVersion: v1
kind: Service
metadata: { name: postgres }
spec: { selector: { app: postgres }, ports: [{ port: 5432 }] }
Y
k -n papillon create secret generic papillon --from-literal=db-password=k8s-test-pw \
  --from-literal=secret-key="$(head -c32 /dev/urandom | base64)" --from-literal=admin-password=k8s-console-pw-1 >/dev/null
k -n database rollout status deploy/postgres --timeout=180s >/dev/null

echo "Applying deploy/kubernetes.yaml"
sed -e "s#registry.example.com/papillon:0.1.0#$IMG#" -e "s#https://apps.example.com#http://127.0.0.1:$PORT#" deploy/kubernetes.yaml | k apply -f - >/dev/null
check "web nodes become ready" k -n papillon rollout status deploy/papillon-web --timeout=240s
check "engine nodes start" k -n papillon rollout status deploy/papillon-engine --timeout=240s

k -n papillon port-forward svc/papillon "$PORT:80" >/dev/null 2>&1 & pf=$!; trap 'kill $pf 2>/dev/null' EXIT
url=http://127.0.0.1:$PORT
check "the service answers" until_ok 30 curl -fsS "$url/health/ready"
web() { k -n papillon exec deploy/papillon-web -- papillon "$@"; }
key=$(web key add k8s-test --user admin | grep -oE '\S{30,}' | head -1)
api() { curl -fsS -H "appian-api-key: $key" "$url/suite/api/$1"; }
nodes() { api admin/overview | python3 -c 'import json,sys; n=json.load(sys.stdin)["nodes"]; print(sum(x["up"] for x in n), len(n))'; }
check "the first admin exists once" bash -c "[ \"\$(kubectl --context kind-$CLUSTER -n papillon exec deploy/papillon-web -- papillon user list | grep -c '^admin')\" = 1 ]"
r=""; for _ in $(seq 60); do r=$(nodes 2>/dev/null || true); [ "$r" = "4 4" ] && break; sleep 1; done
[ "$r" = "4 4" ] && ok "all four nodes report in" || bad "all four nodes report in" "up, listed: $r"
out=$(web deploy import /usr/share/papillon/examples/equipment-requests.zip --name "Equipment Requests" --url http://localhost:8080 --key "$key" 2>&1 || true)
case "$out" in *COMPLETED*) ok "the sample application deploys";; *) bad "the sample application deploys" "$out";; esac

echo "Rolling out a new version while people use it"
# Requests go through the Service from inside the cluster, as real traffic does. port-forward sticks to one pod.
k -n papillon run traffic --restart=Never --image=docker.io/curlimages/curl --command -- sh -c \
  'f=0; n=0; while [ ! -e /tmp/stop ]; do n=$((n+1)); curl -fsS -o /dev/null --max-time 3 http://papillon/suite/ || f=$((f+1)); sleep 0.2; done; echo "$n $f"; sleep 30' >/dev/null
k -n papillon wait --for=condition=Ready pod/traffic --timeout=120s >/dev/null
k -n papillon rollout restart deploy/papillon-web deploy/papillon-engine >/dev/null
k -n papillon rollout status deploy/papillon-web --timeout=300s >/dev/null; k -n papillon rollout status deploy/papillon-engine --timeout=300s >/dev/null
sleep 15; k -n papillon exec traffic -- touch /tmp/stop; sleep 2
read -r n f < <(k -n papillon logs traffic | tail -1); k -n papillon delete pod traffic --wait=false >/dev/null
[ "${f:-x}" = 0 ] && ok "no failed requests during the rollout ($n requests)" || bad "no failed requests during the rollout" "${f:-?} of ${n:-?} failed"
kill $pf 2>/dev/null; wait $pf 2>/dev/null || true
k -n papillon port-forward svc/papillon "$PORT:80" >/dev/null 2>&1 & pf=$!
until_ok 30 curl -fsS "$url/health/ready" >/dev/null || true
key=$(web key add k8s-test-2 --user admin | grep -oE '\S{30,}' | head -1)
r=""; for _ in $(seq 90); do r=$(nodes 2>/dev/null || true); [ "${r%% *}" = 4 ] && break; sleep 1; done
[ "${r%% *}" = 4 ] && ok "four nodes up after the rollout" || bad "four nodes up after the rollout" "up, listed: $r"
[ "$r" = "4 4" ] && ok "replaced pods leave the node list" || bad "replaced pods leave the node list" "up, listed: $r"
restarts=$(k -n papillon get pods -l app=papillon -o jsonpath='{range .items[*]}{.status.containerStatuses[0].restartCount}{"\n"}{end}' | awk '{s+=$1} END {print s+0}')
[ "$restarts" = 0 ] && ok "no pod restarted" || bad "no pod restarted" "$restarts restarts. kubectl --context kind-$CLUSTER -n papillon logs <pod> --previous shows why"
conns=$(k -n database exec deploy/postgres -- psql -U papillon -tAc "select count(*) from pg_stat_activity where datname='papillon'")
[ "$conns" -le 40 ] && ok "idle nodes hold few database connections ($conns)" || bad "idle nodes hold few database connections" "$conns open"
echo
[ $fails -eq 0 ] && echo "All passed." || { echo "$fails failed."; exit 1; }
