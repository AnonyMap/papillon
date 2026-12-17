# Papillon on Kubernetes

Use one Helm release, database, encryption key and DNS name per environment.
The public Service sends requests to web pods. Engine pods claim background
work from PostgreSQL. Sessions and process state survive pod replacement.
There is no need for session affinity. Make the PostgreSQL writer and ingress
highly available as well.

The [chart](../deploy/helm/papillon) targets Kubernetes 1.25 or later. Strict spread (prod) requires 1.27+ with MatchLabelKeysInPodTopologySpread and NodeInclusionPolicyInPodTopologySpread enabled. The
[plain example](../deploy/kubernetes.yaml) remains independent. Don't install
both under the same name in one namespace.

## Choose a profile

| [Values](../deploy/helm/environments) | Web | Engine | Database | Placement |
|---|---:|---:|---|---|
| dev.yaml | 1 | 1 | postgres in papillon-dev | Prefer spread |
| test.yaml | 2 | 2 | postgres in papillon-test | Prefer spread |
| prod.yaml | 3–8 | 2 | Managed writer, verified TLS | Require spread |

Dev and test assume an existing PostgreSQL Service and use plaintext DB
connections for isolated labs. Use verified TLS on shared networks. The chart
doesn't create databases, accounts, Secrets, certificates or namespaces.
Run the commands below from the repository root, with kubectl and Helm
pointing at the intended cluster.

## Prepare production

1. Provision a multi-zone PostgreSQL writer endpoint (17 is tested). Use a
   dedicated database and owner with permission to create schemas and tables
   and migrate them. Enable backups and point-in-time recovery. Check the
   connection budget below before installing.
2. Provide nodes labeled with hostname and zone, enough capacity in each
   zone for surge pods, a NetworkPolicy-capable CNI, a TLS ingress controller
   and the resource metrics API for the HPA. Point DNS to the controller.
3. Build with `deploy/Containerfile`, publish to your registry and record the
   immutable manifest digest. Use the same approved digest across environments.
   For a private registry set `imagePullSecrets: [{name: registry-login}]`.
4. Create the namespace and load the managed database's public CA bundle.

```sh
ns=papillon-prod
kubectl create namespace "$ns"
kubectl label namespace "$ns" pod-security.kubernetes.io/enforce=restricted
kubectl -n "$ns" create configmap postgres-ca --from-file=ca.pem=provider-roots.pem
```

### Secrets and trust

Arrange for External Secrets, Vault or another controller to synchronize a
Kubernetes Secret named `papillon` in each namespace before installation.
Change `existingSecret` for a different name. A Vault injection that writes
only files won't supply the Secret references. For manual provisioning, put
these files in a protected directory outside the repository, without trailing
newlines, and use `kubectl -n "$ns" create secret generic papillon --from-file=/secure/prod/papillon/`.

| Secret key | Contents |
|---|---|
| db-password | Password for the database user |
| secret-key | One stable random key shared by every pod in this environment. Generate once with `openssl rand -base64 32` and store securely |
| admin-password | Strong password used to create admin on an empty database. Changing this value won't reset the account |
| oidc-client-secret | Optional, for an OIDC client that needs it |

Keep secret values out of Helm values and command arguments. Use `extraEnv`
with `valueFrom.secretKeyRef` for additional credentials. Back up the encryption
key separately. Replacing it can make saved credentials unreadable. Coordinate
database password changes with the provider so existing and new pods can
connect throughout rotation. Restart both Deployments after changing a Secret
or CA under the same name. Alternatively reference a new versioned name in
the next release.

For organization roots such as an internal PKI, create another ConfigMap
with key `ca.pem` and set `httpsCAConfigMap` to its name. The chart mounts it
read-only and sets `PAPILLON_HTTPS_CA_FILE`. This adds PEM authorities to
public trust for **all outbound HTTPS**, including identity discovery, token
requests, integrations, web challenges, S3 and tracing. Only install roots
trusted for all these destinations. Use `sso.oidc.ca-file` for OIDC-only trust.
PostgreSQL uses its own `database.caConfigMap` and verifies the writer hostname.
LDAP and mail trust are separate. Neither bundle provisions the ingress certificate.

### Site values and install

Create `prod-site.yaml` with real values. Set IMAGE_DIGEST in your CI job
to the registry manifest digest (required for prod, pass as
`-e papillon_image_digest="$IMAGE_DIGEST"` to kubernetes.yml) including `sha256:`. A digest overrides the tag.

