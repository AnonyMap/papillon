# Operations

For dev, test and production VM inventories, rolling upgrades, database recovery and the Helm playbook, see [Deploy Papillon with Ansible](ANSIBLE.md).

## Assessment evidence

From the release checkout, run `tools/evidence.sh` with Python 3.11+, PyYAML, Git, Cargo and sha256sum. Prepare the Cargo cache beforehand with `cargo fetch --locked` on a connected builder. Set `PAPILLON_HOME` for the installation and `PAPILLON_BINARY` to select an executable (default `target/release/papillon`, then `papillon` on PATH). To include an existing full suite log, set `TEST_LOG` to its path.

The command prints a private folder under `target/evidence/<UTC date>` (a suffix keeps repeat runs separate). It collects the commit and working tree status, binary hash, offline Rust test results, CycloneDX inventory and license counts, OSCAL component, control table and ASD starter. It runs `cargo audit --no-fetch` with the local advisory database and `papillon security check --json` when available. Check database freshness, `status.txt` and missing licenses before sharing. Failed checks return nonzero and retain their reports. Inspect logs for sensitive data. Inside the folder, run `sha256sum -c SHA256SUMS`.

Run `tools/oscal.py > papillon-component.json` to regenerate `docs/compliance/controls.md` separately. The inventory covers the lockfile, Pages PGlite archive and default base image references. Record actual deployed image digests and OS packages separately. Reassess the ASD subset against the full benchmark on each target.

## HTTP request limits

Set `upload.max-mb` to 1–1023 MiB (default 75). The server reserves another MiB for request framing, keeping the body limit at or below 1 GiB.

Multipart requests accept up to 128 fields, including files. All field contents together must fit `upload.max-mb`; multipart framing can use the extra MiB. Exceeding either limit returns HTTP 413.

## Query and export limits

The server estimates memory for each `a!queryEntity` result using the raw database rows plus 130 bytes per field, before applying an entity selection. Each page or set of groups has its own limit of 1,024 KiB by default. If a query exceeds it, reduce the batch size, filter the rows or aggregate them. Administrators can raise `query.max-kb` in **Admin → Settings**. Allow for several queries holding results in memory at once. Record type queries have separate limits.

Record lists export to CSV up to `export.max-rows` rows (default 100000); a longer list must be filtered first.

## Package import limits

Each server process accepts two simultaneous background imports or inspections combined. Further submissions return HTTP 429; retry after a job finishes. This limit does not cover exports or local CLI jobs.

ZIP imports allow 50,000 entries and 2 GiB unpacked. Each object XML or XSD file is limited to 16 MiB, other files to 256 MiB.

Use relative ZIP file names without drive letters, `..` segments or control characters. ZIP backslashes count as separators. Import ignores `.` and repeated separators, so `./content//x.xml` becomes `content/x.xml`. Keep names distinct after normalization and removal of enclosing folders.

Object XML allows up to 128 nested elements, counting the root, and 250,000 nodes per document (including text and the document node). For malformed XML, the error gives the line and column.

## What runs where

```
people, pipelines -> TLS proxy / load balancer -> node, node, node -> PostgreSQL
```

A node is one `papillon` process. All state is in PostgreSQL, so any node can serve any request, no sticky sessions are needed, and a node can be lost at any time. Each node has one or both roles:

- **web** answers requests.
- **engine** runs timers and sends email. Each job is locked while it runs, so two engine nodes never run the same one, and another node takes over if one dies.

PostgreSQL is the part to make highly available. Use a managed service or your usual replication. Version 17 is tested.

**Failover.** Point `db.host` at an address that always reaches the primary, such as a managed service's endpoint or a virtual IP. Or list the primary and its standbys, separated by commas, such as `db.host=pg1.example.com,pg2.example.com`. Papillon then connects only to whichever accepts writes, and `papillon backup` does the same. After a failover, requests that were using the old primary fail, and the next ones reach the promoted standby, with no restart. `tests/failover.sh` stops a primary while requests arrive and promotes its streaming standby. In that test one request in about 25 failed during the switch, and every request succeeded afterwards. **Fence the old primary before promoting a standby**: stop it and keep it from starting again, or cut it off. If two servers accept writes, Papillon uses the first one listed that does, and writes split between them.

## Install

**Containers**: `cd deploy && ./make-secrets.sh && podman compose up -d --build` starts two nodes behind HAProxy with PostgreSQL.
**Kubernetes** has a [Helm guide](KUBERNETES.md) for separate dev, test and production environments, connection sizing, upgrades and promotion. For a plain manifest use `deploy/kubernetes.yaml` and its local kind check `tests/kubernetes.sh`. Allow up to `db.pool + 8` database connections per pod, including pods starting or draining.
**A server**: `deploy/papillon.service` has the steps in its header. Build with `cargo build --release`.

On a server:

```
papillon configure      # asks for the database, writes conf/, makes secret.key
papillon doctor         # says what is wrong, if anything
papillon migrate
papillon user add admin --role admin
papillon start
```

`papillon configure --unattended --set db.host=...` does the same from a script.

## Configure

Files are in `$PAPILLON_HOME/conf`:

| File | Holds |
|---|---|
| `custom.properties` | Settings. `papillon settings` lists them all |
| `passwords.properties` | `db.password`, `smtp.password`, `secret.key`. Readable by the owner only |
| `topology.xml` | Optional. The nodes you expect, so a missing one is reported |

```xml
<topology>
  <node name="web-1" host="10.0.0.11" port="8080" roles="web"/>
  <node name="engine-1" host="10.0.0.12" port="8080" roles="engine"/>
</topology>
```

Environment variables win over files: `db.host` is `PAPILLON_DB_HOST`. Adding `_FILE` reads a mounted secret: `PAPILLON_DB_PASSWORD_FILE=/run/secrets/db`. A misspelled setting in a file stops the node from starting.

