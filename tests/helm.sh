#!/usr/bin/env bash
# No cluster. First run downloads the Kubernetes and CRD schemas.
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
crd='datreeio/CRDs-catalog/main/{{.Group}}/{{.ResourceKind}}_{{.ResourceAPIVersion}}'
schema="https://raw.githubusercontent.com/{{if eq .ResourceKind \"servicemonitor\" \"prometheusrule\" \"cluster\" \"virtualservice\" \"peerauthentication\" \"authorizationpolicy\" \"applicationset\" \"gitrepository\" \"helmrelease\"}}$crd{{else}}$core{{end}}.json"
validate() {
  kubeconform -strict -summary -kubernetes-version "$version" -cache target/kubeconform \
    -schema-location "$schema" "$1"
}
digest=sha256:$(printf '%064d' 1)
validate deploy/gitops/argocd.yaml
validate deploy/gitops/flux.yaml
for env in dev test prod; do
  echo "== Helm $env"
  validate "deploy/cnpg/$env.yaml"
  values=deploy/helm/environments/$env.yaml
  pin=deploy/gitops/images/$env.yaml
  helm template "papillon-$env" "$chart" -n "papillon-$env" -f "$values" -f "$pin" >"$work/gitops.yaml"
  validate "$work/gitops.yaml"
  test "$(grep -Fc "@$(awk '/^  digest:/ {print $2}' "$pin")" "$work/gitops.yaml")" = 3
  helm lint --strict "$chart" -f "$values" --set image.digest="$digest" --kube-version "$version"
  helm template papillon "$chart" -n "papillon-$env" -f "$values" --set image.digest="$digest" --kube-version "$version" >"$work/$env.yaml"
  validate "$work/$env.yaml"
  helm template papillon "$chart" -f "$values" --set image.digest="$digest" -f deploy/helm/examples/cnpg.yaml >"$work/db.yaml"
  validate "$work/db.yaml"
  for pattern in papillon-db-rw papillon-db-app papillon-db-ca 'key: ca.crt'; do
    test "$(grep -c "$pattern" "$work/db.yaml")" = 2
  done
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

helm template blue "$chart" --kube-version "$version" --set serviceMonitor.enabled=true \
  --set httpsCAConfigMap=extra-roots,existingSecret=external,image.digest="$digest" \
  --set-json 'networkPolicy.egress=[]' --set ingress.enabled=false >"$work/options.yaml"
validate "$work/options.yaml"
grep -qx 'kind: ServiceMonitor' "$work/options.yaml"
test "$(grep -c "image: .*@$digest" "$work/options.yaml")" = 3
test "$(grep -c PAPILLON_HTTPS_CA_FILE "$work/options.yaml")" = 2
test "$(grep -c 'name: "external"' "$work/options.yaml")" = 8
test "$(grep -c '^kind: Ingress$' "$work/options.yaml")" = 0
helm template papillon "$chart" -f deploy/helm/examples/daf-icam.yaml \
  --set networkPolicy.allowDNS=true,networkPolicy.databasePeer.ipBlock.cidr=192.0.2.10/32,networkPolicy.ingressCIDR=192.0.2.0/24 >"$work/icam.yaml"
validate "$work/icam.yaml"
for pattern in PAPILLON_SSO_OIDC_CLIENT_SECRET_FILE 'key: oidc-client-secret' '192.0.2.10/32' kube-dns 'mountPath: /etc/papillon/ca'; do
  test "$(grep -c "$pattern" "$work/icam.yaml")" = 2
done
if grep -q 'name: PAPILLON_SSO_OIDC_CLIENT_SECRET$' "$work/icam.yaml"; then exit 1; fi
helm template blue "$chart" --set-json 'extraEnv=[{"name":"PAPILLON_DB_PASSWORD_FILE","value":"/keys/password"}]' \
  --set-json 'extraVolumes=[{"name":"keys","secret":{"secretName":"db"}}]' \
  --set-json 'extraVolumeMounts=[{"name":"keys","mountPath":"/keys","readOnly":true}]' >"$work/files.yaml"
