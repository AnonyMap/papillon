# Quick start for cloud engineers

One page to get Papillon running with high availability across dev, test and
production. Each step links to the full guide. Read
[Before real use](OPERATIONS.md#before-real-use) first.

## What you are running

- **One binary, two roles.** *Web* nodes serve users. *Engine* nodes run
  background work (timers, process steps, integrations). Nodes keep no
  state of their own: sessions and process state live
  in PostgreSQL, so no session affinity is needed.
- **PostgreSQL 17** is the only stateful part. Make it highly available (a
  managed writer, CloudNativePG, or the Ansible primary and standby).
- **Per environment:** one database, one encryption key (`secret-key`), one DNS
  name. Never share them between dev, test and prod.
- **Health:** `/health/ready` for load balancers and probes. Keep `/metrics`
  (Prometheus) internal: the chart's ingress publishes only `/suite`, and the
  bundled HAProxy blocks `/metrics`.

## Pick a path

| | Kubernetes | VMs with Ansible |
|---|---|---|
| Use when | You run EKS, AKS, OpenShift, RKE2, Platform One | You run VMs: Debian 13, RHEL 9 or Rocky 9 |
| Ships in | [deploy/helm/papillon](../deploy/helm/papillon) and [environments](../deploy/helm/environments) | [deploy/ansible](../deploy/ansible) and its [inventories](../deploy/ansible/inventories) |
| Load balancing | Your ingress or Istio gateway | HAProxy pair with a Keepalived floating address, or your cloud load balancer |
| Database | Managed, or [CloudNativePG](../deploy/cnpg) | Managed, or PostgreSQL primary and streaming standby |
| Full guide | [KUBERNETES.md](KUBERNETES.md) | [ANSIBLE.md](ANSIBLE.md) |

Environment sizes:

| | Kubernetes web / engine | VM balancers / web / engines / database |
|---|---|---|
| dev | 1 / 1 | 1 / 2 / 1 / primary |
| test | 2 / 2 | 1 / 2 / 1 / primary and standby |
| prod | 3–8 (autoscaled) / 2 | 2 / 2 / 2 / primary and standby |

## Kubernetes in five steps

1. **Image.** Build with [deploy/Containerfile](../deploy/Containerfile)
   ([Containerfile.ubi](../deploy/Containerfile.ubi) for a Red Hat UBI base,
   [Containerfile.fips](../deploy/Containerfile.fips) for a FIPS-mode crypto
   library). Push it and record the digest. Prod requires a digest, and the
   same digest moves through every environment.
2. **Namespace and database.** One namespace per environment, with the
   restricted Pod Security level. Point the chart at a managed writer, or
   create one with [deploy/cnpg](../deploy/cnpg)
   ([details](KUBERNETES.md#cloudnativepg-in-the-application-namespace)).
3. **Secret `papillon`** with `db-password`, `secret-key`
   (`openssl rand -base64 32`, back it up separately) and `admin-password`.
   Sync it from Vault or External Secrets
   ([details](KUBERNETES.md#secrets-and-trust)).
4. **Install**, layering the environment file and your site file:

   ```sh
   helm upgrade --install papillon deploy/helm/papillon -n papillon-prod \
     -f deploy/helm/environments/prod.yaml -f prod-site.yaml \
     --set-string image.digest="$IMAGE_DIGEST" --wait --timeout 10m
   ```

   See [Site values and install](KUBERNETES.md#site-values-and-install) for
   what `prod-site.yaml` holds.
5. **Check:** every pod is ready, and `https://<host>/suite/` answers.

Then:
- **Day-2 operations:** the [runbook](KUBERNETES.md#day-2-runbook).
- **Backups:** [scheduled backup and restore](KUBERNETES.md#scheduled-backup-and-one-shot-restore).
- **Alerts and dashboard:** [alerts](KUBERNETES.md#alerts-and-dashboard).
- **GitOps:** Argo CD and Flux in [deploy/gitops](../deploy/gitops)
  ([details](KUBERNETES.md#gitops-image-promotion)). Dev follows `main`, and
  test and prod follow `release/test` and `release/prod`.
- **Platform One:** Istio and Big Bang in
  [Platform One and Big Bang](KUBERNETES.md#platform-one-and-big-bang).

## VMs in five steps

From `deploy/ansible`, on a controller with ansible-core and the
community.postgresql, community.general and ansible.posix collections:

1. **Binary.** `cargo build --locked --release --bin papillon` on the target
   OS (EL9 for RHEL), or bring a release artifact.
2. **Inventory and vault.** Copy `inventories/<env>.yml` somewhere private,
   set addresses, `papillon_url` and, for two balancers, `haproxy_vip`. Put
   `vault_secret_key`, `vault_admin_password`, `vault_db_password` and
   `vault_replication_password` in an Ansible vault
   ([details](ANSIBLE.md#first-install)).
3. **Install:**

   ```bash
   play=(ansible-playbook -i "$HOME/papillon/$env.yml" --ask-vault-pass -e "@$HOME/papillon/$env.vault")
   "${play[@]}" site.yml --tags preflight
   "${play[@]}" site.yml
   "${play[@]}" backup.yml -e backup_id=initial
   ```

4. **Check** that `/health/ready` returns 200 through the balancer, then sign
   in and check all nodes in Admin.
5. **Repeat** for test, then prod.

Then:

| Task | Playbook |
|---|---|
| Upgrade, rolling and under traffic | `upgrade.yml -e papillon_binary=...` |
| Back up and restore | `backup.yml`, `restore.yml` |
| Database failover, fenced | `failover.yml -e fenced_primary=db1` |
| Return the old primary as a standby | `rejoin.yml -e rejoin_host=db1` |
| Promote an application between environments | `promote.yml` |
| Prometheus scrape targets | `monitoring.yml` |
| Deploy the Helm chart from Ansible | `kubernetes.yml` |

On RHEL 9, also read [Enterprise Linux 9](ANSIBLE.md#enterprise-linux-9)
(SELinux, firewalld, PGDG repositories). For other environments see:
- [Hardened EL9 hosts](ANSIBLE.md#hardened-el9-hosts) (STIG)
- [SIEM forwarding](ANSIBLE.md#siem-forwarding)
- [Air-gapped deployment](ANSIBLE.md#air-gapped-deployment)

## Identity (DAF and DoD ICAM)

Papillon signs people in through the enterprise identity provider with
OpenID Connect or SAML, receives accounts from the governance tool over SCIM,
and can require CAC sign-in and show the DoD notice and consent banner. With
Helm, layer [daf-icam.yaml](../deploy/helm/examples/daf-icam.yaml) after the
environment values. With Ansible, put the same settings in
`papillon_settings`. Steps and settings are in [ICAM.md](ICAM.md).

## AI services

AI Abilities call Amazon Bedrock (GovCloud included), Azure OpenAI, Google Vertex AI, the Anthropic
API, or a model you host behind an OpenAI-compatible API, and are off until an
administrator sets `ai.provider`. On EKS, give the pods an IAM role with Pod
Identity or IRSA (`serviceAccount` in the chart); on AKS, a workload identity
(`serviceAccount` and `podLabels`); on VMs, the instance's role or managed
identity. On GKE use Workload Identity or on Compute Engine attach a service account.
Set `ai.provider=vertex`, `ai.project`, `ai.region` and the Anthropic `ai.model` ID.
These identities need no stored key. If a key is necessary, mount the service account
JSON read-only and set `GOOGLE_APPLICATION_CREDENTIALS` to its path. Settings,
what is sent and what is kept are in [AI.md](AI.md).

## Rehearse it first

All of this runs on one workstation, with no cloud account:

| Command | What it proves |
|---|---|
| `tests/helm.sh` | The chart renders and validates for every environment |
| `tests/kubernetes-envs.sh` | On kind: dev → test → prod promotion, upgrade under traffic, pod loss |
| `tests/kubernetes-envs.sh cnpg` | Production database primary deleted under traffic, no failed requests |
| `tests/kubernetes-envs.sh restore` | Backup and restore into a new database |
| `CHART_BASE=<commit> tests/kubernetes-envs.sh upgrade` | Upgrade from an older chart under traffic |
| `tests/ansible.sh containers` | Debian VMs as containers: install, failover, rejoin, rolling upgrade |
| `EL=rocky tests/ansible.sh containers` | The same on Rocky Linux 9, standing in for RHEL 9 |
| `tests/failover.sh` | Papillon keeps writing, without a restart, when its database standby is promoted under traffic |
| `tests/crash.sh` | People keep working, and no request is lost or done twice, while one of two nodes is killed again and again. `DATABASE=1 tests/crash.sh` kills the database instead |
| `tests/upgrade.sh` | People keep working while the nodes of an older version are replaced by this one, one at a time |

## Not yet verified

These haven't been tried on real infrastructure:
- Red Hat's own UBI images (the tests use Rocky Linux 9 instead)
- The FIPS build
- SELinux and firewalld on a real RHEL 9 host
- Istio, Kyverno, Argo CD and Flux on a real cluster
- Keepalived failover on real networks
- SAML and CAC sign-in against a DoD identity provider

See [TODO](TODO.md).
