# To do

Things we understand but haven't built. Anything on this list that a package uses is reported by `papillon check`, refused, or stopped with a message. Nothing is silently ignored, except where marked **quiet**.

Order within a section is roughly by value.

## First

- [ ] Verify account and session policies, audit retention and `security check` against deployment-specific DoD IL2/4/5 and FedRAMP Moderate parameters. Add externally signed audit checkpoints and independent evidence of SIEM delivery.

- [ ] **Try an export in a real Appian environment**, and correct whatever it rejects
- [ ] Compare expression results with a real environment, starting with the assumptions in COMPATIBILITY.md
- [ ] Imported row rules beyond group or User-field membership and simple literal comparisons. Unrecognized policies stay admin-only

## Operations

- [ ] Extend import checks to custom type namespaces beyond the standard Appian prefix and fixed links in email templates. Review shared-table candidates against keys, column types and security before offering a mapping. See [imported forms and processes](COMPATIBILITY.md#imported-forms-and-processes).
- [ ] Compare single-output decisions, removed interface inputs and user picker visibility with a live environment. Measure dynamic action label costs on large grids. Robot execution still requires a substitute.
- [ ] Structural edits to imported definitions (replacing a field, restructuring a decision, changing the number of gateway rules) can regenerate parts of the XML. Keep the original parts, as small edits do. Let Workbench take a packaged subgroup out of a group again.
- [ ] Check chart colors (RAINFOREST), ring width and percentage rounding against a live environment. Event history is limited to 100 events per source and has no replies or subscriptions.
- [ ] Page or aggregate reports over data store entities above 25,000 rows, and measure imported applications with many users at once.


- [ ] Check Web API rate-limit settings against real exports. Papillon stores shared and per-user overrides in `papillonRequestsPerMinute` and `papillonCallerRequestsPerMinute`. Measure contention on a busy API shared across nodes.

- [ ] Compare My Tasks hidden fields, status codes and Process Report constant XML with a real Appian export. Calibrate Checkup thresholds on production-sized data and check nested query timings against server traces.

- [ ] Import the [assessment evidence](OPERATIONS.md#assessment-evidence) into STIG Viewer 3 and an OSCAL SSP tool. Check deployed image digests and OS package coverage against the source SBOM.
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

## Authorization

- [ ] **Have an assessor read [AUTHORIZATION.md](AUTHORIZATION.md)** and the control statements, and correct what a real package review finds
- [ ] Assess against the Application Security and Development STIG in full, not only the starter checklist, and record each finding as fixed or planned
- [ ] Hash or sign `audit.csv` across nodes, not only the database's audit table, and forward it from Helm deployments too
- [ ] Mutual TLS client certificates (CAC) presented to Papillon itself, for systems whose IdP can't do it
- [ ] Field-level security for record types backed by an expression rule, and in packages exported to Appian
- [ ] SAML single logout and IdP-started sign-in
- [ ] Signed release artifacts (cosign or Sigstore) and SLSA provenance
- [ ] Marking on portals and per-record markings in exports (CSV, Excel and PDF)
- [ ] Let sign-out, account deactivation and key revocation succeed when the audit record can't be written, and raise an alarm instead
- [ ] Shorten how long the audit chain's lock is held: today it lasts until the auditing transaction commits, so a slow step after an audited one holds up every sign-in
- [ ] Keep failed sign-in counts for the "failed attempts since" notice when someone then signs in with an API or Basic call, and stop writing an audit row for every Basic request
- [ ] Record what changed (role, activation, setting value) in the chained audit rows, and send account changes made by process steps there too
- [ ] An expiry date that administrators can change in the console and API, not only with `papillon user add --expires`
- [ ] SBOM scopes (runtime, build, dev) and the full dependency graph; licences for every crate in an offline build

## Data

- [ ] Map existing numeric document references during migration and handle upload folder permissions. Verify image links after data changes made outside Papillon.

- [ ] Support multiple captured events per record, threaded replies, notifications and paging beyond the first 100 event rows per source.
- [ ] Compare built-in Active Tasks visibility and columns with a live installation. Extend runtime type IDs to lists and complex values.
- [ ] Preserve unrecognized portal, data store and XSD settings during structural edits. Map remote AI skills and plug-in connectors to local implementations.

- [ ] Extend the [generated Update check](DATA.md#generate-forms-and-a-summary) across tasks and timers before Write Records. Today the lock lasts only through the submit transaction.
- [ ] Aggregate across separate collections when grouping by items from one of them. Grouping and measuring the same collection works.
- [ ] Excel imports with custom mappings and formats, plus merges preserving styles and formulas
- [ ] Offline review of legacy embedded values before upgrading. [Schema 6](ARCHITECTURE.md#records) reports conversion counts, but separators inside old text can look like extra fields or list items.
- [ ] Custom fields with indirect clock dependencies and SQL filtering, ordering and aggregation on fields calculated at read time
- [ ] Record sources using a service, batch synchronization or another system. Live expression rules can supply read-only pages
- [ ] Other databases as data sources (MySQL, Oracle, SQL Server)
- [ ] Function cursor results, INOUT cursors and parameter types beyond the [PostgreSQL subset](COMPATIBILITY.md#stored-procedures)

## Expressions

- [ ] Check the document, worksheet and regular expression plug-in signatures against installed plug-in versions. File text reads currently require UTF-8.


- [ ] Less common functions in other packages. Run `papillon check app.zip --json` and look under `gaps`. The bundled examples have no known function gaps
- [ ] Excel display formats, encrypted files and legacy .xls workbooks. The built-in readers currently accept .xlsx

## Processes

- [ ] Extend Observatory beyond 92 days and 5,000 matching runs while keeping report costs bounded. Show when the 500-visit timing history has rolled over. Preserve task assignment history across archiving and label steps by the model version used at execution. See [current report limits](OPERATIONS.md#process-insights).

- [ ] Compare timer start recurrence, process alert recipients and cleanup actions with real Appian packages. Papillon uses XML extensions and preserves unverified native cleanup codes. Add archive search and paging beyond the 300 most recently ended runs shown in Monitor. Extend monitoring repair to document and other specialized variable types.

- [ ] Set Group Attributes, Lock and Unlock Document, separate knowledge center policies, and Send E-Mail attachments and Reply-To
- [ ] Verify Start Process outputs and the new service identifiers against real exports. A child that waits needs a synchronous subprocess for final outputs.

- [ ] Extend activity chaining to dialogs and gateway paths. Check the 50-connection limit and interruption behavior against Appian.
- [ ] Verify absolute timer schedules, competing exceptions, subprocess mappings and sequential and parallel task expressions against exported models. `tp!instanceItem` is a Papillon extension.

- [ ] Full visual PDF rendering, markers inside Word text boxes, and verification of the new smart service IDs with an export. Plug-in steps can have a stand-in

## Interfaces

- [ ] Add search and paging to select new record-backed choices beyond 5,000 rows. The editor warns at the limit and saved selections are fetched separately. Verify the native record header color setting against an Appian export.

- [ ] Page through more than 5,000 related records in Data Preview. Extend the list designer to nested relationship paths and computed column lists.

- [ ] Connect the custom grid download API to a browser button and offer XLSX alongside CSV on record lists. Support manually paged data subsets and task grids.
- [ ] More rich text icons, full Office layout and spreadsheet previews, and video providers beyond direct HTTPS files, YouTube and Vimeo

- [ ] Verify translation set XML and stored references against a populated Appian export
- [ ] Offline use and native mobile apps

## Papillon Workbench (Designer)

- [ ] Extend [security change history](ARCHITECTURE.md#security-changes) to package imports. Let administrators compare old and new grants in Versions without copying filters or membership lists into audit logs. [Lead lab L4](COURSE-LABS.md#l4-review-access) checks Designer saves and the resulting access.

- [ ] Extend [Wheel Desk progress checks](COURSE-LABS.md) beyond Associate labs 1–10. Distinguish saved Senior and Lead work from exercises that need a person to verify the result.

- [ ] Carry saved rule test cases between environments with application packages. Today the [course labs](COURSE-LABS.md#senior-path) repeat the boundary checks on the target because cases stay in the source database.

- [ ] Check AI responses with a live provider under both sets of [product names](TERMS.md). The browser suite already checks each name on its page in both modes.

- [ ] Test the [builder tutorial](TUTORIAL.md), [Dispatch sites and Ledger Lane](EVALUATE.md), grid column picker, demo forms and public portals with screen readers and keyboard-only navigation in Firefox and Safari. The Chromium tests run axe-core on selected screens and fail on serious or critical violations.

- [ ] Detect slow expressions beyond queries in loops. Monitor already flags unused rule inputs and local variables
- [ ] Portals support multiple pages and URL inputs in Papillon’s format. Appian portal export compatibility remains unverified. Check embedded web images in Night Orchard and the responsive charts and record links in Tideworks against real exports. Compare Pressroom, Northline and the Common Ground portal and dashboard in a real environment, including billboard heading sizes, KPI icons, custom chart colors and CSS profile references.
- [ ] Verify CSS profile references in real Appian exports. Papillon supports named profiles with a subset of CSS properties

## AI

- [ ] Check [Artificer plans](AI.md#plan-an-application-with-the-artificer) and token-limit reporting on large revisions with live providers and representative documents. Verify photo interpretation and encoded size limits on live endpoints. Try trimmed summaries on production-sized designs and check the build review with keyboard and screen reader users. Chromium covers Word and PNG drafts, selective revision review, existing group assignments and record references with a local OpenAI-compatible fake. Extend existing-record references beyond Integer keys named `id` and support adding pages for existing targets. Extend the current approval gateways and single-record writes to field-based branches and multi-record processes.

- [ ] Check [Ledger Lane](EVALUATE.md) with real vision models and fictional invoices, including rotated photos, missing totals and unsupported PDF input. The browser tests use a fake service and manual entry.

- [ ] [AI Abilities](AI.md#plan): Appian's AI skill objects and the Execute Generative AI Skill smart service from packages, live checks of Vertex and Azure identities, streaming answers to the browser, more Workbench help, and asking about records in words

## Case management

- [ ] [Case management](CASES.md): attachments from visitors on the public request form

## Probably never

Imported Appian robotic process automation, process mining and AI skill objects are kept in packages but don't run. Papillon has its own [AI Abilities](AI.md).
