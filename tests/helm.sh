#!/usr/bin/env bash
# No cluster. First run downloads the Kubernetes and ServiceMonitor schemas.
set -euo pipefail
cd "$(dirname "$0")/.."
chart=deploy/helm/papillon
version=${KUBE_VERSION:-1.32.0}
mkdir -p target/kubeconform
work=$(mktemp -d target/helm.XXXXXXXX)
trap 'rm -rf "$work"' EXIT
# Route the CRD directly to its schema. Trying the Kubernetes registry first
# needs a live 404 response even when both registries' schemas are cached.
core='yannh/kubernetes-json-schema/master/{{.NormalizedKubernetesVersion}}-standalone{{.StrictSuffix}}/{{.ResourceKind}}{{.KindSuffix}}'
monitor='datreeio/CRDs-catalog/main/{{.Group}}/{{.ResourceKind}}_{{.ResourceAPIVersion}}'
schema="https://raw.githubusercontent.com/{{if eq .ResourceKind \"servicemonitor\"}}$monitor{{else}}$core{{end}}.json"
validate() {
  kubeconform -strict -summary -kubernetes-version "$version" -cache target/kubeconform \
    -schema-location "$schema" "$1"
}
for env in dev test prod; do
  echo "== Helm $env"
  values=deploy/helm/environments/$env.yaml
  helm lint --strict "$chart" -f "$values" --kube-version "$version"
  helm template papillon "$chart" -n "papillon-$env" -f "$values" --kube-version "$version" >"$work/$env.yaml"
  validate "$work/$env.yaml"
  for kind in Deployment PodDisruptionBudget NetworkPolicy; do
    test "$(grep -cx "kind: $kind" "$work/$env.yaml")" = 2
  done
  grep -qx 'kind: Ingress' "$work/$env.yaml"
  grep -q 'selector: .*role: web' "$work/$env.yaml"
done
grep -q 'minReplicas: 3' "$work/prod.yaml"
grep -q 'replicas: 2' "$work/prod.yaml"
test "$(grep -c '^  replicas:' "$work/prod.yaml")" = 1
test "$(grep -c 'PAPILLON_DB_TLS, value: "verify"' "$work/prod.yaml")" = 2

digest=sha256:$(printf '%064d' 1)
helm template blue "$chart" --kube-version "$version" --set serviceMonitor.enabled=true \
  --set httpsCAConfigMap=extra-roots,existingSecret=external,image.digest="$digest" \
  --set-json 'networkPolicy.egress=[]' --set ingress.enabled=false >"$work/options.yaml"
validate "$work/options.yaml"
grep -qx 'kind: ServiceMonitor' "$work/options.yaml"
test "$(grep -c "image: .*@$digest" "$work/options.yaml")" = 2
test "$(grep -c PAPILLON_HTTPS_CA_FILE "$work/options.yaml")" = 2
test "$(grep -c 'name: "external"' "$work/options.yaml")" = 8
test "$(grep -c '^kind: Ingress$' "$work/options.yaml")" = 0
for invalid in database.tls=verify image.digest=oops web.autoscaling.enabled=true,web.autoscaling.maxReplicas=1; do
  if helm template papillon "$chart" --set "$invalid" >/dev/null 2>&1; then
    echo "Unexpectedly accepted $invalid" >&2
    exit 1
  fi
done