```yaml
image:
  repository: registry.example.org/platform/papillon
database:
  host: primary.prod.example.org
  name: papillon
  user: papillon
ingress:
  className: nginx
  host: apps.example.org
  tlsSecret: papillon-tls
  # annotations:
  #   cert-manager.io/cluster-issuer: corporate
networkPolicy:
  ingressNamespace: ingress-nginx
  monitoringNamespace: monitoring
```

Provide a TLS Secret in the same namespace or enable the cert-manager
annotation with your issuer. Configure HTTPS redirect at the edge. Only
`/suite` and its subpaths are published. `trustedProxy: auto` (the default) trusts forwarding headers when the
chart's ingress or Istio gateway is on and `networkPolicy.ingressCIDR` is
not set (clients in that range could reach the pods directly and forge the
header), since its NetworkPolicy lets only the ingress reach
the pods. Without that, every client shares the ingress's address, and failed
sign-ins from anyone lock out password sign-in for everyone. With another
gateway, set `true` only when all callers are trusted proxies that sanitize
forwarding headers. For an
external gateway disable `ingress.enabled`, set `serverURL` to the public
HTTPS origin and allow the gateway namespace.

```sh
helm upgrade --install papillon deploy/helm/papillon -n "$ns" \
  -f deploy/helm/environments/prod.yaml -f prod-site.yaml \
  --set-string image.digest="${IMAGE_DIGEST:?set the registry digest}" --wait --timeout 10m
kubectl -n "$ns" get deploy,pods,pdb,hpa,ingress -o wide
kubectl -n "$ns" rollout status deploy/papillon-web
kubectl -n "$ns" rollout status deploy/papillon-engine
curl -fsS https://apps.example.org/suite/ >/dev/null
```

Check for at least three ready web pods and two ready engines. Repeat with
the matching namespace, environment file and site overrides for dev and test.
Use a separate approval step for production.

## Day-2 runbook

Use the site values and install command above. For GitOps, change the
reconciled values. Check both rollouts and run `helm test papillon -n "$ns"`
after changes.

