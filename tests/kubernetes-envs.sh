#!/usr/bin/env bash
# Dedicated disposable kind cluster. Deletes and recreates its three test namespaces.
# tests/kubernetes-envs.sh [cnpg|restore|upgrade|delete]
set -euo pipefail
cd "$(dirname "$0")/.."
E=${CONTAINER_ENGINE:-$(command -v podman || command -v docker)}
if [[ $(basename "$E") == podman ]]; then export KIND_EXPERIMENTAL_PROVIDER=podman; fi
CLUSTER=${CLUSTER:-papillon-envs}
context=kind-$CLUSTER
k() { kubectl --context "$context" "$@"; }
if [[ ${1:-} == delete ]]; then kind delete cluster --name "$CLUSTER"; exit; fi
case ${1:-} in
  cnpg) cnpg=true ;;
  ""|restore|upgrade) cnpg=false ;;
  *) echo "usage: $0 [cnpg|restore|upgrade|delete]" >&2; exit 2 ;;
esac
mkdir -p target
work=$(mktemp -d target/kind-envs.XXXXXXXX)
export KUBECONFIG=$PWD/$work/kubeconfig
mode=${1:-default}
requests=unknown
failures=unknown
cleanup() {
  local status=$?
  if [[ -n ${pf:-} ]]; then kill "$pf" 2>/dev/null || true; wait "$pf" || true; fi
  if [[ -n ${traffic_started:-} ]]; then
    k -n papillon-dev delete pod traffic --ignore-not-found --wait=false >/dev/null 2>&1 || true
  fi
  if [[ -f $work/previous/.git ]]; then git worktree remove "$work/previous"; fi
  rm -rf "$work"
  echo "kubernetes-envs: mode=$mode requests=$requests failures=$failures exit=$status"
}
trap cleanup EXIT
until_ok() {
  for _ in {1..60}; do if "$@"; then return; fi; sleep 1; done
  echo "Timed out waiting for $1" >&2
  return 1
}
if [[ ${1:-} == upgrade ]]; then
  base=${CHART_BASE:-main^}
  git worktree add --detach "$work/previous" "$base"
  test -f "$work/previous/deploy/helm/papillon/Chart.yaml"
fi
clusters=$(kind get clusters)
if grep -Fxq "$CLUSTER" <<<"$clusters"; then
  kind get kubeconfig --name "$CLUSTER" >"$KUBECONFIG"
else
  kind create cluster --name "$CLUSTER" --kubeconfig "$KUBECONFIG"
fi

db_values=(--set database.host=postgres --set-string "database.tls=off,database.caConfigMap=")
if $cnpg; then
  curl -fsSL https://raw.githubusercontent.com/cloudnative-pg/cloudnative-pg/v1.27.1/releases/cnpg-1.27.1.yaml >"$work/operator.yaml"
  echo "0c60c2682eeacf5339d87368a87f4a8ff2e46b70a4f85dc7783cb1bb9cc5b9d7  $work/operator.yaml" | sha256sum -c -
  k apply --server-side -f "$work/operator.yaml"
  k -n cnpg-system rollout status deploy/cnpg-controller-manager --timeout=300s
  db_values=(-f deploy/helm/examples/cnpg.yaml)
fi

