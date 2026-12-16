# To do

Things we understand but haven't built. Anything on this list that a package uses is reported by `papillon check`, refused, or stopped with a message. Nothing is silently ignored, except where marked **quiet**.

Order within a section is roughly by value.

## First

- [ ] **Try an export in a real Appian environment**, and correct whatever it rejects
- [ ] Compare expression results with a real environment, starting with the assumptions in COMPATIBILITY.md
- [ ] Imported row rules beyond group or User-field membership and simple literal comparisons. Unrecognized policies stay admin-only

## Operations

- [ ] Exercise the [Ansible production inventory](ANSIBLE.md) on separate VMs under traffic, including peer-only VRRP, VIP takeover, last-engine refusal, site reruns, cross-environment restore refusal, database promotion and recovery from off-host backup.
- [ ] Verify [hardened EL9 and VM operations](ANSIBLE.md) on enforcing FIPS hosts, including immutable audit rules, binary replacement, SIEM queue writes and CSV reads across rotation and TLS collector recovery, a real two-environment promotion and collector-only Prometheus scrapes (including HAProxy binding TCP 8405).
- [ ] Validate [offline installs](ANSIBLE.md#air-gapped-deployment) on disconnected Debian, RHEL 9 and Rocky 9 hosts, including enforcing SELinux, firewalld, site STIG and FIPS policies, promotion and rejoin.
- [ ] Exercise the [optional FIPS TLS build](ICAM.md#not-supported-yet) against all outbound services on target platforms and verify module applicability.
- [ ] Verify signed Redirect requests and encrypted assertions against a DoD IdP. [SAML](SSO.md#saml-20) still needs IdP-started sign-in with notice and logout.
- [ ] Run `tests/ubi.sh` with Red Hat's own UBI images (it passes with `EL_BASE=rocky`) on x86_64 and aarch64 and rehearse SAML and PostgreSQL 17 backup and restore with a read-only root.
- [ ] Plan replacements for the unmaintained `chrono` and `chrono-tz` crates reported by [RustSec](https://rustsec.org/). Check date arithmetic and daylight saving transitions.
- [ ] Plug-ins and admin console settings in deployments
- [ ] Validate the [Helm deployment](KUBERNETES.md) on a production cluster with ICAM key rotation, HPA handoff, real ingress, zone loss and managed PostgreSQL failover
- [ ] Rehearse [chart upgrades and recovery](KUBERNETES.md#day-2-runbook) with enforced network policies, production PVCs and off-site archives. Verify failed and late job alerts after ten minutes, Grafana discovery and readiness hook shutdown under STRICT mTLS with classic Istio injection.
- [ ] Exercise CloudNativePG recovery from backup across independent storage zones. Primary loss under traffic is rehearsed on kind by `tests/kubernetes-envs.sh cnpg`.
- [ ] Validate Istio routing, identity restrictions and Kyverno admission on a Big Bang installation.
- [ ] Exercise GitOps promotion and rollback under Argo CD and Flux against live clusters.

## Data

- [ ] Excel imports with custom mappings and formats, plus merges preserving styles and formulas
- [ ] Offline review of legacy embedded values before upgrading. [Schema 6](ARCHITECTURE.md#records) reports conversion counts, but separators inside old text can look like extra fields or list items.
- [ ] Custom fields with indirect clock dependencies and SQL filtering, ordering and aggregation on fields calculated at read time
- [ ] Record sources using a service, batch synchronization or another system. Live expression rules can supply read-only pages
- [ ] Other databases as data sources (MySQL, Oracle, SQL Server)
- [ ] Top-level list columns and dotted aggregation fields in `a!queryEntity`. Embedded lists support filtering, sorting and selection.
- [ ] Overloaded procedures, cursor results and additional parameter types beyond the [PostgreSQL subset](COMPATIBILITY.md#stored-procedures)

## Expressions

- [ ] Send multipart integration bodies built with `a!httpFormPart`.

- [ ] Less common functions in other packages. Run `papillon check app.zip --json` and look under `gaps`. The bundled examples have no known function gaps
- [ ] Excel display formats, encrypted files and legacy .xls workbooks. The built-in readers currently accept .xlsx

## Processes

- [ ] Distinguish reminders before a deadline from overdue tasks in escalation email subjects. Common Ground sends a reminder after 36 hours, twelve hours before its deadline.
- [ ] Full visual PDF rendering, markers inside Word text boxes, and verification of the new smart service IDs with an export. Plug-in steps can have a stand-in

## Interfaces

- [ ] More rich text icons, full Office layout and spreadsheet previews, and video providers beyond direct HTTPS files, YouTube and Vimeo

- [ ] Verify translation set XML and stored references against a populated Appian export
- [ ] Offline use and native mobile apps

## Designer

- [ ] Detect slow expressions beyond queries in loops. Monitor already flags unused rule inputs and local variables
- [ ] Verify AppMarket argument conventions and smart service IDs against exported applications. Extend component support to version selection, localization, additional packaged assets and more SDK calls.
- [ ] Portals support multiple pages and URL inputs in Papillon’s format. Appian portal export compatibility remains unverified. Compare the Common Ground portal and dashboard in a real environment, including billboard heading sizes, KPI icons, custom chart colors and CSS profile references.
- [ ] Verify CSS profile references in real Appian exports. Papillon supports named profiles with a subset of CSS properties

## AI

- [ ] [AI skills](AI.md): PDFs for OpenAI-compatible services, streaming answers, Bedrock with instance roles or workload identity, and Appian's AI skill objects from packages

## Case management

- [ ] [Case management](CASES.md): attachments from visitors on the public request form

## Probably never

Robotic process automation, process mining and AI skills are separate products in their own right. Their objects are kept in packages but don't run.