**`secret.key` must be the same on every node.** It encrypts stored credentials and [Encrypted Text](COMPATIBILITY.md#encrypted-text). Keep a copy away from the database backup.

### Encrypted Text maintenance

Rehearse both commands on a restored copy first. Schedule downtime, stop every node and suspend automatic restarts. Save a database backup and the matching key separately. Allow room for a transaction that rewrites the affected rows and generates WAL. Run the commands once from a node configured with the **current** key. Each command commits its counts to the database audit chain in the same transaction as the data. On failure, correct the reported problem before retrying.

**Upgrading from clear values.** Finish outstanding edits before the maintenance window. Run `papillon migrate` to update the schema, then `papillon migrate encrypted-text`. If screens remain, use `papillon migrate encrypted-text --discard-screens` to close them all. This discards unsent edits, including previews and local variables that may hold clear copies. Reopen tasks after restart.

The command checks existing credentials against the configured key, reads each saved model version and seals declared Encrypted Text variables, task inputs, archive variables and repeated items drawn directly from a typed list. It verifies existing seals and can be rerun. If a required version was pruned, restore the exact version from backup and retry. Check the `migrate-encrypted-text` audit counts, Monitor, repair and a waiting task. Review untyped copies, process names, logs, literal defaults, saved tests, package files and design history separately. Old backups, WAL and previous disk pages can still contain clear data. Protect them through retirement. Unversioned development seals require the original development build to read them.

**Rotating the key.** Never replace `secret.key` first.

1. Store a fresh random key in a protected, single-line file outside the application and backup directories. For example, run `(umask 077 && set -C && openssl rand -hex 32 > /secure/next-key)` in a location accessible only to the service owner. Keep a recovery copy.
2. With all nodes stopped, run `papillon secret rotate --new-key-file /secure/next-key`. This re-encrypts sealed process, task, archive and screen state, connected system and portal secrets, identity provider and mailbox credentials, OAuth tokens and two-step sign-in seeds. A damaged credential or seal aborts the transaction. Configuration files stay unchanged.
3. After success, install that same file as `PAPILLON_SECRET_KEY_FILE` on every node or update each node’s configured `secret.key` securely. A node using the old key will refuse to start. Check the `secret-rotate` audit entry if the command was interrupted and the outcome is uncertain.
4. Restart and verify a waiting task, an existing form, two-step sign-in and a connected system. Take a new backup. To roll back, restore the pre-rotation database and old key together. Keep old keys protected for as long as their backups are needed.

### Account and audit settings

| Setting or command | Default | Behavior |
|---|---|---|
| `account.inactive-days` (AC-2) | 0, off | Set 35 for the DoD preset. Engine cleanup disables accounts after this many days since sign-in or creation. Migration uses available successful login history. Review existing accounts before enabling this. |
| `account.inactive-exempt` | empty | Comma-separated usernames, case insensitive. Include any emergency account. Administrators are always exempt from inactivity. |
| `papillon user add NAME --expires YYYY-MM-DD` | no expiry | Access ends at midnight UTC at the start of that date, including for exempt accounts. Cleanup records deactivation and ends sessions. Administrators can also set, change or clear the date under **Admin → Users → Change**; turning an expired account back on clears the old date. |
| `password.require-classes` (IA-5(1)) | 0 | Require 0–4 of uppercase, lowercase, ASCII digit and special character. Spaces do not count. |
| `password.history` | 0 | Forbid reuse of the last 0–100 local passwords including the current one. History accumulates from enablement. |
| `password.min-age-days` | 0 | Wait between voluntary changes. Administrator resets and changing a temporary password are exempt. |
| `password.max-age-days` | 0, off | Must exceed the minimum when enabled. Expired local passwords require a change before continuing. Existing passwords start aging at migration. |
| `session.max-concurrent` (AC-10) | 0, unlimited | End the oldest browser sessions on sign-in. The login and me responses include `signIn.at` and `signIn.failed` (AC-9). Sign-out confirms termination (AC-12). Calls with a Basic password leave the failed count for the person's next browser sign-in, and add one `sign-in` audit record an hour rather than one a request. |
| `audit.retention-days` | 0, keep indefinitely | Engine cleanup removes only a verified contiguous prefix of old database rows and retains its final digest. Archive before enabling. CSV rotation is separate. |
| `papillon audit verify` (AU-9, AU-10) | on demand | Check SHA-256 links and the saved head. A database owner can rewrite both. Preserve independent evidence externally. The chain alone cannot prove who signed an event. |
| `/health/ready` (AU-5) | `auditWarning=false` | A failed database audit insert fails the operation. Signing out, turning an account off and revoking a key or token still go ahead, with an error on standard error. The node's warning lasts until a record is written again; `papillon_audit_failures_total` in `/metrics` keeps counting. Investigate even when readiness is UP. |
| `papillon security check [--json] [--profile dod\|fedramp-moderate]` | dod | Reads node configuration and the database. Review presets use length/classes/history of 15/4/5 and 12/3/5 respectively, lockout after at most 3 or 5 failures for at least 15 minutes, and idle limits of 15 minutes. DoD also checks password ages of 1–60 days. Verify external TLS and SIEM delivery separately. These checks do not establish authorization. |

### Changing settings in the admin console

**Admin console → Settings** shows the effective value and source on the node serving the page. Secrets show only whether they are set. Choose **Change** to save a cluster default in PostgreSQL. **Restore default** removes that value.

The list and **Change** dialog flag each live node that fixes an editable setting in its config file or environment. Saving or restoring a default leaves those nodes' overrides in effect. Heartbeats report only the key names and sources every five seconds. Refresh Settings to see changes. Stopped nodes disappear from the warnings immediately on clean shutdown or after 30 seconds without a heartbeat. During a rolling upgrade only updated nodes report overrides.

| Setting | Console values | Takes effect |
|---|---|---|
| `tasks.email` | true or false | Next task assignment |
| `query.max-kb` | Whole number above 0, in KiB | Next entity query |
| `export.max-rows` | 1 to 1,000,000 | Next CSV export |
| `webapi.requests-per-minute` | 1 to 1,000,000 | Next request to a Web API with no override |
| `cleanup.screen-hours` | 1 to 365,000 | Newly opened screens |
| `node.forget-hours` | 1 to 100,000 | Next node heartbeat |

Each node uses its environment first, then explicit file entries, then the database, then built-in defaults. An explicit file entry wins even when it matches the built-in default. Commented examples have no effect. Restart a node after changing files or environment variables. Console changes need no restart. Use `papillon settings` on each node to check its values.

## Web API rate limits

Set **Requests per minute** in the Web API editor to a whole number from 1 to 1,000,000. Clear the field to inherit `webapi.requests-per-minute` (600 by default). Keep node settings consistent. Set **Per-caller limit per minute** in the same range or leave it blank for one quarter of the shared limit, rounded down with a minimum of one. For example, at the default 600, each username can make 150 requests. The shared limit still applies even if the per-caller setting is higher. Both overrides travel with exported packages.

The first authorized request starts a 60-second window for that Web API’s UUID in PostgreSQL. All nodes, callers, test requests and relative paths share it. Each username has its own counter within that same window across sessions and API keys. A request rejected by either limit consumes no slots. Authentication failures and denied requests do not count. Expression errors count. Changing the limit preserves the count until the window expires. An excess request returns HTTP 429 before the expression runs. Wait the number of seconds in `Retry-After` before trying again.

## Sign-in

Papillon keeps its own passwords, and can also use identity providers. [SSO.md](SSO.md) explains setting it up for an organisation, including with environment variables only. [ICAM.md](ICAM.md) covers DAF and DoD ICAM: CAC sign-in through the enterprise identity provider, provisioning and the sign-in notice. Add them in the admin console under **Sign-in**, much as in Appian's admin console:

- **OpenID Connect**, for Entra ID, Okta, Google, Keycloak, Auth0 and others. Register Papillon as a web application with the redirect address the dialog shows. Papillon reads the provider's discovery document, uses the authorization code flow with PKCE, and checks every ID token's signature, issuer, audience, expiry and nonce. Signing out also signs out at the provider when it offers that.
- **LDAP**, for Active Directory and OpenLDAP. Papillon looks the person up with its own account, then checks their password by signing in to the directory as them. Use `ldaps://` or StartTLS.

For each provider you choose how claims or attributes map to usernames, names and email, whether to create accounts the first time someone signs in, and which groups it keeps in step with what it says about each person. Groups match by name. Groups it doesn't manage are never changed.

**Sign-in** shows up to 100 recent attempts, newest first. Successful sign-in, unlock and password reset clear that username’s failed attempts. Entries age out after 90 days.

**Sign out of other devices** in the account menu ends all other Papillon sessions for that user. API keys and sessions at identity providers are unaffected.

On **Users**, a lock appears when the account or any address it used during the lockout window would block sign-in. A blocked sign-in also identifies the address. **Unlock** clears the account’s failed attempts and those address locks. Other accounts keep their own failure counts. Its password, active sessions and enabled status stay the same.

**Membership rules.** Set Department under Users, then open Groups and choose Rules. An active person joins when any rule matches their profile exactly, ignoring case and outer spaces. Rules use only Department, Username and Supervisor, which only administrators and SCIM provisioning set: names and email can come from an identity provider, where people may be able to change them. Rule members don’t count for an identity provider’s sign-in group, and SCIM sees only members added directly. Enter a username for Supervisor. Rules apply to existing and new accounts, including nested group access, on the next request. They stay in this environment. Removing a rule leaves direct assignments intact. A rule on an authentication group also changes who must use that provider.

**Authentication groups.** Members of a provider's authentication group can only sign in through that provider. Without one, a provider vouches for anyone whose username matches, including administrators. Set one for each provider, and keep one administrator outside them all. That administrator can always sign in with a password at `/suite/?signin=native`, even with `login.passwords=false`.

New local passwords must avoid the username and a list of common passwords. Both checks ignore case. Existing passwords continue to work.

The rules for Papillon's own passwords are settings: `password.min-length`, `login.max-failures`, `login.lockout-minutes`, `session.idle-minutes` (and `session.admin-idle-minutes`) and `session.hours`. The browser warns five minutes before the idle limit, or halfway through limits of five minutes or less. **Stay signed in** renews activity without extending the limit in hours. It also warns once before the limit in hours. When a session ends, the browser clears the page, including forms and edits that weren't sent or saved, and shows the sign-in page. Signing out clears the other tabs of that browser at once. Typing and clicking count as activity, even when nothing is sent yet. An open editor in Workbench counts as activity only while someone uses it. Interfaces that refresh on a timer do count. Directories and providers apply their own password rules. `tests/sso.py` runs all of this against Keycloak and OpenLDAP.

**Sessions and forms.** Signing in sets one cookie, `papillon_session`, for the path `/suite`. It is HttpOnly and SameSite=Lax, and Secure when `server.url` starts with https. It holds a random token; the session itself lives in PostgreSQL, so any node accepts it and signing out ends it everywhere. The sign-in response also returns a `csrf` token. Every request with the session cookie that isn't a GET must send it back in the `X-CSRF` header, or gets 403 and the page asks to reload. Scripts should use API keys instead (`appian-api-key` header or a Bearer token), which need no CSRF token and never set cookies. Single sign-on uses a second short-lived cookie, `papillon_sso` (path `/suite/auth`, ten minutes), only while the browser is away at the provider. Proxies in front must pass both cookies and the `X-CSRF` header unchanged, and must not cache responses under `/suite/api`. `tests/e2e.py` checks the cookie attributes and that changes without the token are refused.

### Product names

In **Admin console → Settings**, change `ui.terminology` from `papillon` to `industry` to use [industry names](TERMS.md). Reload other open tabs to see the change.

### System marking

Set `marking.text` in Admin → Settings (or `PAPILLON_MARKING_TEXT`) to show a marking such as `CUI` or `UNCLASSIFIED` in a bar at the top and bottom of every page of the suite, including sign-in. `marking.background` and `marking.color` set its colours as `#rrggbb` (purple with white text by default, the usual colour for CUI; DoD uses `#007a33` for UNCLASSIFIED). A change in the console reaches every node at once. Public portals don't show it, since they're meant for information anyone may see. The marking is for the system as a whole: mark individual records in the applications themselves. Excel downloads of grids and record lists, and workbooks merged by the Excel smart service, print the marking in the page header and footer. PDF and Word files made by a process print it at the top and bottom of each page. If the PDF fonts lack one of its characters, the step stops instead of making an unmarked file. CSV downloads and generated text and HTML files carry none, so handle them as the marking requires.

## Portals

A published portal is open to anyone who has its address, at `/suite/portal/<address>`, with no sign-in. Its pages run as its **service account**, so visitors can see and save exactly what that account can.

- If a selected input is removed, renamed or changed to an unsupported type, Design Guidance warns on the portal and the interface. Open Settings on the named page to update the selection.
- Only administrators publish a portal or choose its account. The account must be an active basic user: if it's turned off or made a designer or administrator, the portal closes until that's fixed.
- Give each portal an account of its own, with only the rights its pages need.
- Public logo requests have a separate allowance of `branding.logo-requests-per-minute` per address per node (120 by default). GET and HEAD share it across all hashes, including misses. A 429 response asks clients to retry after 60 seconds.
- Each address may make `portal.requests-per-minute` requests a minute on each node (120 by default). Behind a proxy, set `server.trusted-proxy=true` so Papillon sees visitors' addresses, not the proxy's.
- Visitors cannot pick users or follow links into Papillon.
- In Visitor forms an administrator can enable uploads. Use a file upload field and pass its Document value to a process. Across nodes each portal accepts 200 files per rolling hour, up to 20 from one IPv4 address or IPv6 /64. Shared networks share that allowance. Cleanup discards address counts after an hour. A screen accepts five files total, each up to 10 MB, as in Appian. The browser sends one request per file with up to 16 KiB for multipart headers, subject to the environment upload limit. Papillon checks the extension and header for PDF, JPEG or PNG. Treat the contents as untrusted. Only processes started on that screen and their subprocesses can read the bytes, for example in a multipart integration. Cleanup removes the document rows once the screen and those processes are gone. To keep visitor files, give the file upload field a target folder, as in Appian: when the form is submitted the service account files them there, so give the service account Editor rights on that folder and nothing more. Signed-in people reach filed files through the folder's rights. Inside the portal only the visitor's own form and the processes it started can reach them, never another visitor acting as the same service account, and files already filed count toward the form's five. Filed files stay until someone deletes them, so watch storage on busy portals.
- To require hCaptcha before opening each page, register the portal hostname and enter the site key and secret. The server checks the response with hCaptcha before creating the screen. Allow outbound HTTPS to api.hcaptcha.com. The encrypted secret stays in this environment. Enter it again after importing elsewhere. Clear the site key to disable the challenge. Protected forms require a server and network access.

### Build a public website

In Papillon Workbench (Designer), add a page for each interface. Move the home page to the top.
Choose **Settings** beside a page to use the full width, hide it from navigation,
or choose which interface inputs visitors can set. A hidden page is still public
at its address. Under **Branding**, choose an HTTPS logo and colours for the
header, page background and controls.

For example, create a portal with address `jobs` and add a page with address
`results`. Give its interface a Text input called `q` and an Integer input
called `count`. Select both under **URL parameters** and save. Open
`/suite/portal/jobs/results?q=R%26D&count=20` to pass `R&D` and `20` to
`ri!q` and `ri!count`. Link to it from another page in the same portal with

```appian
a!portalPageLink(
  label: "Find jobs",
  page: "results",
  parameters: a!map(q: "R&D", count: 20)
)
```

Use the exact input names. Text, Integer, Decimal, Boolean (`true` or `false`)
and Date (`YYYY-MM-DD`) are supported. Blank or missing inputs start as null.
The first value wins for a repeated parameter. Values over 2,048 bytes and
invalid typed values stop the page from opening. Unselected inputs are ignored.
Edits stay on the open screen. Reloading starts again from the address.

Treat these values as public visitor input. Keep credentials and personal data
out of links and check permissions separately. Test the published pages in a
signed-out browser. Republish changes by saving the portal. Visitors with a
previous version open must reload before interacting again.

## Before real use

- Put TLS in front and set `server.url=https://...`, which makes cookies HTTPS-only.
- Set `server.trusted-proxy=true` behind your own proxy, and only there. Papillon takes the client's address from the right of X-Forwarded-For. When more than one of your proxies adds to it (for example a cloud load balancer, then an ingress or Istio gateway), set `server.trusted-proxy-hops` to how many do (default 1).
- Don't expose `/metrics`. The supplied HAProxy configuration blocks it. On Kubernetes, or behind any other proxy, also set `metrics.allow` to the monitoring system's addresses or network (for example `10.42.0.0/16`), and every other client gets 403.
- Set `db.tls=verify` and `db.ca-file=/path/to/ca.pem` to require TLS and check the PostgreSQL certificate against these authorities and `db.host`. The default `off` is plaintext. `require` enforces encryption alone and cannot establish the server's identity. Backup and restore pass the corresponding libpq modes to the PostgreSQL tools.
- Set `https.ca-file` or `PAPILLON_HTTPS_CA_FILE` to a PEM bundle to add authorities alongside public roots for outbound HTTPS. This includes integrations, OAuth, OIDC, S3, tracing, hCaptcha and the deployment and health clients. Paths are absolute or relative to PAPILLON_HOME. Restart after changes. PostgreSQL, LDAP, IMAP and SMTP trust are separate.
- Each thread that runs expressions reserves 64 MiB of stack, so a rule that calls itself is stopped with an error rather than crashing the node. Only the pages used take memory. On hosts with strict overcommit (`vm.overcommit_memory=2`, common in hardened builds) the whole reservation counts: allow about (CPU cores + twice `db.pool`, at least 16, + 4) × 64 MiB of commit limit for each node.
- For private identity providers set `sso.ldap.ca-file` and/or `sso.oidc.ca-file`. Each adds PEM authorities for all providers of that kind alongside public web roots. Use LDAPS or StartTLS. Paths are absolute or relative to PAPILLON_HOME. Install files on each node and restart after changes.

## Process insights

In **Workbench → Monitor → Observatory** (industry names **Designer → Monitor → Process HQ**), select an application or choose several process models. An empty model selection includes every visible model in the selected scope. Set both dates and choose **Analyze**. The direct address is `/suite/design/insights`. From an application's Monitor, the application is preselected.

For example, to investigate a growing approval queue, compare starts with completions, then look for a high P90 wait in **Bottlenecks**. Check **Waiting now** for work still blocked and **Task assignments** for overdue work. Select a linked bar or figure to list the contributing processes you can open, including IDs, model versions, status and UTC times. Each process appears once even if it contributed several observations. **Download CSV** saves the displayed aggregates with durations in seconds. The CSV excludes drill-down rows.

| Figure | What it measures |
|---|---|
| Daily volume | Both UTC dates are inclusive. Starts count all statuses. Completions count successful endings on the day they finished, including earlier starts. |
| Median and P90 cycle | End minus start for those completions with both times in order. Percentiles interpolate between adjacent sorted samples. A zero can reflect a single database transaction. |
| Bottlenecks | For processes **started** in the range, steps ranked by mean elapsed time, slowest first. Visits include completed and currently blocked executions. Timed shows the sample size. Duration includes waiting. A missing time appears as a dash. |
| Waiting | Time from blocking on a task, message, timer, condition, synchronous child or error through completion. A join includes time from the first arrival in its round. Waiting now shows outstanding tokens separately, using the oldest timed wait at that step in each process. Partial joins without a live token appear only after the join completes. |
| Gateway paths | Each destination selected by a gateway counts once per traversal. Parallel paths can total more than the number of processes. |
| Rework | A process counts once per step visited at least twice. Three visits add two extra visits. Planned loops count too. A multi-instance batch counts as one visit, timed at its last finishing instance. |
| Task assignments | The last stored user or group assignments for the selected starts, including closed tasks. Each shared task counts under each assignee. Overdue means still assigned or accepted with a deadline before the report ran. |

The date range selects processes. Their steps and assignments reflect progress through report time, including later activity. Step and gateway rows in the report and CSV are separate for each recorded model version, even when names match. A renamed or removed step keeps its name from that version. If the definition was pruned or the step is missing, the label is **Step** followed by its ID. An upgraded process uses its last recorded version for all visits.

### Who can see the results

The server checks Viewer on each model and on the selected application. Live processes contribute to totals even if you cannot open them. Archived processes count only if you started them or can repair their model, matching Monitor. Archiving can therefore change a Viewer's totals for a past period.

Every drill-down lists only processes you started or can repair. A figure can represent more processes than its list shows. When none can be opened, the figure has no link. Reports omit process variables, instance and task titles, inputs, initiators and log messages. Small groups can still reveal outcomes through totals.

Task assignments show group rows and distinct task totals to Viewers. Only administrators and users who can repair a model see individual names and per-person counts, including overdue work, for that model. Starting a process alone does not grant this access. The same restrictions apply to CSV.

### Reading elapsed and waiting times

- **Sequential instances.** A batch contributes one completed visit when its last instance finishes. Later instances start their wait clock when queued, so the last instance's wait can include all earlier work. Queued instances do not add separate open waits. Parallel batches also use the last finisher, without adding the other instances' times.
- **Joins.** A completed join adds the interval from the first arrival to the releasing arrival in that round to both elapsed and wait time. A partial join with no blocked token has no age in **Waiting now**. Manually releasing a partial join discards that round's arrival time.
- **Errors.** A failed token appears under **Waiting now**. Resume and restart retain the original entry and wait timestamps. When the step succeeds, its timing can include time spent awaiting repair. A skipped step supplies no successful timing sample. Current ages use the application clock, with negative ages shown as zero. Keep engine and web node clocks synchronized.

### History and limits

Each process keeps its 500 most recent timed completions across all steps. When older timings drop out, Observatory and the CSV show how many selected processes exceeded the limit. Visit, repeat and gateway counters remain. For histories saved before rollover was tracked, a full history with more than 500 completions suggests rollover, though some early visits may have had no timing. Check **Timed** before interpreting a bottleneck. When a step has no retained sample in a live process, completed tasks can supply creation-to-close estimates for both elapsed and wait. Archiving keeps final assignments, retained timings and counters but removes live task rows and fallback estimates. Archived tasks count as closed. Archives made before assignment tracking have no task counts. Deleting an archive removes its assignments. Older archives may have only a partial completion log. Observatory does not infer missing routes from log order. Deleted histories disappear.

Each server node accepts one report per user at a time (HTTP 429 for overlaps). Report generation has a 12-second budget, checked between history chunks, and each database statement has an eight-second ceiling. On HTTP 503 for a timeout, narrow the range or select fewer models. The optional AI call follows report generation and has its own timeout.

For more than 92 days, **Analyze** opens the first 92 UTC days. Use **Next dates** and **Previous dates** to request adjacent pages. The last page ends on the selected Through date. Each page is a fresh report. Figures, drill-downs, CSV and the optional AI assessment cover only the displayed dates. Page percentiles cannot be averaged to get a percentile for the full range. Changing a filter clears the report and **Analyze** starts again at the first page.

Each query covers up to 92 days and 100 models. The report counts up to 50,000 matching processes and opens the details of the 5,000 started last. It refuses more than that, 250,000 step and path observations for those details, 50,000 task assignment rows or 3,000 combined result groups. Narrow the dates or selection when a limit is reached. Migration adds start indexes on live and archived processes. Allow time to index existing histories during the upgrade.

### Optional AI assessment

With AI enabled, **What’s slowing this down?** refreshes the report and asks the configured service for an assessment. The service receives fixed instructions, totals, cycle statistics and numeric measurements for up to ten ranked steps. It receives no dates, labels, identifiers or user-entered prompt. Match step ranks to the refreshed table and verify the suggestion against the processes. The server checks the hourly quota before building an explanation and checks again when reserving the call. The usual AI audit applies under `Process insights`. No call is made on page load. The option is absent when AI is off and in the browser sample.

## Schedule a process

Open the start node in the process modeler and choose **Timer → Start on a schedule**. Choose the first local date and time, time zone and repeat pattern, then **Done → Save & Publish**. A draft has no effect. A timer and a message start need separate start nodes. Manual starts use only ordinary start nodes.

- **Once** runs at the chosen instant, or as soon as possible if it has passed. Saving unrelated changes does not rearm it. To schedule another run, change the time.
- **Minutes** and **Hours** measure elapsed time. **Days**, **Weekly** and **Monthly** use the local clock. Select one or more weekdays or a day of the month. A schedule for the 31st skips shorter months. A repeated local hour uses the earlier occurrence for calendar schedules. A missing local time shifts forward by the clock change on recurrence, including 30 minutes on Lord Howe. Choose an existing time for the first start.
- Leave **Business calendar** blank for every date. Enter `Default` or an existing calendar name to filter out nonworking days and holidays using that calendar’s time zone. The time of day remains yours. A one-time start must land on a working date. The calendar is read when computing the next due date.
- **Run as** shows the account bound to the pending start. Publishing the model or importing it binds the publisher or importer in this environment. A security or description edit leaves this account unchanged. Each start checks that the account is active and still has permission to start the model. The schema 11 upgrade binds each unassigned start from schema 9 or 10 to the model’s last editor at upgrade time (`updated_by`), preserving the old selection. It logs each assignment as `schedule-migrate` and leaves existing bindings alone. Check **Checkup** for schedules running as administrators and republish under the intended account. Jobs still missing an account fail closed. The migration preserves due times and retry state. Review and retry any already stopped jobs in Background jobs. Review schedules before importing, especially under an administrator account. Each occurrence starts at just that node with initial variable values and bypasses the start form. Supply defaults or initialize required data in the flow.

Check **Admin console → Background jobs** for a `start` job. An overdue job runs once after downtime. Importing a new or changed past one-time start skips it, explains why in the deployment log and records `schedule-skipped` in the audit log. Reimporting an unchanged schedule preserves a healthy pending job even after its due time. Manually publishing a new past start runs it immediately. After five failed attempts the job waits for intervention. Publishing the model again resets failed or retrying starts even with the same schedule. It preserves healthy due dates and never repeats a consumed one-time start. The next recurring time is the first future match, so missed intervals do not cause a burst. Runs can overlap. Disabling the timer and publishing removes the pending job. Already started instances continue. Check **Design changes** for `schedule`, `unschedule` and `timer-start` events. The last includes the process ID. Database changes commit with the job. External calls made by a step need their own duplicate protection after a crash.

## Process error alerts

In **Process Properties → Alerts**, add people, groups or an expression returning usernames, users or groups, for example `pp!initiator`. An empty list uses **Admin console → Settings → process.alerts**. Set that to comma-separated usernames and group IDs such as `ana,group:UUID` or one expression starting with `=`, such as `=pp!initiator`. The shipped default is blank. An expression that fails is logged and the remaining recipients still apply.

Failed scheduled starts use the same recipients, with the scheduled account as `pp!initiator` and initial variables. There is no process number yet. Across the cluster, each recipient can receive one alert per model and step every 15 minutes. Scheduled start failures have a separate window. A failure for one initiator does not silence alerts for a different initiator. Only the first 200 distinct active recipients in username order receive an alert. Prefer a small operations group.

Each active recipient gets a dismissible Home notification and a separate message in **Admin console → Email** if they have an email address. These are independent of assignment email preferences. Retrying the same failure does not send another alert, even after dismissal. Restart creates a new attempt that can alert again after the 15-minute window. Recipients get the model name, process number and step ID. Receiving a notice grants no repair rights.

## Repair a process

System administrators can open **Admin console → Processes**. Designers who administer the model can also use **Monitor → Process Activity**. Choose **Repair** on the instance and select the step by name and token number. Check for parallel instances of the same step.

Enter changed variables as JSON, for example `42`, `false`, `"Overnight"` or `[1, 2]`. Use ISO strings for dates and times. For a User enter an active username in quotes. For Group, Document or Folder enter its ID in quotes. You must be able to read the document or folder. For a Document list enter a JSON array such as `["first-id", "second-id"]`. An invalid entry rejects the whole repair. The running model version determines the type. Required values cannot be cleared. Only changed fields are sent. Changes and the selected action commit together. A stale dialog must be reopened.

| Action | Result |
|---|---|
| Save values only | Keep the current waits. Existing task inputs stay as they were. |
| Resume | Retry just the selected failed step or recheck a waiting condition. |
| Skip node | Bypass outputs and continue down the outgoing flows. Choose one exit for a decision gateway. Other repeated instances still have to finish. |
| Restart node | Recreate this execution with fresh waits and task inputs. Check for previous external side effects first. |

At a join missing an incoming path, **Restart node** releases one waiting round and runs the node. **Skip node** bypasses the node for that round. Use these only after checking the missing path will not arrive later.

Skipping or restarting cancels the current task or waiting synchronous subprocess. You must also administer that child model. **Cancel** dismisses the dialog without changes. Applied repairs have no undo. **Design changes** records the operator, process, action, token, path and names of edited variables without their values.

## Upgrade a running process

Publishing leaves existing processes on their original version. Administrators can choose **Upgrade** in Monitor → Process Activity or Admin → Processes for an active or paused instance. Confirm the version before continuing. The change is audited. A paused process still needs a retry.

Current steps must retain their IDs, UUIDs and types. Waiting settings, open task input names and types, pending gateway inputs and existing variable names and types must remain compatible. New variables start with their defaults. Existing assignments and scheduled jobs stay in place. Reopen any task already on screen. Review changes to forms, expressions and downstream paths before upgrading.

## Watch

| Address | Use |
|---|---|
| `/health/live` | Restart the node if this fails |
| `/health/ready` | Send traffic only while this returns 200. It returns 503 while stopping or without a database |
| `/metrics` | Prometheus format |

Import [the Grafana dashboard](../deploy/grafana-dashboard.json) and select a Prometheus data source and scrape job. Use one job per Papillon cluster and scrape each node directly. Request and log error rates add up across nodes. Mean request time divides total request time by request count. Processes, jobs and nodes already count the whole cluster, so the dashboard takes the largest reported count in each state.

Logs are in `logs/`: `server.log`, `audit.csv` (sign-ins and administrative actions) and `deployments.csv`. `papillon logs audit -f` follows one. Alert on processes stopped by an error: they wait for someone to press **Try again** in the admin console.

`papillon_nodes` counts nodes as `up`, `stopped` or `down`. Alert on `down`: a node stopped answering without shutting down. A node that shuts down cleanly leaves the list, unless `topology.xml` names it, so it shows as stopped. Nodes that stop answering leave after `node.forget-hours` (24), unless `topology.xml` names them. That keeps Kubernetes, which names every new pod differently, from filling the list.

### Tracing

Tracing is off by default. Set `tracing.endpoint=http://127.0.0.1:4318/v1/traces` in `custom.properties` or set `PAPILLON_TRACING_ENDPOINT` to the full URL of an [OTLP/HTTP JSON receiver](https://opentelemetry.io/docs/specs/otlp/). Restart each web and engine node. Use HTTPS for a remote receiver. The setting is visible to administrators. Papillon refuses URLs containing credentials, a query string or a fragment: `configure` won't save one, and a node that finds one already set starts with tracing off and logs a warning. Clear the setting and restart to turn tracing off.

Look for service `papillon` and the node name in `service.instance.id`. Opening an Equipment Requests form produces a request span with `expression.rule` and `query` children. Submitting it adds `process.step` spans. The server records route patterns, HTTP status, object UUIDs when available, step numbers and query kinds. It omits raw URLs, usernames, arguments, SQL and error text. A request starts a fresh trace after the body is read, with elapsed time including the read. Liveness probes and requests rejected during body reading are excluded. Background work starts its own traces. Context does not travel between nodes.

A separate thread sends batches of up to 256 spans. The node drops spans when the 2,048-span queue fills, delivery fails or the server exits with pending work. Each node logs the first failure in a run of failed exports. Once a minute it reports how many spans it dropped from queue overflow, failed batches or partial rejections by the collector, if any. Pending work at shutdown is excluded. A collector outage does not block application work.

### Load testing

Use a **disposable environment** with Equipment Requests and its sample data. This creates and approves real requests. Disable outgoing email on the test server. Create separate test accounts on the server, each in both EQ Users and EQ Approvers. For example, with the same test-only password in `PAPILLON_LOAD_PASSWORD` on the server and load generator, run these commands once for four accounts.

```sh
for i in 1 2 3 4; do
  printf '%s\n' "$PAPILLON_LOAD_PASSWORD" | papillon user add "load$i" --password-stdin --group "EQ Users" --group "EQ Approvers"
done
python3 tools/load.py http://localhost:8080 --users 4 --rounds 250
```

The tool signs in load1 through load4 before timing starts. Use `--prefix` to change the names. Each user runs one cycle at a time without pauses. Each cycle opens the site, dashboard, record list and new request form, edits six fields, starts the process, lists tasks, opens the matching approval and submits it. The tool checks the unique request title on the task before approving. If a cycle fails, check Monitor for paused processes and unfinished approvals. Sign-in and sign-out are excluded. Latency measures each HTTP request through the last response byte. Percentiles use nearest rank.

#### Your own application

`--scenario` runs steps from a JSON file instead of the Equipment Requests cycle, so you can load-test any application the same way. [tools/scenarios/equipment.json](../tools/scenarios/equipment.json) is the Equipment Requests cycle written as a scenario; copy it as a start. Each step is one of:

| Step | Does |
|---|---|
| `{"site": "s"}` | Opens site `s` |
| `{"site": "s", "page": "p", "as": "form"}` | Opens a page and keeps its screen as `form` |
| `{"record": "<record type UUID>", "id": 7, "as": "view"}` | Opens a record's summary |
| `{"fill": {"Label": "value"}, "on": "form"}` | Types into fields by their label, one event each |
| `{"click": "Button label", "on": "form", "expect": "process start"}` | Presses a button. `expect` is `submit`, `process start` or `task submit`, and names the timing |
| `{"task": {"name": "Approve request", "process": "Request: {uuid}"}, "as": "task"}` | Finds exactly one task by its name and process name, and opens it |

Text can use `{uuid}` (new for each cycle), `{user}`, `{today}` and `{today+N}` for N from 1 to 30. Every user must be able to do every step, so give the test accounts the groups the scenario needs.

```sh
python3 tools/load.py http://localhost:8080 --users 4 --rounds 100 --scenario my-app.json
```

One local run on 2026-12-16 used charleroi (Ryzen 5 7600X, 6 cores, 32 GB, Bazzite Linux), one release build with web and engine roles, default pool of 16 and tracing off. PostgreSQL 17.12 and the Python client shared the same machine over loopback HTTP. Starting with four sample records, the command above completed 1,000 cycles and 14,000 requests in 14.149 seconds, **989.45 requests/s** or **70.68 approvals/s**. PostgreSQL showed 1,000 distinct new approved requests and 1,000 completed tasks. This short run measures the sample workload only. Repeat on your deployment with representative data before sizing a node.

| Request | p50 ms | p95 ms | p99 ms |
|---|---:|---:|---:|
| All | 3.31 | 10.02 | 12.47 |
| Site | 1.33 | 1.54 | 1.82 |
| Dashboard | 10.51 | 13.17 | 14.40 |
| Record list | 3.88 | 5.17 | 6.02 |
| Process start | 5.13 | 6.57 | 9.55 |
| Task submit | 4.51 | 5.94 | 7.68 |

## Automatic clean-up

Engine nodes run cleanup at startup and about every ten minutes. Use the same settings on all nodes. Back up before shortening retention. Deleted history cannot be restored from Workbench.

| Setting | Default | What it controls |
|---|---|---|
| `cleanup.process-days` | 0 (keep indefinitely) | Days after completion or cancellation. Removing a process removes its tasks and assignments and can affect reports and access to attachments. |
| `cleanup.archive-days` | 365 | Days since archival, independent of the original completion date. Zero disables automatic summary deletion. |
| `cleanup.version-days` | 0 (keep indefinitely) | Days since an object XML version was archived. Active and paused processes keep their model and data type versions. Current objects and document files are unaffected. |
| `cleanup.screen-hours` | 12 | Lifetime of a newly opened screen, in hours. Existing screens keep their original expiry. Reload an expired screen to continue. |

Use whole numbers up to 365000. Screen lifetime must be at least one hour. Each engine works in batches of up to 1000 eligible processes or versions for about a minute per category.

In **Process Properties → Clean-up**, a model administrator can choose **Use system default**, **Delete** or **Archive**. Set an override of 1 to 365000 days after completion or cancellation. Publishing applies the current policy to all versions, even when the global default is zero. Active and paused runs stay live. Review policies before importing a model or shortening the period.

Both actions remove the live process, tasks and assignments. Archive also saves the final variables, step history (up to 500 entries), status, name, times, initiator and model version in `pp_process_archive` and final assignments separately in `pp_archive_assignment` in the same transaction. It keeps no attachment bytes or resumable state. **Monitor → Archived Processes** pages through summaries in groups of 300, newest first, within the selected scope for initiators and model or system administrators with Designer access. Search by process or model name, or enter an exact process ID. Treat summaries as sensitive data. They stay outside live reports. System administrators can select **Delete** and confirm permanent removal of a single summary. Automatic and manual deletions each record `archive-delete` with the process ID and actor. Review `cleanup.archive-days` before upgrading. Existing summaries older than the configured period are eligible on the first cleanup pass.

## Plug-ins

In Workbench open **Build > New > Plug-ins** to see [built-in functions and steps](COMPATIBILITY.md), uploaded components and stand-ins. The catalog is read-only. For missing Java functions or steps, an administrator can add an expression rule or process model as a stand-in under **Admin console > Plug-ins**.

For a component, choose **Upload component** there. Use only trusted packages. The code receives the declared inputs and can submit values to bound outputs. It runs in a sandboxed frame. The frame can't reach Papillon, cookies or other parts of the page, but a component's script can still send the values it was given to another website by navigating its own frame, whatever `getAllowedDomains()` says. Treat a component as trusted code. Review the code before passing it private data. Keep the original ZIP for rollback. Installing the same rule name replaces that component across the environment and invalidates its old frame URL. Remove disables the component for all callers. Reload open screens after changes.

Put appian-component-plugin.xml at the ZIP root with each entry point under its rule name and major version, for example starRating/v1/index.html. Package up to 32 components in 8 MiB compressed and 32 MiB expanded. Each self-contained HTML page has a 16 MiB limit before conversion of inline scripts. Install separately in each environment. Deployment attachments containing plug-ins are still refused.

## Restart without interruption

`papillon stop` (or SIGTERM) first reports "not ready" for `server.drain-seconds`, then finishes open requests. Restart one node at a time. Set the drain longer than your load balancer takes to notice.

## Upgrade

Back up before replacing the binary. The first new node updates the database tables. Going back to an older version after that means restoring the backup.

When upgrading from a build without compact screen state, drain the old web nodes before routing requests to the new ones. Old nodes cannot read the compact tables in new screens. Ask users to finish edits first. The new nodes can read the old format.

Upgrade every node before you publish or import a process whose steps wait before they start, or whose repeated steps move on before everybody has finished. An older node ignores those settings, so it starts the step at once or waits for everybody. The same goes for quick tasks, steps that repeat on a schedule and escalations that send a message: an older node hands out a quick task as an ordinary one, drops the remaining repeats of a process it moves forward, and leaves the message out.

The first new node builds four indexes concurrently on processes, tasks and assignments. Existing nodes can keep writing during the builds. Other new nodes wait for migration to finish and log which PostgreSQL process they are waiting for. Connect directly or through a pooler in session mode, because transaction pooling breaks the migration lock. Allow time for two table scans and for older transactions to finish before the new node reports ready. Check `pg_stat_progress_create_index` for progress. If interrupted, restart the node. It checks all four indexes on every start and drops and rebuilds any incomplete one concurrently.

### Preview schema 6

If the database is still below schema 6, stop writers and run the **new binary** with the installation's database settings before starting a new node or running `papillon migrate`. No Papillon server is needed.

```sh
papillon check-embedded
papillon check-embedded --json
```

Both forms use one read-only PostgreSQL snapshot. Use the same database account as the upgrade so it can see all the published entity tables. Only embedded text columns with values starting with `[` appear. For each column the report gives counts and up to three sample row keys per category. Treat the keys as sensitive. If the mapped key is missing or null, the report uses `tableoid:ctid`, a temporary row location that can change after a write.

- **Would convert** counts values the schema 6 reader accepts as structured data.
- **Would skip** counts values it leaves untouched. Nested filters see these as missing until you save them again from structured data.
- **Ambiguous** overlaps those counts. For example, `[city=Old, bays=20]` could mean two fields or a single city name containing `, bays=20`. In a list of text, `Red; Blue` could mean one item or two. The check flags splits after text or blank values, even inside nested values. For skipped values it flags any comma-space or semicolon-space.

Compare flagged rows with the source before upgrading. Some flagged separators will be intentional. Rehearse the upgrade on a restored backup and check the converted fields and list lengths. The check exits successfully even when it finds rows to review.

JSON gives the current `schema` and a `columns` array. Each entry names the `table`, `column` and `key`. Each of `convert`, `skip` and `ambiguous` contains a `count` and sample `keys`. On schema 6 or later no conversion is pending and the array is empty.

### Check for rows left behind

Before reopening traffic, run `papillon check` with the installation's configuration. Use `papillon check --json` for the warnings array. These commands inspect the configured database. Supplying a ZIP still runs the offline package check.

For data store types without an explicit table, an existing matching record type can cause the runtime to omit underscores in table and column names. Startup logs a warning for each affected nonempty legacy table. The check prints the same warning and suggested SQL. Neither operation moves those rows.

1. Stop all writers, including other nodes. Back up and test on a restore. Confirm that both tables represent the same data and permissions. Review keys, column types, foreign keys, triggers, earlier key allocations and other clients using the source. Reconcile conflicts first. If columns differ from the mappings, design a manual migration.
2. Run the suggested transaction in an interactive psql session. Inspect the missing row count before committing. On any error or unexpected result run `ROLLBACK;`. Sequence advances can survive rollback. The SQL uses explicit columns and preserves identifiers. It bypasses application events and history.
3. Only after verification, use the archive and commit commands in the warning to retain the source outside appdata. Review access to that schema. Run `papillon check` again, verify reads through both mappings and test the next generated key on a restore. Then reopen traffic.

## Document storage

PostgreSQL holds metadata, permissions and version history. It also holds the files by default. To move them to a private, path-style S3 bucket, upgrade every node first and pause writes.

1. Set `s3.endpoint` (HTTPS), `s3.bucket` and `s3.region` (default `us-east-1`). Supply `s3.access-key` and `s3.secret-key` in passwords.properties or through `PAPILLON_S3_ACCESS_KEY_FILE` and `PAPILLON_S3_SECRET_KEY_FILE`. Grant read and write to `documents/`. Initialization also needs ListBucket for this prefix and support for conditional PUT with `If-None-Match: *`.
2. Generate one UUID with `uuidgen`. Set `s3.environment-id` (or `PAPILLON_S3_ENVIRONMENT_ID`) to that same UUID on every node and maintenance host in this environment. Set `documents.storage=s3` on every node and restart. Existing database files remain readable.
3. Run `papillon migrate-documents` once. It verifies each upload before removing the database bytes, including earlier versions. Retry after interruptions.
4. To return to PostgreSQL, change storage to `database`, keep the credentials, restart and run `papillon migrate-documents --to-database`.

**Files nothing uses.** A file uploaded on a form that is never submitted stays in Papillon. In the admin console, Unused files lists the ones older than a week that are in no folder and that no table in this database mentions, and an administrator can delete them. The search reads every text, JSON and list column, so run it at a quiet time on a large database. It gives up, listing nothing, if a table can't be read within 30 seconds, or if Papillon's database user has no right to read a table or all its rows. It doesn't search outside databases, binary columns or encrypted values, and it can't see someone choosing an old file at the moment it is deleted. Deleted files don't come back, so check the list first.

**Back up the bucket separately.** The tar archive contains database references. Keep the same bucket or restore its contents before starting a restored environment. Files use SHA-256 keys and may be shared between versions. Deletion and failed transactions can leave unreferenced objects. Papillon never removes bucket objects automatically.

**Use a dedicated bucket per environment.** Keep the node UUID with your recovery configuration. Give a clone its own UUID, credentials and bucket. Copying both the database and the node setting gives a clone the original environment’s sweep rights.

The first upload to an empty store or `papillon migrate-documents` creates `documents/.papillon-environment`. It binds the node UUID to the database UUID from `pp_setting` (`document-environment`). Preview and deletion require both to match. Uploads still work before adoption because keys are content hashes. Never edit or remove the marker.

For upgrades, pause writers and scheduled sweeps, back up both stores, upgrade every node, set the node UUID and run `papillon migrate`. Then check the bucket before resuming writes.

- Run `papillon migrate-documents` for an unmarked store if all document keys belong to the database.
- If the store has orphaned keys or a legacy database-only marker, first verify that **only this environment uses the bucket**. Run `papillon migrate-documents --adopt`. It lists files this database doesn't know and stops; check them, then add `--yes` to accept them without deleting them. It can upgrade a matching database-only marker using a conditional PUT with `If-Match` and the marker’s ETag. A different environment’s marker or a damaged marker still stops migration.
- Review the sweep preview before deleting anything. Unknown keys may be live files from another database.

Give the maintenance account ListBucket on the `documents/` prefix and DeleteObject there. Preview with `papillon documents sweep --dry-run`, then run `papillon documents sweep` to delete the listed kinds of objects. Each run lists the bucket anew, checks only Papillon’s SHA-256 keys and protects both current and archived versions under a lock shared with uploads and migrations. Expired visitor files become eligible after cleanup deletes their document rows. A failed run may have deleted some files already. Repeat it after correcting the error. Older database backups need their own matching bucket backup. Bucket version retention still applies.

## Back up and restore

```
papillon backup nightly.tar
papillon stop                       # every node
papillon restore nightly.tar --yes  # replaces Papillon's tables and every table in the backup, in one transaction
papillon start
```

Data tables made after the backup stay in the database, without their links to other tables. Drop them yourself if you don't want them.

These use `pg_dump` and `pg_restore`, which must match the server's major version or be newer. The container image has version 17.

## Run test cases in a pipeline

Set `PAPILLON_URL` to the server origin and supply `PAPILLON_API_KEY` from the pipeline's secret store. Use a designer account with Viewer access to the application and every rule and decision you intend to test. The runner skips objects the account cannot read. An empty suite reports `status: "empty"` and `ok: false`. The CLI exits nonzero. Other runs report `passed` or `failed` in the status field.

Packages carry saved tests for included expression rules and decisions. Only use synthetic inputs and expected values. Import updates previously imported cases even when the rule XML is unchanged. Saving tests locally, including clearing them, protects that suite from later imports. The deployment log identifies preserved suites. Packages without tests leave existing suites alone.

```bash
papillon test "$APP_UUID" --junit out.xml > tests.json
```

The command prints JSON and optionally writes JUnit XML from the same run, even when a case fails. Publish the report on failed builds too. Failures, evaluation errors, request errors and file errors give a nonzero exit status. Keep reports private because they can include expected and actual values.

For HTTP clients, append `?format=junit` to the POST URL for XML. Both formats return HTTP 200 for a completed run, including failed cases. For JSON, check `.ok` as below.

```bash
curl -sf -X POST -H "Authorization: Bearer $PAPILLON_API_KEY" -H 'content-type: application/json' -d '{}' \
  https://apps.example.com/suite/api/studio/apps/$APP_UUID/tests | tee tests.json | jq -e .ok
```

The answer lists each rule's cases with `pass`, `fail` (and what was expected) or `error`, plus `passed`, `total` and `ok`. Database changes the rules make are undone.

## Deploy applications

```
papillon key add pipeline --user admin --days 90
papillon deploy inspect app.zip --customization prod.properties
papillon deploy import  app.zip --customization prod.properties
papillon deploy export  <application UUID> -o app.zip
```

Use `--days` or **Expires after (days)** in **API keys** to set a lifetime of 1 to 36500 days. Existing keys and keys created without a lifetime remain valid until revoked. `papillon key list` shows expiry times and marks expired keys. Cleanup removes keys more than 90 days past expiry.

The same API is at `/suite/deployment-management/v2`, with the addresses, headers and fields that Appian documents, so a pipeline written for it needs only a new address and key. `v1` and `v3` addresses also answer.

Each object imports or fails on its own. Unchanged objects are skipped. Import adds application objects and group members without removing local ones. A later export can add objects to an application even when its version UUID stays the same. Direct memberships set in New Group or Admin console stay local. To grant membership here and on import, an administrator can open a group in Workbench, choose **Add subgroup to package** and save. Include the subgroup at the destination. Removing a local assignment does not remove a packaged grant.

To stop packaging a membership, select **Remove subgroup from package** in the Workbench group editor and save. Select **No removal** before saving to cancel. Saving records a `group-change` audit entry, removes the direct membership here and leaves the subgroup itself intact. Check for access through a separate parent relationship, nested groups or rules. Importing the revised definition leaves existing memberships at the destination in place. Use the destination Admin console to remove any earlier grant there.

Tables and missing columns are created, and nothing is ever dropped.

### Review deployments before they run

Set `deploy.review` to `true` in Admin console → Settings to hold every package sent through the deployment API (`/suite/deployment-management/…/deployments`) until an administrator approves it. A held deployment reports `PENDING_REVIEW` to the pipeline that sent it. In **Admin console → Deployments**, another administrator compares it if needed, then chooses **Approve** to import it as it was sent, with its customization file and database scripts, or **Reject**, which the pipeline sees as `REJECTED`. The sender can't review their own deployment. Each request, approval and rejection is in the audit log with the reviewer's note. Packages an administrator imports in Designer aren't held.

### Compare and promote

Set `PAPILLON_URL` and `PAPILLON_API_KEY` for the target. For live transfers set `PAPILLON_FROM_URL` and `PAPILLON_FROM_KEY` for the source too. Use administrator keys on both servers and HTTPS across a network.

```
papillon deploy compare --package app.zip
papillon deploy compare "$APP_UUID"
papillon deploy promote "$APP_UUID" --customization prod.properties
```

The CLI downloads the selected applications or objects into memory. Each server receives only its own key. Comparison sends the ZIP to the target’s admin-only `POST /suite/deployment-management/v2/comparisons` with the same multipart package field as inspection. It compares exported XML, document content and packaged rule test cases by UUID. A local test suite can differ even when import would preserve it. TARGET_ONLY covers additional members of included applications. Partial exports can therefore list omitted members. It excludes data rows, SQL history, secrets and local settings. Formatting changes can count as changes.

Promotion inspects and imports the same export. Inspection errors stop it before import. Check the printed import log for partial failures. Objects present only on the target stay there.

## When something is wrong

| Symptom | Look at |
|---|---|
| A node won't start | `papillon doctor` |
| A process stopped | Admin console > Processes. Fix the cause, then **Try again** continues from that step |
| Emails don't arrive | Admin console > Email. Without `smtp.host` they are held, and **Send all held** releases them once it is set. While the mail server is away, each message is tried for about three days. An address the server refuses doesn't keep the message from the others; the refusal is shown there |
| Someone is locked out | `papillon user reset <name>` |
| Nobody can sign in as administrator | `papillon user add <name> --role admin` on any node |

## Business calendar

Use Admin console > Business calendar to edit Default or create a named calendar. Choose a time zone, working weekdays, one opening and closing time, and holidays by date for each calendar. Default starts with Monday through Friday from 09:00 to 17:00 GMT. Save applies to new requests on every node. The calendar lives in the database and stays local to the environment.

## Start a process from incoming mail

1. Give the process model four parameters. Use Text for `sender`, `subject` and `body`, and Document with **List of these** for `attachments`. Publish the model. The engine starts it directly without opening a start form.
2. Choose a dedicated Papillon account with the User role and permission to use the model; designer and administrator accounts are refused. It starts the processes and owns the uploaded files. Treat all mail as untrusted input: anyone who can email the address starts the process, and the `sender` value is whatever the From header says, which anyone can forge.
3. In **Admin console → Incoming mail**, choose **New mailbox**. Enter the IMAP hostname, implicit TLS port (usually 993), username and password, model and Papillon account. Only literal loopback addresses allow plain IMAP for local tests. The password is encrypted using `secret.key`.
4. Check the contents of INBOX before enabling polling. **Existing mail counts**, including read messages. Use a dedicated inbox. The first From address, decoded subject, plain text body (converted from HTML if needed) and uploaded documents go to the process. Messages and flags stay unchanged.

To use the gateway's checks, add an optional **Any Type** parameter named `authenticationResults`. Enter its **Trusted mail server ID** (`authservId`), for example `mx.example.org`. Do this only if the gateway removes incoming headers claiming its ID and prepends its own results. An ID alone cannot prove who added a header.

Papillon reads the first Authentication-Results header only. A blank setting, missing header or different ID gives all false. The map has Boolean `spf`, `dkim` and `dmarc` pass flags. `fromAuthenticated` requires one From address and a DMARC pass with `header.from` matching its domain. This checks the domain only. Never use it as proof of an individual person's identity. Papillon does no DNS checks of its own.

To take mail only from some people or organisations, list their addresses or domains under **Allowed senders**, one per line. A domain matches addresses at exactly that domain, not its subdomains. Other messages are skipped and noted in the log, and stay in INBOX. With a trusted mail server ID set, a sender only counts when `fromAuthenticated` would be true, because anyone can write any From address. Without one the list only filters honest mail. DMARC vouches for a domain, so a listed address only narrows mail from that domain to honest senders. Skipped messages are not picked up later if you add their sender.

Engine nodes check roughly every 30 seconds, up to ten messages per poll. Choose **Refresh** to see the last result. A message over the size limit, or one the process can't start with, is skipped and noted in the log as a warning (it stays in INBOX). A database or mailbox error stops polling until it's fixed, and the next poll retries the same message. The same goes for an account that is turned off or can no longer open the process model, and a model without the four parameters: mail waits, and the mailbox shows the error. The whole encoded message must fit within `upload.max-mb` and 75 MiB, with up to 256 attachments. A process paused at a step has already started. Retry it under **Processes**.

Disabling polling or changing credentials keeps the last processed IMAP UID. If INBOX changes its UIDVALIDITY, polling stops. Check for previously processed mail before deleting and recreating the connection, which clears the cursor. Restoring an old database backup also restores the old cursor.

## Task emails

New user input steps default to emailing each active assignee with an address, including members of nested groups. Existing steps keep their saved checkbox. Accepting a task sends no mail. Reassignments and returns use the new assignment. Set `server.url` to the public base URL for absolute task links.

People can opt out under Your account > Task emails. Set `tasks.email=false` on every node to disable assignment notifications for the environment. Explicit Send Email steps and escalation messages still run.

## Environment branding

In **Admin console → Branding**, set the name, accent, header and background
colours for Home and sign-in. Upload a PNG or JPEG up to 256 KiB. Use
**Restore defaults** then **Save branding** to clear the overrides.

These settings are public, including the uploaded copy of the logo. They
live in PostgreSQL in `pp_setting` under `branding`, with image bytes in `pp_logo`.
Home and sign-in receive only the SHA-256 hash for the logo. Browsers can cache
`/suite/api/branding/logo/<hash>` for a year. Replacing the logo changes its
address. Removing it cannot recall cached copies. All nodes use changes on
the next page load. Deploying an application leaves them alone. Each site
keeps its own branding.

Upgrading from a version that kept the logo inside the settings moves it to
`pp_logo` when the first new node starts. Stop every old node first: one still
running would show the default logo, and saving branding there undoes the move.

### Two-step sign-in

Under your account menu choose **Two-step sign-in**, enter your local password and scan the QR code in an authenticator app. Enter a six-digit code to activate it, then save the eight single-use recovery codes offline. Setup expires after ten minutes and replaces other sessions on confirmation. Keep clocks synchronized. Papillon accepts a 30-second step either side of the current time and rejects reused steps. The seed is encrypted with secret.key.

In Admin → Sign-in, select the roles that must enroll at next local sign-in. Removing a role leaves existing authenticators active. After verifying someone's identity, use Admin → Users → Reset two-step to sign them out and remove the factor. Required users enroll again. Directory and OpenID sign-ins follow their provider. For Web APIs use an API key instead of Basic authentication for protected accounts.

### Monitor → Response Times

Each server keeps the current hour and five previous hours in memory. The chart and routes cover the node. Dynamic paths are grouped under * and query strings are omitted. The two tables list up to 20 entries each by average duration. Rule times include nested calls and follow the selected application and object permissions. Each hour tracks up to 2,048 distinct rules and 2,048 route groups. Restart clears the data.

## Time zones

Set the environment default in Admin console → Users → Default time zone. Choose a zone when creating or changing a user, or use Time zone in your account menu. Environment default follows subsequent changes. The initial default is GMT. Reload open pages after an administrator changes your zone.

Date and time fields show and accept local wall time. A skipped hour is rejected and a repeated hour uses its first occurrence. Instants remain UTC, including JSON and database values. Dates alone and times alone do not shift. Portal pages use the service account. Business calendars use their own time zones.

### Database scripts in deployments

Only import trusted packages. Scripts run with the database rights of the Papillon server. Review the SQL before importing. Inspection lists pending and skipped files without running SQL or validating its syntax.

Add UTF-8 PostgreSQL files under `databaseScripts/` in the ZIP, for example `databaseScripts/001-invoices.sql` then `databaseScripts/002-index.sql`. Only that top-level folder runs: SQL files anywhere else in the ZIP are ignored. It sorts relative paths lexically, so number them with the same width (`010` comes after `009`, but `10` comes before `9`), then runs additional multipart files listed in `databaseScripts` by numeric `orderId` (each entry has a `fileName` and a distinct order). Files are limited to 16 MiB each.

Use unique names within each application. The key is the application UUID plus the script path, including for separately attached SQL files. Other applications can ship their own `001_init.sql`. A multi-application ZIP uses the sorted set of application UUIDs. For packages with zero or multiple applications you can put a stable UTF-8 identifier in `META-INF/papillon-package-id` (up to 200 bytes). Packages without either an application or an identifier share one unnamed scope. Keep the scope stable across releases to avoid rerunning migrations.

Upgrade all nodes before the next deployment. Schema 5 recovers existing script ownership from saved deployment ZIPs. A missing or unreadable artifact leaves an empty scope and blocks that filename until the archive is restored and `papillon migrate` runs. Inspection reports each script’s scope.

Within a scope, A matching name and SHA-256 skips a file. A changed checksum fails the deployment. Give corrections new names. The scripts commit together before object import, and don't run at all when the package has import errors. A script failure rolls the scripts back and stops the deployment. Leave transaction control out of the SQL. Object failures later do not undo committed migrations. The deployment log and summary show the results. PostgreSQL keeps the original deployment, actor and timestamp in `pp_database_script`. Keep migration sources with your release package, since object exports do not include them.

## OAuth 2 and multipart integrations

In Workbench, open an HTTP connected system. Enter the HTTPS base URL and choose an OAuth method. Set the token URL, client ID, scopes and client secret. The default sends client credentials with HTTP Basic. Choose Request body for providers expecting the credentials in form fields.

- Client credentials uses one grant for this connected system.
- Authorization code uses a separate grant for each acting account. Enter the authorization URL and register the redirect shown in Workbench (`/suite/api/oauth/callback` under the public server URL). Public clients may leave the secret blank. Set `server.url` consistently on all nodes. Give users Viewer access to the connected system. They choose Connected systems → Connect in their account menu. Disconnect drops the local grant. Revoke it at the provider too if necessary.

A separate pool of up to eight connections per node handles cached token lookups and coordinates rotation across nodes. Even during a CSV export, a new lookup sees a committed disconnect. Requests already sent to the provider may still complete. A slow provider can delay another refresh of the same grant. Disconnecting or reconnecting during the call invalidates its result. The original request can still hold a regular connection while waiting.

The code flow uses PKCE. Papillon encrypts tokens and client secrets with `secret.key` and refreshes expired grants when a refresh token is available. Client settings stay in the environment. Re-enter the secret when changing endpoints or client ID. The sign-in method travels in the package. Use the generated customization template for environment settings. Restrict who can edit these objects. Only loopback test providers may use HTTP, with `integrations.allow-local=true`.

In an integration, choose a body method such as POST, select multipart/form-data and add named parts. A Document expression sends the file with its filename and binary bytes if the acting user can download it. Other values become text. Papillon supplies the boundary and limits the request to `upload.max-mb`.

To compute parts, leave the part rows empty and switch Body to expression mode. For example, send a note and an uploaded PDF together.

```
{
  a!httpFormPart(name: "note", contentType: "text/plain", value: ri!note),
  a!httpFormPart(name: "file", contentType: "application/pdf", value: ri!attachment)
}
```

The expression must return at least one part. Parts keep their order and may repeat names. If the integration has any part rows, Papillon uses those rows and skips the Body expression.

### Timing the sample applications

After `cargo build`, run `python3 tools/load_apps.py` with Podman or Docker. An optional argument names a different Papillon binary. The script starts a disposable database and a local node, imports the three packages, loads synthetic data and signs in as a team member, trustee and compliance officer. It opens the page and the record list through the screen API. Each result is the median of ten HTTP requests after two warm-ups, including JSON decoding. This measures server rendering on loopback. Browser paint, concurrent traffic and external services are outside the measurement.

One local comparison used debug builds, PostgreSQL 17 and 3,000 rows each in cm_case, gf_proposal and bc_site. The figures are milliseconds, averaging two medians per build in baseline, candidate, candidate, baseline order. Small differences can be run-to-run noise.

| Application and page | Page before | Page after | Record list before | Record list after |
|---|---:|---:|---:|---:|
| Case Management, Team Cases | 68.64 | 15.18 | 58.06 | 11.33 |
| Common Ground, Overview | 18.52 | 17.87 | 4.50 | 4.37 |
| Building Compliance, Dashboard | 16.38 | 12.39 | 5.61 | 5.39 |

Separate SQL traces across the 72 opens showed 3,348 recursive group lookups replaced by 156 upward membership queries. Profile reads dropped from 84 to 24. Profile reuse ends with each render, so the next save or refresh can see changes.

## Checkup (Health Check)

Open **Admin console → Checkup** or **Health Check** with industry terminology. Refresh to recompute findings. Download JSON saves the snapshot shown. For the same report from a running node, set `PAPILLON_API_KEY` to an administrator key and run `papillon health --json`. Use `--url` or `PAPILLON_URL` to select another trusted server. Keep the key and report private. The endpoint is `GET /suite/api/admin/health`. Plain `papillon health` still checks readiness.

Each finding has a severity, count, object or console link and suggested action. Start with critical failures. Check **Processes** before repairing a stopped instance, then refresh the report. The count describes the named condition. One instance can trigger several findings.

| Check | How to interpret it |
|---|---|
| Design Guidance | Each saved-object finding appears separately. Recommendations are informational. |
| Process data | Review models with 50 or more variables and any list variables, which may grow without a bound. The runtime check counts active or paused instances with at least 1 MiB of process variables measured as JSON text. |
| Workload | Per model, review 100 or more active instances and any active for over 30 days. A paused instance indicates an error. An active instance with no live tokens can indicate a stranded join. |
| Parallel steps | Review dynamic counts and parallel batches of at least 50. Sequential steps are excluded. |
| Retention | Zero for `cleanup.process-days` keeps finished processes indefinitely unless the model overrides it. Review retention requirements before changing it. |
| Response Times | The serving node's top 20 rules and interfaces over six hourly buckets, with a mean of at least 500 ms. Count is calls. Restarting clears samples. |
| Relationships | For both mapped keys, check appdata tables in `pg_stat_user_tables` for a valid, non-partial index with that column first in `pg_index`. Verify actual query plans before adding indexes. |
| Runtime | Check this node's server errors since startup, jobs over a minute late or out of retries, failed or retrying email and nodes missing the 30-second heartbeat. Mail held because SMTP is disabled is excluded. |

These are review thresholds. The report does not change settings, repair processes or create indexes.
