#!/usr/bin/env bash
# Run from the repository root with kestrel.zip and test.properties in lab-out/. Supply the destination key on stdin.
set -euo pipefail
if (( $# < 1 || $# > 2 )); then
  echo 'Usage: bash kestrel-deploy.sh TARGET_ORIGIN [DEPLOYMENT_UUID]' >&2
  exit 2
fi
base=${1:?target origin}/suite/deployment-management/v2
read -rs key
request() {
  printf 'appian-api-key: %s\n' "$key" | curl -q -gfsS --max-time 30 -H @- "$@"
}
submit() {
  request -H 'Action-Type: import' \
    -F 'json={"name":"Kestrel promotion","packageFileName":"kestrel.zip","customizationFileName":"test.properties"};type=application/json' \
    -F 'file0=@lab-out/kestrel.zip' -F 'file1=@lab-out/test.properties' "$base/$1" |
    python3 -c 'import json,sys; print(json.load(sys.stdin)["uuid"])'
}
poll() {
  local result state i
  for ((i=0; i<60; i++)); do
    result=$(request "$base/$1/$2")
    state=$(python3 -c 'import json,sys; print(json.load(sys.stdin)["status"])' <<<"$result")
    echo "$1 $2 $state"
    case "$state" in
      IN_PROGRESS) sleep 1 ;;
      PENDING_REVIEW) [[ $1 == deployments ]] || return 1; return 0 ;;
      COMPLETED)
        if [[ $1 == inspections ]]; then
          python3 -c 'import json,sys
p = json.load(sys.stdin)["summary"]["problems"]
print(p)
sys.exit(int(p["totalErrors"] != 0 or p["totalWarnings"] != 0))' <<<"$result"
        fi
        return 0 ;;
      *) echo "$result" >&2; return 1 ;;
    esac
  done
  echo "Timed out. Check this UUID before resubmitting." >&2
  return 1
}
if (( $# == 2 )); then
  # Even an empty or mistyped status argument must never start a new import.
  [[ $2 =~ ^[[:xdigit:]]{8}(-[[:xdigit:]]{4}){3}-[[:xdigit:]]{12}$ ]] || {
    echo 'Expected a deployment UUID' >&2
    exit 2
  }
  poll deployments "$2"
else
  inspection=$(submit inspections)
  poll inspections "$inspection"
  deployment=$(submit deployments)
  poll deployments "$deployment"
fi
