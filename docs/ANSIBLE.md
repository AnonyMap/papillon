# Deploy Papillon with Ansible

Use one private inventory, vault and database per environment. Start with
`deploy/ansible/inventories/{dev,test,prod}.yml`. Replace the example addresses
and URLs. Each alias describes a separate, dedicated Debian 13, RHEL 9 or Rocky 9 VM with systemd,
Python 3, sudo, SSH access and access to approved packages. Use a controller with
ansible-core compatible with target Python and collections community.postgresql, community.general and ansible.posix. The VM plays install a native binary
and [papillon.service](../deploy/papillon.service) with a systemd drop-in.

| Inventory | Balancers | Web | Engines | PostgreSQL 17 |
| --- | --- | --- | --- | --- |
| dev | 1 | 2 | 1 | Primary |
| test | 1 | 2 | 1 | Primary and streaming standby |
| prod | 2 with Keepalived | 2 | 2 | Primary and streaming standby |

## Dev, test, prod on VMs

Start with `inventories/dev.yml`, then repeat with `test.yml` and finally
`prod.yml`. Follow [First install](#first-install) to build the binary and
prepare each private inventory and vault. From `deploy/ansible` in Bash:

```bash
env=dev  # Change to test or prod and rebuild the play array each time.
play=(ansible-playbook -i "$HOME/papillon/$env.yml" --ask-vault-pass -e "@$HOME/papillon/$env.vault")
"${play[@]}" site.yml
"${play[@]}" backup.yml -e backup_id=initial
```

Check for zero failed or unreachable hosts and HTTP 200 from `/health/ready`
through the balancer before moving on. Use a fresh backup ID on repeats.
`tests/ansible.sh containers` rehearses test with a second engine. It checks
readiness during a same-schema upgrade. Rehearse production VIP takeover separately.

## Network and inventory

- Give each VM a stable private IPv4 address in `ansible_host`. For SSH via a different address set `papillon_address` on that host to its private service IP. Use simple alphanumeric aliases with hyphens or underscores. Keep one writer in `primary`. Only `web` nodes receive requests. Both web and engine nodes need PostgreSQL. Budget at least 18 connections per application node plus headroom for maintenance and replication.
- Set `papillon_url` to the public HTTPS origin. Terminate TLS at your edge, sanitize forwarding headers there and forward HTTP to port 8080 on the VIP or single balancer. Restrict web port 8080 to the proxies and internal monitoring. Keep engine HTTP private. The application trusts its proxy. HAProxy checks `/health/ready` and blocks `/metrics`.
- For two balancers reserve a free `haproxy_vip` with CIDR prefix, set `haproxy_interface` and choose a unique `haproxy_router_id` (1–255). Allow unicast VRRP (IP protocol 112) between peers. EL9 firewalld accepts the partner first and drops other IPv4 VRRP traffic in the selected zone. On Debian the play installs an IPv4 nftables table named papillon_vrrp, reapplied before Keepalived starts. Preserve it during firewall reloads and allow the peer through site rules too. VRRP is unauthenticated. Keepalived checks local HTTP readiness through HAProxy and uses nopreempt so recovery does not displace a healthy owner. Because the check goes through HAProxy, the VIP goes away when every web node is down, and returns with the first healthy one. Both hosts must support moving the IP on the same subnet. Where the cloud fabric disallows this, set `haproxy_vip: ''` before installation and use a provider load balancer in front of both proxies. Retire any previously configured Keepalived service manually before switching.
- Use a private, encrypted network for the self-hosted database. Allow TCP 5432 to both database hosts only from app and replica IPs. The role uses SCRAM and host-specific rules. Internal HTTP and local-cluster PostgreSQL traffic use plaintext transport. Use dedicated empty database hosts. The role suppresses Debian's automatic main cluster and runs `papillon-db.service` against `/var/lib/postgresql/papillon`.
- For a managed database set `papillon_managed_db: true` and `papillon_db_host` to the writer DNS name. Leave the example DB groups unused or omit them. Pre-create the database with the application user as owner. Defaults are `papillon_db_port: 5432`, `papillon_db_name: papillon`, `papillon_db_user: papillon`. The managed path verifies the hostname and CA. Install the CA bundle on each app host and set `papillon_db_ca` to its absolute path if the Debian trust bundle is insufficient. Use provider backup, recovery and failover.

## Enterprise Linux 9

- Use a controller compatible with the system Python and DNF bindings (for
  Python 3.9 use a compatible core such as 2.19 and matching collections).
  Provide sudo access, ACLs for become, an approved executable staging path
  for scripts on noexec systems and SSH algorithms allowed by site policy.
  Do not rely on root SSH, password login or internet repository access.
- Configure signed BaseOS, AppStream and PGDG 17 repositories or internal
  equivalents before provisioning. Resolve module filtering on the image.
  The play uses /usr/pgsql-17/bin and the PGDG postgres home. Build the
  application on EL9 for libc compatibility. Approve its digest in fapolicyd
  before starting or rolling out a replacement if required.
- Start with enforcing SELinux and firewalld configured for management access.
  Set `papillon_edge_cidr` to the private IPv4 network of the upstream proxy
  and `papillon_firewall_zone` to the service interface zone (default public).
  Added rules cover edge to proxy, proxy to web, VRRP peers, application to
  database and database peers. Remove stale grants when changing addresses.
- The proxy uses http_port_t and haproxy_connect_any. The native service uses
  standard system labels for its executable, configuration, unit and state.
  Check with `restorecon -nRv /usr/local/bin/papillon /etc/papillon /var/lib/papillon`
  and inspect AVCs with `ausearch -m AVC -ts recent`. Review local policy
  before granting any further access. Keep crypto policy and FIPS mode intact.
  Test sign-in, replication, backup and failover on the actual hardened image.
  This deployment has no STIG certification or validated FIPS claim.

## First install

Build on the target architecture with a compatible libc (for example in a Debian 13 build VM). From the repository root run these commands in Bash.

```bash
cargo build --locked --release --bin papillon
cd deploy/ansible
env=dev
inv="$HOME/papillon/$env.yml"
vault="$HOME/papillon/$env.vault"
install -d -m 700 "$HOME/papillon"
cp -n "inventories/$env.yml" "$inv"
# Edit the private inventory before continuing.
ansible-vault create "$vault"
```

Create these YAML keys in the encrypted editor. Generate a different value
for each with `openssl rand -hex 32` and quote it as a string.

| Vault key | Use |
| --- | --- |
| `vault_secret_key` | Shared credential encryption key. Escrow separately from backups and retain through upgrades and restores. |
| `vault_admin_password` | Initial password for admin. Changing it later in Vault does not reset the account. |
| `vault_db_password` | Application database password. Use the provider credential for a managed database. |
| `vault_replication_password` | Required for local replicas. Use hex or base64 without line breaks. |

Keep the vault password separate. Restrict root and service-account access on
the VMs. The role writes app secrets to mode 0400 files in `/etc/papillon`
and the replica password to the postgres account's mode 0600 `.pgpass`.

```bash
play=(ansible-playbook -i "$inv" --ask-vault-pass -e "@$vault")
ansible-inventory -i "$inv" --graph
"${play[@]}" site.yml --tags preflight
"${play[@]}" site.yml
```

Set SSH and sudo options for your environment. To deploy a release artifact
add `-e papillon_binary=/absolute/controller/path/to/papillon`. Check the public
`/health/ready` for HTTP 200, sign in and check all nodes in Admin. In staging,
stop Keepalived on the active balancer, confirm the VIP moves and requests
recover, then start it again. Check for duplicate VIP ownership before cutover.

## Rolling upgrade and capacity

Back up first. Verify schema compatibility with the running version in test.
Schedule downtime for incompatible migrations. The first new node can migrate
the database. Keep the prior binary and matching database backup together.

```bash
"${play[@]}" upgrade.yml -e papillon_binary=/srv/releases/new/papillon
```

Run one automation job per environment. Avoid HAProxy reloads during a roll.
For each web node every proxy checks for another healthy server, puts the
target in maintenance and waits up to 90 seconds for sessions and queues to
empty. The play installs changes, checks local readiness, then requires a
fresh HTTP 200 from each proxy's health check before admitting traffic.
These gates also apply to existing services on site.yml reruns. Before
changing a running engine, both plays require another ready engine. For
single-engine inventories add a peer first (target the new VM with
`--limit` after configuring database access), or schedule downtime and
stop the singleton manually before running the play. A failed step stops the roll.
Maintenance state is in memory and can differ across proxies after a failure.
Inspect `journalctl -u papillon`, local readiness and the proxy logs. Fix the
cause, rerun the upgrade with `--limit web1` (substitute the affected host),
then resume the full roll. After a schema change, rollback can require restore.

To add a web or engine VM, add the host to its group, use the currently
deployed artifact and run `site.yml` with the whole inventory. This refreshes
database access and proxy membership as well as installing the new node.
Use a maintenance window if changing other settings at the same time.
Confirm the new node is ready before removing capacity.

## Physical backup and recovery

Mount protected backup storage at `/var/lib/postgresql/backups` writable by
postgres. Schedule the backup play externally. Each run needs a new name.

```bash
id="$env-$(date -u +%Y%m%dT%H%M%SZ)"
"${play[@]}" backup.yml -e "backup_id=$id"
```

Wait for pg_verifybackup to pass. Keep the papillon_env marker beside
the data/ directory. Restore refuses missing or mismatched markers, including
legacy backups. Protect both against tampering. The marker prevents mistakes
and is outside the database manifest. Encrypt and copy the whole named directory
off the primary. Apply retention and rehearse restores. This captures the
whole cluster and WAL for that backup, without continuous point-in-time
recovery. Coordinate a matching bucket snapshot for [S3 documents](OPERATIONS.md#document-storage).

1. Isolate a fresh, compatible recovery network. Fence the old primary and stop writers before production cutover. Use a fresh primary VM and fresh replicas. Never attach existing replicas to a restored timeline.
2. Prepare PostgreSQL 17 tools and the postgres OS account on the recovery host (install postgresql-common first). Stage the named directory at the same backup path, owned by postgres with directory mode 0700. Leave `/var/lib/postgresql/papillon` absent. The restore play refuses an existing destination.
3. Point `inv` and the Bash `play` array at the recovery inventory. Use the original vault. Run `"${play[@]}" restore.yml -e "backup_id=$id"`. It verifies the manifest, copies the backup and starts the recovered writer. If interrupted, inspect the partial copy and retry on a fresh VM.
4. Run `site.yml` with the matching binary. Verify data, stored credentials, documents and replication before routing users or allowing external jobs.

## Database failover and rejoin

Run site.yml before the first drill to deploy both service addresses on every
node and reciprocal replication rules. These plays assume exactly one primary
(db1) and one standby (db2). Use the full inventory without limits.

1. Fence db1 externally, including automatic reboot and access from clients.
   Stop if unsure. Streaming is asynchronous. Assess possible lost writes and
   replication lag before accepting promotion. A standby behind the 1 GiB WAL
   retention floor may need reseeding.
2. With the original inventory run `"${play[@]}" failover.yml -e fenced_primary=db1`.
   The argument confirms fencing. The play also stops, disables and masks
   db1's database when db1 still answers, and refuses to promote while any app
   node or the standby can still reach db1's port 5432. Papillon lists both
   databases and uses the first that accepts writes, so a db1 back as a writer
   would split writes. It then waits for received WAL, promotes
   db2, checks writability and probes every app and proxy. In-flight requests
   can fail. Verify a write via the VIP. If probes fail, inspect db2 before
   retrying anything. Never bring db1 back as a writer.
3. Swap the primary and standby aliases **with their addresses** in inventory
   so backups target db2. Keep db1 isolated from clients, allow management
   access and outbound replication to db2 and keep its old service stopped.
   Run `"${play[@]}" rejoin.yml -e rejoin_host=db1`. Reserve room for two copies.
   The play refuses a target whose database is running, or whose
   `pg_controldata` shows another cluster or a timeline not older than the
   new primary's, so a swapped inventory can't point it at the live primary.
   It disables the old service, moves the old cluster to
   `/var/lib/postgresql/papillon.previous` and takes a fresh base backup.
   Keep fencing on failure and inspect any partial seed. After streaming is
   verified, lift isolation, reconcile divergent data and archive the previous
   directory off-host before another drill.

## Kubernetes and checks

Install Helm and kubernetes.core on the controller. Prepare the chart's
prerequisites, secrets and kubeconfig for the target context. From
`deploy/ansible` run the following after the chart is present.

```bash
ansible-playbook kubernetes.yml -e papillon_env=test -e papillon_context=cluster-test
```

This applies `deploy/helm/papillon` with `deploy/helm/environments/test.yaml`
in namespace `papillon-test`. Pass dev or prod for the other environments.

From the repository root run `tests/ansible.sh` for production lint and
syntax checks. Run `tests/ansible.sh containers` on Linux with Podman,
systemd support, containers.podman, OpenSSL and curl. It builds the binary,
boots seven disposable hosts, installs test, backs up, promotes and rejoins, then forces binary
replacement during continuous readiness requests. It also checks refusal to
withdraw the last healthy web node. This exercises a restart with the same
schema. Rehearse real version changes and VIP failover separately.

## Air-gapped deployment

Use a trusted clean release checkout on the staging host, with matching local
Podman image, native release binary, Helm chart (including vendored dependencies)
and installed, tested controller collections. Include kubernetes.core even for
VM bundles. The builder takes deployment files from the current commit. Review
chart contents and collection sources for private files before transferring.

```bash
PAPILLON_IMAGE=localhost/papillon PAPILLON_BINARY=target/release/papillon \
  PAPILLON_CHART=deploy/helm/papillon tools/offline_bundle.sh /tmp/release.tar.gz
```

Authenticate the printed SHA-256 digest separately. On the isolated controller,
verify the archive against it before extracting into an empty directory.
Provision Python, compatible ansible-core, SSH, sudo, systemd and OS packages
on the golden images first. The tarball carries application artifacts and
collections. It does not include a distribution mirror or controller runtime.

| Hosts | Preinstall |
| --- | --- |
| App | ca-certificates, xmlsec1 and its OpenSSL backend |
| Proxy | haproxy and, for a VIP, keepalived and curl plus nftables on Debian |
| Debian DB | postgresql-common with create_main_cluster disabled before postgresql-17, python3-psycopg, acl |
| EL9 DB | postgresql17-server, postgresql17, python3-psycopg2, acl |
| All EL9 | firewalld, python3-firewall, policycoreutils-python-utils, python3-libselinux, python3-libsemanage |

```bash
# The digest printed when the bundle was made, received through a separate, trusted channel
echo "<sha256>  /media/release.tar.gz" | sha256sum -c -
dir=$(mktemp -d) && tar -xzf /media/release.tar.gz -C "$dir" --no-same-owner
cd "$dir/papillon-offline"
sha256sum -c --strict SHA256SUMS
# Refuse files that SHA256SUMS doesn't list: they would be used too, such as an ansible.cfg
[ "$(find . -type f ! -path ./SHA256SUMS | wc -l)" = "$(wc -l < SHA256SUMS)" ]
export ANSIBLE_COLLECTIONS_PATH="$PWD/collections"
export ANSIBLE_COLLECTIONS_SCAN_SYS_PATH=false
cd deploy/ansible
# Use the private inventory and vault from First install.
"${play[@]}" site.yml -e papillon_offline=true
```

Set `papillon_offline: true` in inventory for all subsequent plays, including
upgrade, rejoin and restore. This skips apt and DNF entirely and selects the
extracted binary unless papillon_binary overrides it. Run plays from the
extracted tree. Missing dependencies must be fixed on the base image.
For container deployments use `podman load -i image.tar` at the extracted
root, distribute the image internally and use the packaged chart under
`chart/` directly with Helm and site-specific values.

## UBI 9 container

Run `tests/ubi.sh` from the repository root with Podman to build
`localhost/papillon-ubi` and smoke-test configuration with a read-only root,
no capabilities and no network. Use this tag for PAPILLON_IMAGE when staging
the offline bundle. The build uses UBI 9 Rust packages and checksum-pinned
PGDG 17 client RPMs for x86_64 and aarch64. Review and refresh both checksums
per architecture when upgrading those tools.

Run with `--read-only`, writable storage for UID and GID 10001 at
`/var/lib/papillon` and temporary space at `/tmp`. Supply the usual database
and secret settings. Use Docker image format with Podman for HEALTHCHECK.
This image still needs site review, scanning and approval before deployment
in a restricted environment. It has no Iron Bank accreditation.

## Hardened EL9 hosts

Set `papillon_stig: true` in all.vars for site and upgrade runs (default
false). This targets pre-hardened hosts. It does not certify compliance or
change global policy. Before deployment:

* Install EL9 in FIPS mode, keep the system SSH crypto policy and use a
  compatible key such as RSA 3072 with RSA-SHA2 signatures. Test Ansible
  SSH and sudo first. The roles require kernel FIPS, FIPS crypto policy
  and `noexec` on the filesystem containing /tmp. Set login umask 077.
  Use pipelining with the packaged Python interpreter and site-approved
  Ansible staging directories. Papillon uses UMask=0077 and PrivateTmp.
  SAML runs packaged xmlsec1 with temporary XML and key data. No script
  or binary needs to execute from /tmp.
* Enable auditd and fapolicyd on app nodes. Keep the file trust backend
  enabled. Verify the release on the controller before deploying. Each
  install refreshes the size and SHA-256 trust entry before restart.
  Audit watches record writes and attribute changes under /etc/papillon
  (including secrets), the service and overrides, and the binary.
  Check with `auditctl -l` and `ausearch -k papillon_config`. With immutable
  rules schedule a maintenance window for first install. Reboot after
  staging the rules and rerun site before returning nodes to traffic.
* Stage a root-only combined chain and private key at
  /etc/haproxy/papillon.pem on each proxy. Configure the trusted edge
  to verify this certificate over HTTPS on 443 instead of HTTP on 8080.
  HAProxy uses the EL OpenSSL system cipher profile and TLS 1.2 or newer.
  Only loopback retains HTTP for probes. Remove obsolete edge firewall
  grants on migration. Keep the private backend network isolated.
* Local PostgreSQL uses SCRAM-SHA-256 for host and replication logins
  and the role explicitly selects SCRAM when provisioning passwords.
  Require SCRAM separately on managed databases. SCRAM does not encrypt
  database traffic. Verify the Papillon build and its crypto modules
  separately from the host policy.

Disabling the switch stops managing audit and trust entries. Retire these
through site change control and coordinate the edge port change.

## Other settings

Put any other Papillon setting in `papillon_settings`, keyed by its name, and secret ones in `papillon_secrets`, with values from the vault. Secrets are written to mode 0400 files under `/etc/papillon` and passed as `*_FILE` variables, so they never appear in the unit file:

```yaml
papillon_settings:
  ai.provider: bedrock
  ai.region: us-gov-west-1
  ai.model: "{{ papillon_ai_model }}"
  login.notice: |
    You are accessing a U.S. Government information system...
papillon_secrets:
  ai.api-key: "{{ vault_ai_api_key }}"
```

`papillon settings` on a node lists every setting and where it came from.

## SIEM forwarding

Add to inventory all.vars and run site or upgrade:

```yaml
papillon_siem_enabled: true
papillon_siem_host: logs.example.org
papillon_siem_port: 6514
papillon_siem_ca: /secure/collector-ca.pem
```

Use a controller CA bundle and a collector certificate matching that DNS
name. Accept RFC 5424 with octet framing over server-authenticated TLS.
Preinstall rsyslog and rsyslog-gnutls offline. Permit outbound TCP and
authorize the selected port in site SELinux policy. On EL9 the role labels
`/var/lib/papillon-siem` as `syslogd_var_lib_t` and `/var/lib/papillon/logs`
as `var_log_t`, including existing files. It checks that the unit is active
after startup. Keep log.stdout enabled. The dedicated papillon-siem unit reads
audit.csv as the service user (including the current file on first use)
and has supplementary journal access. It forwards only papillon.service
journal events from first start onward and tags CSV lines papillon-audit.
It leaves the system rsyslog configuration alone.

Verify a sign-in and a service log line at the collector. Check
`journalctl -u papillon-siem` for TLS or permission errors. Test a wrong
certificate and recovery before rollout. Monitor /var/lib/papillon-siem
for backlog. The 256 MiB disk-assisted queue retries indefinitely but
overflow, crashes and rotation during outages can lose or repeat events.
Unset leaves the unit unmanaged. Explicit false stops and disables it,
retaining state. Drain the queue before changing collectors.

## Promote an application

Run promote.yml on a trusted controller with the matching papillon CLI on
PATH (or set papillon_cli to its absolute path). Use a separate encrypted
vault for each route with only the two needed entries. Example structure
for test to production:

```yaml
vault_promotion:
  test: {url: https://test.example.org, key: SOURCE_KEY}
  prod: {url: https://prod.example.org, key: TARGET_KEY}
```

Use origins without trailing slashes, unique environment credentials and
a pre-existing private log directory. Protect the mapping and verify the
target URL against inventory before approval. The vault mapping defines
the environment, independent of VM inventory. Set PAPILLON_HTTPS_CA_FILE
for private roots. From deploy/ansible:

```sh
ansible-playbook -i localhost, promote.yml --ask-vault-pass -e @promotion.vault.yml \
  -e application_uuid=00000000-0000-0000-0000-000000000001 \
  -e promotion_log_dir=/secure/comparisons -e promote_to=prod -e confirm_prod=prod
```

For dev to test use dev and test entries and only `-e promote_to=test`
for the destination. Keep confirm_prod out of persistent variables.
The play exports once, records compare output (including stderr) in a
unique 0600 file, stops on comparison errors or diagnostics, inspects and
imports that same ZIP, then removes the temporary directory. On failure the play
shows the failed step and CLI stderr. It redacts both API keys from
the diagnostic and the comparison log. Both can contain sensitive object
names. Check deployment history before retrying
an interrupted import. Serialize jobs for a destination.

## VM monitoring

Run from deploy/ansible with your private inventory. The controller
writes a standalone snippet, replacing the named output file.

```sh
ansible-playbook -i inventories/prod.yml monitoring.yml -e prometheus_output="$PWD/scrape.yml"
promtool check config scrape.yml
```

Merge the entries under scrape_configs into Prometheus, validate the
combined configuration and reload it. Regenerate after inventory changes.
Each distinct web or engine node serves /metrics on private TCP 8080.
Allow only trusted collectors through site firewalls alongside existing
service peers. This port also serves application traffic. Use an isolated
management network. Never scrape the VIP or expose metrics at the edge.

For HAProxy stats set `papillon_prometheus_source: 10.42.3.50` in all.vars
to the collector's actual source IPv4. Use HAProxy with PROMEX support
(check `haproxy -vv`). On EL9 the play opens firewalld to that IP alone:
TCP 8080 on application nodes and 8405 on balancers. On Debian permit the
same in site rules. On EL9 the role labels TCP 8405 as `http_port_t`
when the listener is enabled. Run site.yml,
then regenerate the snippet. Each balancer serves only /metrics on its
private address at that port, restricted by source. Omit the variable to
disable this listener and job. The administrative socket remains local.

Check the Targets page for four application and two proxy targets in
production with stats enabled. Alert on up == 0 and backend server
availability. Sum rates of papillon_requests_total across nodes. Use max
by environment and state for papillon_jobs because each node reports
the same cluster totals.