# Two distinct binaries so the heartbeat proves the rollout reached every node.
repo=localhost/papillon-envs
mkdir "$work/src"
cp -R Cargo.toml Cargo.lock crates web examples "$work/src/"
version=$(awk -F '"' '/^version = / {print $2; exit}' Cargo.toml)
build() {
  "$E" build -q -f deploy/Containerfile -t "$repo:$1" "$work/src"
  "$E" save -o "$work/$1.tar" "$repo:$1"
  kind load image-archive "$work/$1.tar" --name "$CLUSTER"
}
build "$version"
next=${version%.*}.$((${version##*.}+1))-ha.1
sed -i "/^version = /s/\"$version\"/\"$next\"/" "$work/src/Cargo.toml"
sed -i "/^name = \"papillon-/ {n;s/\"$version\"/\"$next\"/;}" "$work/src/Cargo.lock"
build "$next"

# Local kind images have tags only. Exercise prod sizing under the test image policy.
# No ingress controller, metrics server, zone labels or managed DB on this cluster.
backup_values=()
release() {
  local root=${3:-.}
  local options=()
  # Before environment-specific image policies the chart had no environment key.
  if grep -q '^environment:' "$root/deploy/helm/papillon/values.yaml"; then
    options=(--set environment=test)
  fi
  helm upgrade --install papillon "$root/deploy/helm/papillon" --kube-context "$context" \
    -n "papillon-$1" -f "$root/deploy/helm/environments/$1.yaml" --wait --timeout 6m \
    "${options[@]}" --set image.repository="$repo",image.pullPolicy=Never --set-string image.tag="$2" \
    "${db_values[@]}" "${backup_values[@]}" --set database.pool=8 \
    --set ingress.enabled=false,spread=ScheduleAnyway,web.autoscaling.enabled=false \
    --set serverURL="http://papillon.papillon-$1.svc",networkPolicy.ingressNamespace=papillon-dev
}
declare -A keys
for env in dev test prod; do
  ns=papillon-$env
  k delete namespace "$ns" --ignore-not-found --wait
  k create namespace "$ns"
  if $cnpg; then
    k apply -f "deploy/cnpg/$env.yaml"
    k -n "$ns" wait --for=condition=Ready cluster.postgresql.cnpg.io/papillon-db --timeout=600s
  else
    k -n "$ns" apply -f - <<'YAML'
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
          env:
            - { name: POSTGRES_USER, value: papillon }
            - { name: POSTGRES_PASSWORD, value: disposable-kind-db }
          readinessProbe:
            exec: { command: [pg_isready, -h, "127.0.0.1", -U, papillon] }
            periodSeconds: 2
---
apiVersion: v1
kind: Service
metadata: { name: postgres }
spec: { selector: { app: postgres }, ports: [{ port: 5432 }] }
YAML
    k -n "$ns" rollout status deploy/postgres --timeout=180s
  fi
  k -n "$ns" create secret generic papillon --from-literal=db-password=disposable-kind-db \
    --from-literal=secret-key="$(head -c32 /dev/urandom | base64)" \
    --from-literal=admin-password="$(head -c24 /dev/urandom | base64)"
  if [[ ${1:-} == restore && $env == prod ]]; then
    k -n "$ns" apply -f - <<'YAML'
apiVersion: v1
kind: PersistentVolumeClaim
metadata: { name: archives }
spec:
  accessModes: [ReadWriteOnce]
  resources: { requests: { storage: 1Gi } }
YAML
    backup_values=(--set "backup.enabled=true,backup.existingClaim=archives,backup.suspend=true")
  fi
  if [[ ${1:-} == upgrade && $env == prod ]]; then
    release "$env" "$version" "$work/previous"
  else
    release "$env" "$version"
  fi
  keys[$env]=$(k -n "$ns" exec deploy/papillon-web -- papillon key add promotion --user admin --days 1)
done

# Build through Designer on dev. Only the build uses a pod-bound port forward.
kubectl --context "$context" -n papillon-dev port-forward svc/papillon :80 >"$work/forward" 2>&1 &
pf=$!
forward_ready() { grep -q 'Forwarding from 127.0.0.1:' "$work/forward"; }
until_ok forward_ready
port=$(sed -n 's/^Forwarding from 127.0.0.1:\([0-9]*\) .*/\1/p' "$work/forward")
PAPILLON_URL="http://127.0.0.1:$port" PAPILLON_API_KEY="${keys[dev]}" \
  python3 tools/build_sample.py "$work/app.zip" | tee "$work/build"
app=$(awk '/^wrote / {print $NF}' "$work/build")
[[ $app =~ ^[a-f0-9-]{36}$ ]]
kill "$pf"; wait "$pf" || true; pf=

# The CLI reads both keys on stdin so they stay out of the exec command line.
transfer() {
  printf '%s\n%s\n' "${keys[$1]}" "${keys[$2]}" | k -n papillon-dev exec -i deploy/papillon-web -- \
    sh -ec 'read -r PAPILLON_FROM_KEY; read -r PAPILLON_API_KEY
            export PAPILLON_FROM_KEY PAPILLON_API_KEY
            exec papillon deploy "$@"' sh "$3" "$app" \
    --from-url "http://papillon.papillon-$1.svc" --url "http://papillon.papillon-$2.svc"
}
compare_equal() {
  transfer "$1" "$2" compare | tee "$work/compare"
  awk '$1 != "UNCHANGED" {exit 1} END {if (!NR) exit 1}' "$work/compare"
}
promote() {
  transfer "$1" "$2" compare | tee "$work/compare"
  grep -q "^SOURCE_ONLY .*$app" "$work/compare"
  transfer "$1" "$2" promote | tee "$work/result"
  grep -q IMPORTED "$work/result"
  compare_equal "$1" "$2"
}
promote dev test
promote test prod

# Count every fresh connection, including timeouts. No retries or port-forward.
traffic() { k -n papillon-dev exec traffic -- "$@"; }
k -n papillon-dev run traffic --restart=Never --image=docker.io/curlimages/curl --command -- sh -ec '
  while [ ! -s /tmp/key ]; do sleep 0.1; done
  key=$(cat /tmp/key)
  n=0; failures=0
  while [ ! -e /tmp/stop ]; do
    n=$((n+1))
    if ! code=$(curl -sS --max-time 4 -o /tmp/body -w "%{http_code}" -H "appian-api-key: $key" \
        http://papillon.papillon-prod.svc/suite/webapi/equipment-requests) ||
        [ "$code" != 200 ] || ! grep -qx "\[\]" /tmp/body; then
      failures=$((failures+1)); echo "request $n failed ($code)"
    fi
    echo "$n $failures" >/tmp/current; mv /tmp/current /tmp/count
    sleep 0.2
  done
  touch /tmp/done
  sleep 120'
traffic_started=1
k -n papillon-dev wait --for=condition=Ready pod/traffic --timeout=180s
printf '%s\n' "${keys[prod]}" | k -n papillon-dev exec -i traffic -- sh -c 'cat >/tmp/key'
progress() {
  local n failed
  read -r n failed < <(traffic cat /tmp/count) || return 1
  requests=$n
  failures=$failed
  if (( failures > ${allowed_failures:-0} )); then k -n papillon-dev logs traffic; exit 1; fi
  (( n > $1 ))
}
prod() { k -n papillon-prod "$@"; }
primary() { prod get cluster.postgresql.cnpg.io papillon-db -o jsonpath='{.status.currentPrimary}'; }
sql() {
  if $cnpg; then
    prod exec "$(primary)" -c postgres -- psql -U postgres -d papillon -v ON_ERROR_STOP=1 -qtAc "$1"
  else
    prod exec deploy/postgres -- psql -U papillon -v ON_ERROR_STOP=1 -qtAc "$1"
  fi
}
# With SMTP unset the worker must move this one queued message to held.
queue_probe() {
  sql "with probe as (
         insert into pp_outbox(recipients,subject,body)
         values ('test@example.invalid','kind engine probe','test') returning id
       )
       insert into pp_job(kind,payload,run_at)
       select 'email',jsonb_build_object('id',id),now() from probe"
}
processed() {
  [[ $(sql "select status from pp_outbox where subject='kind engine probe' order by id desc limit 1") == held ]]
}
healthy() {
  local roles
  roles=$(sql \
    "select string_agg(roles, ',' order by roles) from pp_node where version='$1' and seen_at > now() - interval '15 seconds'") || return 1
  [[ $roles == engine,engine,web,web,web ]]
}
until_ok healthy "$version"
until_ok progress 5
read -r before _ < <(traffic cat /tmp/count)
release prod "$next"
until_ok healthy "$next"
until_ok progress "$((before+5))"
helm test papillon --kube-context "$context" -n papillon-prod --timeout 2m
read -r before _ < <(traffic cat /tmp/count)
victims=()
for role in web engine; do
  pod=$(prod get pods -l "app.kubernetes.io/instance=papillon,role=$role" -o jsonpath='{.items[0].metadata.name}')
  victims+=("$pod")
done
prod delete pod "${victims[@]}" --wait=false
queue_probe
until_ok processed
prod wait --for=delete pod "${victims[@]}" --timeout=120s
for role in web engine; do prod rollout status "deploy/papillon-$role" --timeout=300s; done
until_ok healthy "$next"
until_ok progress "$((before+10))"
if $cnpg; then
  # Only database election can interrupt requests. Require sustained recovery.
  old=$(primary)
  [[ -n $old ]]
  prod delete pod "$old" --wait=false
  recovered() {
    local writer n failures
    writer=$(primary) || return 1
    [[ -n $writer && $writer != "$old" ]] || return 1
    [[ $(sql 'select pg_is_in_recovery()') == f ]] || return 1
    read -r n failures < <(traffic cat /tmp/count) || return 1
    if [[ $failures != "$allowed_failures" ]]; then
      allowed_failures=$failures
      before=$n
    fi
    (( n >= before + 10 ))
  }
  allowed_failures=-1
  until_ok recovered
  echo "CNPG promoted $(primary) after deleting $old"
  until_ok healthy "$next"
  queue_probe
  until_ok processed
fi
traffic touch /tmp/stop
until_ok traffic test -f /tmp/done
progress "$before"
compare_equal test prod
echo "Both promotions, upgrade and pod replacements passed."

if [[ ${1:-} == restore ]]; then
  # An authenticated comparison needs the production key. Prove it disappears
  # before recovery and works again after restoring onto the stopped database.
  key_count() { sql "select count(*) from pp_api_key where name='promotion'"; }
  [[ $(key_count) == 1 ]]
  prod create job snapshot --from=cronjob/papillon-backup
  prod wait --for=condition=complete job/snapshot --timeout=180s
  archive=$(prod logs job/snapshot | sed -n 's|^Archive: /backups/||p')
  prod get cronjob papillon-backup -o json | jq -e --arg archive "$archive" -f deploy/helm/restore.jq >"$work/restore.json"
  prod scale deploy/papillon-web deploy/papillon-engine --replicas=0
  prod wait --for=delete pod -l app.kubernetes.io/instance=papillon --timeout=120s
  quiet() { [[ $(sql "select count(*) from pp_node where seen_at > now() - interval '30 seconds'") == 0 ]]; }
  until_ok quiet
  sql "delete from pp_api_key where name='promotion'"
  [[ $(key_count) == 0 ]]
  prod create -f "$work/restore.json"
  prod wait --for=condition=complete job/papillon-restore --timeout=180s
  [[ $(key_count) == 1 ]]
  prod scale deploy/papillon-web --replicas=3
  prod scale deploy/papillon-engine --replicas=2
  for role in web engine; do prod rollout status "deploy/papillon-$role" --timeout=300s; done
  until_ok healthy "$next"
  compare_equal test prod
  echo "Recovered the deleted production API key and verified the application."
fi