validate "$work/files.yaml"
test "$(grep -c PAPILLON_DB_PASSWORD_FILE "$work/files.yaml")" = 2
if grep -q 'key: db-password' "$work/files.yaml"; then exit 1; fi
grep -Fq '\n\n' "$work/icam.yaml"
test "$(grep -c '192.0.2.0/24' "$work/icam.yaml")" = 1
test "$(grep -c 'nodeTaintsPolicy: Honor' "$work/prod.yaml")" = 4
test "$(grep -c 'matchLabelKeys: .*pod-template-hash' "$work/prod.yaml")" = 4
if helm template papillon "$chart" -f deploy/helm/environments/prod.yaml >/dev/null 2>&1; then exit 1; fi
helm template blue "$chart" --set istio.enabled=true,serviceMonitor.enabled=true >"$work/mesh.yaml"
validate "$work/mesh.yaml"
if grep -qx 'kind: Ingress' "$work/mesh.yaml"; then exit 1; fi
grep -qx 'kind: VirtualService' "$work/mesh.yaml"
grep -q 'mode: STRICT' "$work/mesh.yaml"
grep -q 'cluster.local/ns/istio-system/sa/' "$work/mesh.yaml"
test "$(grep -cx 'kind: AuthorizationPolicy' "$work/mesh.yaml")" = 2
for pattern in 'runAsNonRoot: true' 'drop: \[ALL\]'; do
  test "$(grep -c "$pattern" "$work/mesh.yaml")" = 3
done
for pattern in 'cpu: "1"' startupProbe readinessProbe livenessProbe; do
  test "$(grep -c "$pattern" "$work/mesh.yaml")" = 2
done
for invalid in 'extraVolumes[0].hostPath.path=/tmp' image.tag=latest typo=true web.autoscaling.typo=true database.tls=verify image.digest=oops web.autoscaling.enabled=true,web.autoscaling.maxReplicas=1; do
  if helm template papillon "$chart" --set "$invalid" >/dev/null 2>&1; then
    echo "Unexpectedly accepted $invalid" >&2
    exit 1
  fi
done

helm template blue "$chart" -n team --set prometheusRule.enabled=true,serviceMonitor.enabled=true,database.pool=11 \
  --set prometheusRule.ingressNginx=true,grafanaDashboard.enabled=true >"$work/monitor.yaml"
validate "$work/monitor.yaml"
grep -Fq 'namespace="team",service="blue-metrics",state="busy"} >= 11' "$work/monitor.yaml"
grep -Fq 'status="paused"' "$work/monitor.yaml"
for state in failed late; do
  grep -F -A1 "max(papillon_jobs{ namespace=\"team\",service=\"blue-metrics\",state=\"$state\"}) > 0" "$work/monitor.yaml" | grep -q 'for: 10m'
done
grep -Fq 'status="503"' "$work/monitor.yaml"
grep -Fq 'ssl_expire_time_seconds' "$work/monitor.yaml"
grep -Fq 'papillon-operations' "$work/monitor.yaml"
if grep -Eq '^kind: (PrometheusRule|ConfigMap)$' "$work/dev.yaml"; then exit 1; fi

if helm template blue "$chart" --set backup.enabled=true >/dev/null 2>&1; then exit 1; fi
helm template blue "$chart" --set backup.enabled=true,backup.existingClaim=archives,backup.suspend=true \
  --set image.digest="$digest" -f deploy/helm/examples/cnpg.yaml >"$work/backup.yaml"
validate "$work/backup.yaml"
test "$(grep -c papillon-db-app "$work/backup.yaml")" = 3
test "$(grep -c papillon-db-ca "$work/backup.yaml")" = 3
grep -q 'concurrencyPolicy: Forbid' "$work/backup.yaml"
grep -q 'claimName: "archives"' "$work/backup.yaml"
grep -Fq "papillon backup \"\$file.partial\"" "$work/backup.yaml"
if grep -qx 'kind: CronJob' "$work/prod.yaml"; then exit 1; fi

grep -Fq 'helm.sh/hook: test' "$work/prod.yaml"
grep -Fq '"papillon", "health", "--url", "http://papillon.papillon-prod.svc"' "$work/prod.yaml"
grep -Fq 'serviceAccountName: blue-ready' "$work/mesh.yaml"
grep -Fq 'paths: ["/health/ready"]' "$work/mesh.yaml"
grep -Fq '"holdApplicationUntilProxyStarts":true' "$work/mesh.yaml"
grep -Fq 'sidecar.istio.io/nativeSidecar: "false"' "$work/mesh.yaml"
grep -Fq 'POST /quitquitquit' "$work/mesh.yaml"
if grep -q 'quitquitquit' "$work/prod.yaml"; then exit 1; fi