| Task | Procedure |
|---|---|
| Scale | Check [connection capacity](#scaling-and-database-capacity). Change `web.replicas` (HPA floor), `web.autoscaling.maxReplicas` or `engine.replicas`. Watch ready endpoints and job backlog. |
| Encryption key | Keep `secret-key` stable across nodes and restores. There is no built-in re-encryption command. If lost, recover the original key from escrow. Replacing the Secret alone breaks stored credentials. |
| OIDC signing key | Register the new public key alongside the old one at the IdP. Put its private PEM in a new Secret under `oidc-client-secret`, change `oidcPrivateKeySecret` and roll both roles. Startup writes the configured provider to the database. Verify a fresh sign-in before retiring the old key. If overlap is impossible, schedule downtime. |
| Renew TLS | Renew at the Gateway or through the issuer for `ingress.tlsSecret`. Check the certificate and chain served for the public hostname. For CA rotation, distribute overlapping trust first and restart clients before removing old roots. |
| Drain a node | Confirm spare capacity, healthy replicas and disruption budgets. Cordon and drain one node at a time. Review disposable volumes before allowing emptyDir deletion. Stop if evictions block. Verify replacement pods and jobs before uncordoning. |
| CNPG failover | Watch `kubectl -n "$ns" get cluster.postgresql.cnpg.io papillon-db -w`. Confirm the new primary backs `papillon-db-rw`, accepts writes and processes queued work. Check for lost writes after asynchronous promotion. Keep clients on the writer Service. |
| Restore | Follow [offline recovery](#scheduled-backup-and-one-shot-restore). Verify the application, document reads and sign-in before reopening traffic. |

## Scaling and database capacity

Enabling the HPA on an existing release can briefly reset web to one
replica while the controller takes over. Plan the change for low traffic.
`web.replicas` sets the HPA minimum when autoscaling is enabled. Helm omits
the Deployment replica count so upgrades don't reset live scaling. Verify
the HPA has reconciled before sending traffic. CPU utilization is relative
to the CPU request. Without metrics, disable `web.autoscaling.enabled` and
size for peak demand. Raise `engine.replicas` for sustained job backlog.
Measure memory, CPU throttling and database latency before raising limits.

Each pod maintains two idle regular connections and can use up to
`database.pool` (default 16) plus **eight** separate OAuth connections.
Both roles use the same caps. Size for simultaneous consumers.

```text
pool ceiling = (web maximum + engine count + surge + still-draining pods)
               × (database.pool + 8)
```

Production starts at 5 × 24 = 120 potential connections. At the HPA ceiling,
8 web + 2 engine + 2 surge = 12 pods, or 288 connections. If two additional
old pods are draining, allow 336. Termination can overlap several replacements.
Add headroom for maintenance, startup checks, backups, other clients and
provider-reserved slots. Sum across releases sharing an instance. Compare
against usable connections and monitor `pg_stat_activity`. The CLI doctor
checks configured regular pools and cannot count Kubernetes surge or HPA pods.

Both Deployments allow one surge and zero unavailable during upgrades.
Each disruption budget permits one voluntary eviction. A singleton can
therefore go offline. Budgets cannot prevent failures or direct deletes.
The scheduler balances each role across hosts and zones with maximum skew
one. Check actual placement and spare capacity. Strict spread alone cannot
supply missing zones.

## Networking and monitoring

By default the policies admit TCP 8080 from the ingress namespace to web
pods only. With `serviceMonitor.enabled: true`, a headless Service exposes
both roles to Prometheus and the monitoring namespace can also reach port
8080. Install the Prometheus Operator CRD first and match its selectors with
`serviceMonitor.labels`. Policies operate on ports, so trust the selected
namespaces for the entire HTTP port. Keep metrics off public routes. Set `metrics.allow` to the monitoring pods' network (`extraEnv: [{name: PAPILLON_METRICS_ALLOW, value: "10.42.0.0/16"}]`) so each node also refuses /metrics to anyone else.

Outbound policy follows the cluster defaults unless you supply a list of
NetworkPolicy egress rules as `networkPolicy.egress`. An empty list permits
no egress under this policy. Account for DNS, PostgreSQL and configured
external services. Check other additive policies and your CNI's treatment
of load balancer and node traffic.

For a host-network controller or IP-mode load balancer, add its observed
source range as `networkPolicy.ingressCIDR`. Restrict it to trusted proxies.
Either `networkPolicy.allowDNS: true` (TCP/UDP 53 to kube-system pods
labelled k8s-app=kube-dns) or a nonempty `networkPolicy.databasePeer`
(e.g. `{ipBlock: {cidr: 192.0.2.10/32}}` on database.port) enables egress
isolation on both roles. Rules add to the explicit list. Include all writers,
node-local DNS, IdP and integration destinations as needed.

Use `extraVolumes` and `extraVolumeMounts` with native Kubernetes entries
on both roles. Setting PAPILLON_DB_PASSWORD_FILE, PAPILLON_SECRET_KEY_FILE,
PAPILLON_ADMIN_PASSWORD_FILE or PAPILLON_SSO_OIDC_CLIENT_SECRET_FILE in
`extraEnv` omits that credential's direct Secret reference. For private_key_jwt
set `oidcPrivateKeySecret` alone to supply both the key path and auth method.
See the [ICAM overlay](../deploy/helm/examples/daf-icam.yaml).

### Audit records

A pod's `logs/` folder goes when the pod does, so each node also writes its audit records (sign-ins, failures, account and setting changes) to standard output, one JSON object a line with `"type":"audit"`:

```json
{"time":"2026-12-16T22:51:04Z","type":"audit","user":"ben","address":"203.0.113.7","action":"login","target":""}
```

Have the cluster's log collector (Fluent Bit, Vector, the Big Bang logging stack, or the cloud's agent) forward lines with `"type":"audit"` from `papillon-web` and `papillon-engine` pods to your SIEM, and keep them as long as your SSP requires. Every node writes its own, so the full record is the union across pods. Design changes are also kept in the database, in Admin → Audit.

## Promote an application

Run the CLI on a trusted runner with network access to both environments.
Supply separate administrator API keys from the runner's secret store.
For private endpoints set `PAPILLON_HTTPS_CA_FILE` on the runner too.

```sh
export PAPILLON_FROM_URL=https://dev.apps.example.org PAPILLON_FROM_KEY="$DEV_KEY"
export PAPILLON_URL=https://test.apps.example.org PAPILLON_API_KEY="$TEST_KEY"
papillon deploy compare "$APP_UUID"
# Review the differences and freeze source edits before approving.
papillon deploy promote "$APP_UUID"
papillon deploy compare "$APP_UUID"
```

Check the import log, expect UNCHANGED for matching objects and smoke-test
the application. After approval repeat with test as source and production
as target. Each command exports the current source. A comparison doesn't
pin a later promotion. Review target-only objects separately. They remain
in place. Configure credentials, local settings and business data separately.
See [deployment details](OPERATIONS.md#compare-and-promote) for customization.

## Upgrades and recovery

Back up the database, site values, Secret versions and any S3 document store.
Keep a matching copy of the bucket and encryption key for each recovery point.
Practice restoring to an isolated namespace with outbound delivery blocked.
Pod home and temporary storage are disposable. Copy any `papillon backup`
archive off the pod immediately. Environment secrets need separate recovery.

Rehearse each image upgrade in test. The first new node runs schema migration
under a database lock. Only roll mixed versions when both support the resulting
schema. Otherwise schedule downtime and stop old writers before migration.
Repeat the install command with the new digest. Watch both rollouts, application
requests, job progress and database saturation. On SIGTERM a pod reports
unready and continues serving for ten seconds within a 45-second grace period.
Ensure endpoints converge within that interval.

Helm rollback cannot reverse a database migration. For incompatible changes,
stop traffic and workers, prevent HPA rescaling, restore the previous database
and matching storage and secrets, then redeploy the previous digest and values.
Verify sign-in, document reads, timers and queued deliveries before reopening.

## Troubleshooting

| Symptom | Check |
|---|---|
| Pending pods | `kubectl -n "$ns" describe pod POD` for zone labels, surge capacity and requests |
| Failed mount or startup | Secret names and keys, CA filename, writer DNS, migration logs and database permissions |
| 503s | `/health/ready` checks PostgreSQL and draining. Inspect connection usage and `kubectl -n "$ns" logs deploy/papillon-web` |
| Ingress timeout | Controller namespace, NetworkPolicy enforcement, Service endpoints and ingress class |
| HPA shows unknown | Resource metrics API and CPU requests |
| Stalled jobs | Engine logs, node heartbeats in Admin console and database locks |

## Rehearse locally

`tests/helm.sh` needs Helm with --set-json and kubeconform. It caches schemas
under target after the first download. Set KUBE_VERSION to select another
schema version. No cluster is needed.

`tests/kubernetes-envs.sh` needs kind, kubectl, Helm, Python 3 and Podman
or Docker. It builds two binaries with different versions from the same
source. **It recreates papillon-dev, papillon-test and papillon-prod in
the dedicated papillon-envs kind cluster.** It provisions disposable
PostgreSQL instances, builds Equipment Requests, compares and promotes
twice, then checks authenticated Service traffic during a Helm upgrade
and graceful web and engine pod deletion. It also checks an engine job
and the five replacement-version heartbeats. Use
`tests/kubernetes-envs.sh delete` to remove the cluster.

Each test run ends with the selected mode (default, upgrade, restore or
cnpg), production requests, failures and exit code. On early exit the
counts reflect the last progress check or `unknown` before the first check.

The local test substitutes HTTP, local images, fixed replica counts,
soft spread and smaller database pools. It doesn't exercise real ingress,
managed failover, zone loss, autoscaling or production network enforcement.

## CloudNativePG in the application namespace

As an alternative to a managed writer, install the [CloudNativePG operator](https://cloudnative-pg.io/docs/1.27/quickstart/)
once and provide a default StorageClass. Create the application namespace
and its papillon Secret as above, omitting db-password and postgres-ca.
For example, with env set to dev, test or prod, run

```sh
kubectl apply -f "deploy/cnpg/$env.yaml"
kubectl -n "papillon-$env" wait --for=condition=Ready cluster.postgresql.cnpg.io/papillon-db --timeout=600s
```

Append `-f deploy/helm/examples/cnpg.yaml` after the environment and site
values in the Helm command. Both roles use papillon-db-rw, the password
from papillon-db-app and only ca.crt from papillon-db-ca. Restart pods
after password or root rotation. For restricted egress allow DNS and set
`networkPolicy.databasePeer: {podSelector: {matchLabels: {cnpg.io/cluster: papillon-db}}}`.

Dev has one instance, test two and prod three. These are examples with
asynchronous replication. Recent commits can be lost on promotion. Before
production size storage and connections, pin an approved PostgreSQL 17
build, enforce independent failure domains and test backups and recovery.
Keep `smartShutdownTimeout` short in your own Cluster: Papillon's connection
pool stays connected, so with the default a deleted or drained primary waits
180 seconds before CloudNativePG fails over.

Run `CLUSTER=papillon-cnpg tests/kubernetes-envs.sh cnpg` on a **disposable**
kind cluster. It installs the operator cluster-wide and recreates the three
namespaces. After the normal upgrade and replacement checks it deletes
the production primary under traffic. Requests may fail during election.
The test requires a different writer, ten consecutive successful requests,
fresh web and worker heartbeats, a processed job and matching application
objects. Clean up with `CLUSTER=papillon-cnpg tests/kubernetes-envs.sh delete`.

## Platform One and Big Bang

For an Istio sidecar namespace with the v1 networking and security CRDs,
enable injection and probe rewriting before installation. Have the platform
team configure TLS, forwarding headers and the public host on its Gateway.
Layer the following over the environment values, replacing the Gateway and
its actual workload identity with those from your installation.

```yaml
ingress:
  host: apps.example.mil
istio:
  enabled: true
  gatewayNamespace: istio-system
  gatewayName: public
  gatewayServiceAccount: istio-ingressgateway-service-account
  trustDomain: cluster.local
```

The VirtualService replaces Ingress and routes only /suite and its subpaths.
Automatic proxy trust includes this gateway. NetworkPolicy allows its
namespace. STRICT mTLS and AuthorizationPolicy require the gateway principal
on web for `/suite` and leave engine closed. With ServiceMonitor enabled, Prometheus
in the monitoring namespace can also GET /metrics on both roles, but only
from inside the mesh: STRICT mTLS resets a Prometheus without a sidecar.
When any egress rule is on, the chart also allows the sidecars to reach
istiod (`istio-system`, ports 15012 and 15017).

Papillon takes the client's address from the last X-Forwarded-For entry,
which the gateway adds. Give the gateway's Service
`externalTrafficPolicy: Local` (or proxy protocol from the load balancer), so
that entry is the client and not a node or the load balancer. Behind an HTTP
load balancer that adds the client itself, set `trustedProxyHops: 2` instead. Otherwise
everyone shares one address, and failed sign-ins lock everyone out. Check other ALLOW
policies and test that direct callers cannot reach the app.

The chart uses non-root pods, read-only container roots, dropped capabilities,
CPU and memory requests and limits, and three probes. It rejects hostPath
volumes and unpinned latest tags. Run the rendered manifests and injected
pods through your site's Kyverno policies, including registry and signature
requirements, before rollout.

## GitOps image promotion

Choose **one** controller for a fresh installation. In both examples dev
follows main, and test and prod follow the branches release/test and
release/prod of a single repository containing this chart, the three environment
files and [image pins](../deploy/gitops/images). Each creates a separate
release named papillon-dev, papillon-test or papillon-prod in the matching
namespace. Use those names for Services, Deployments and rollback commands.
Keep manually installed releases separate.

1. Fork the repository, replace the example Git URL, registry and all three
   placeholder digests, and configure the environment files for your sites.
   Create the release/test and release/prod branches from main, and
   databases, Secrets, CA bundles and ingress prerequisites first. Both
   examples create the namespaces. Configure repository credentials in the controller.
2. For Argo CD, provision an AppProject named papillon restricted to this
   repo, the three namespaces and the required namespaced kinds. Apply
   [argocd.yaml](../deploy/gitops/argocd.yaml) with kubectl. The ApplicationSet
   generates three automatically synced Applications with pruning disabled.
   For Flux instead, apply [flux.yaml](../deploy/gitops/flux.yaml) to install
   the GitRepository and three HelmReleases. Revision tracking picks up
   values changes even when Chart.yaml is unchanged.
3. Protect main with required reviews. Change only the digest in
   `deploy/gitops/images/dev.yaml` in a pull request. After merge, check
   `kubectl -n argocd get applications` or `kubectl -n flux-system get helmreleases`,
   both role rollouts, the image IDs and a live workflow. Copy that same
   digest into test.yaml on release/test, then prod.yaml on release/prod,
   in separate approved changes. A chart change on main reaches test and
   prod only when it's merged into their branches, so protect those
   branches as you would production. This promotes the runtime image. Promote application objects separately.
4. To revert a compatible image, revert the environment pin in Git. For
   database changes, follow the backup and rollback procedure above and
   suspend reconciliation during recovery.

## Alerts and dashboard

Enable `serviceMonitor.enabled` and `prometheusRule.enabled` with the
Prometheus Operator. Match both label maps to its selectors. Verify targets
carry `namespace` and `service=<release>-metrics`. The rules watch missing
scrapes, fewer live nodes than the replicas asked for, paused processes and
busy connections against each pod's configured pool size. Separate warnings
fire when the failed or late job count stays above zero for ten minutes.
Each uses the maximum across pods because they report the same queue.
A scrape never
waits for a database connection: with the pool full it still reports the
pool, and `papillon_cluster_metrics_available` is 0. The rules need
`serviceMonitor.enabled`.

Papillon counts requests without status codes and terminates no ingress TLS.
For an existing ingress-nginx installation set `prometheusRule.ingressNginx`
only after checking that Prometheus sees controller request counts by host
and status and certificate expiry by host. Use a dedicated hostname. Missing
edge series give no 5xx, 503 or two-week expiry warning.

Enable `grafanaDashboard.enabled` once per Grafana instance (fixed dashboard
UID). Point the sidecar at this namespace and match its selector with
`grafanaDashboard.labels` (default `grafana_dashboard: "1"`). Select the
Prometheus data source and a distinct scrape job per environment.

## Scheduled backup and one-shot restore

Provision a private, encrypted PVC in the release namespace. The dump is
staged on the PVC itself (`.tmp`), so size it for the database twice. A run
longer than `backup.deadlineSeconds` (default 3600) is stopped and fails,
so a hung dump can't block later runs; alert on Job failures and on the
CronJob's last successful time (kube-state-metrics). Nothing prunes
archives on the PVC: the uploader below must, or it fills up. Set
`backup.enabled=true`, `backup.existingClaim=archives` and optionally
`backup.schedule` (default 02:15 in the controller's time zone). Use a release
name up to 45 characters. Allow UID 10001 to write and reserve temporary
disk for a database dump. Check the image has tar and matching PostgreSQL
clients. The Job uses the chart's database settings and engine resources.
With a file-based DB password, review all extra mounts inherited by the Job.
Check mesh injection allows batch pods to exit.

Watch Job failures and free space. History limits prune Jobs only. Have a
separate uploader copy completed `*.tar` files to encrypted, versioned object
storage with independent credentials and retention. Verify checksums and a
restore before pruning local copies. Ignore `.partial` files. Save Secrets,
site values and external document storage separately.

For recovery block traffic and outbound delivery, pause reconciliation,
suspend the CronJob (`backup.suspend=true`), disable the HPA and set both
replica counts to zero. Wait for all pods and active Jobs to finish and
heartbeats to expire (30 seconds). Confirm the target writer and recovery
point, and that `kubectl config current-context` is the cluster you mean:
nothing else ties the restore to an environment. Stage the trusted archive on the PVC. For release `papillon`:

```sh
kubectl -n "$ns" get cronjob papillon-backup -o json |
  jq -e --arg archive "${archive:?set the archive basename}" -f deploy/helm/restore.jq >restore.json
# Inspect the Job, database and archive before replacing data.
kubectl -n "$ns" create -f restore.json
kubectl -n "$ns" wait --for=condition=complete job/papillon-restore --timeout=30m
kubectl -n "$ns" logs job/papillon-restore
```

On failure keep writers stopped and inspect the logs. On success restore
matching secrets and documents, redeploy and verify as above. Resume
schedules and reconciliation. Delete the completed Job before reusing its name.
Rehearse with `CLUSTER=papillon-restore tests/kubernetes-envs.sh restore`
(jq and a default StorageClass required). It deletes the disposable production
promotion key after backup and uses it again after recovery.

## Test a chart upgrade

Run `CLUSTER=papillon-upgrade tests/kubernetes-envs.sh upgrade` on a
disposable kind cluster. It installs production from a detached worktree
of `main^` (override with `CHART_BASE`, e.g. `origin/main^` in CI), including
that revision's production values. The two images still use the same source.
After promotions, authenticated requests run continuously through the Service
during the upgrade to the checkout. Any timeout, wrong body or non-200 fails
the test. The script removes the worktree on exit.

Run `helm test papillon -n "$ns"` after installation or upgrade. The hook
runs `papillon health --url` against the Service, which checks
`/health/ready`. It requires DNS and Service access. The web policy admits
same-namespace pods labelled `papillon-ready=<release>` on port 8080.
This rule stays active between tests. Without a mesh it grants network
access to every web path, including /metrics. NetworkPolicy cannot match
HTTP paths. Restrict pod creation and labelling to trusted operators in
this namespace.
Istio limits the hook identity to GET on the readiness path. With `istio.enabled`,
keep namespace injection enabled. The hook requests a classic proxy and waits
for it to start so the request uses STRICT mTLS as the ready service account.
After either probe result the hook posts to the local Istio agent at
`127.0.0.1:15020/quitquitquit` so the Pod can exit. A failed probe or shutdown
fails the test. Custom images need Bash with TCP redirection for this hook.
