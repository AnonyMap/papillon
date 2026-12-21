<div align="center">
<img src="web/logo.svg" alt="" width="84">

# Papillon

**A self-hosted low-code platform that reads and writes Appian application packages.**<br>
One Rust program and PostgreSQL. MIT licensed.

[**Try it in your browser**](https://anonymap.github.io/papillon/) · [Quick start](#quick-start) · [Documentation](#documentation) · [What's missing](docs/TODO.md)

[![License: MIT](https://img.shields.io/badge/license-MIT-c2540a)](LICENSE)
![Version 0.1](https://img.shields.io/badge/version-0.1-3d5a99)
![Rust](https://img.shields.io/badge/Rust-2021-1c1a27?logo=rust)
![PostgreSQL 17](https://img.shields.io/badge/PostgreSQL-17-3d5a99?logo=postgresql&logoColor=white)

</div>

[![The interface editor: components on the left, a form in the middle, its settings on the right](docs/images/interface.png)](https://anonymap.github.io/papillon/suite/design?as=dee)

Papillon runs business applications made of forms, records, tasks and processes. You build them in the browser, in the same expression language and XML that Appian exports, so an application can move between the two.

> **Built with AI**<br>
> I used AI coding assistants, including Claude and Codex, to write much of Papillon's code and tests.

> [!IMPORTANT]
> This is version 0.1: a working base, not a finished replacement. It has **not been tried against a live Appian environment**, because we don't have one. [How complete is it?](#how-complete-is-it) says what is known.

## Try it without installing anything

**[anonymap.github.io/papillon](https://anonymap.github.io/papillon/)** is the real server and a real PostgreSQL, both compiled to WebAssembly and running inside your browser tab. Build screens, draw processes and approve requests as four different people, or try [Building Compliance](docs/COMPLIANCE.md) as its inspectors, engineers and site managers. What you change stays in your browser. Only email and calls to other systems are off.

## What it does

| | |
|---|---|
| **Papillon Workbench (Designer)** | Laid out like Appian Designer. Drag-and-drop interfaces, a process modeler, record types, decision tables, sites, integrations, Web APIs, expression rules with saved test cases. Every edit has a live preview, versions and undo. |
| **Applications** | Sites with your branding, dashboards, charts, record lists and views, tasks and forms. They work on a phone. |
| **Processes** | User tasks, gateways, timers, subprocesses and record writes. Running processes survive restarts. One that fails stops at that step, and continues when someone has fixed the cause. |
| **AI** | AI Abilities, like Appian's: a prompt built from rule inputs, an answer in named fields, PDFs, pictures and Word files as input. Run by Amazon Bedrock (GovCloud included, signed with the platform's AWS role), the Anthropic API or a model you host. Guide drafts and explains expressions in Workbench. Off until an administrator turns it on, limited per person and audited. |
| **Plug-ins** | Built-in versions of popular AppMarket plug-ins (People Functions, Content Tools, Excel Tools and more), and component plug-ins in an isolated frame. |
| **Packages** | Imports Appian ZIP packages and exports them again. Objects you didn't change come back byte for byte. |
| **Deployment** | Inspect, import and export from the command line, or through an API with the addresses and fields that Appian documents. |
| **Sign-in** | Single sign-on through OpenID Connect (Entra ID, Okta, Google, Keycloak…), SAML 2.0 and LDAP directories, with authentication groups, accounts created on first sign-in, and groups kept in step. Password lockout and idle timeouts. |
| **Operations** | Any number of interchangeable nodes, rolling restarts, health checks, Prometheus metrics, audit logs, backup and restore. |

<table>
<tr>
<td width="50%"><img src="docs/images/process.png" alt="The process modeler"><br><sub>Process modeler</sub></td>
<td width="50%"><img src="docs/images/build.png" alt="The objects in an application"><br><sub>The objects in an application</sub></td>
</tr>
<tr>
<td><img src="docs/images/record.png" alt="A record type’s overview"><br><sub>A record type</sub></td>
<td><img src="docs/images/app.png" alt="The sample application’s dashboard"><br><sub>What people see</sub></td>
</tr>
</table>

## Quick start

Learning low-code development? [Build Wheel Desk in the course labs](docs/COURSE-LABS.md) using an original bicycle fleet, repair shop and three crew accounts. On a configured training node, `papillon starter install` loads the application and data together. The guide includes the demo command.

You need Python 3 and either [Podman](https://podman.io) or Docker. The first build takes a few minutes.

```sh
git clone https://github.com/AnonyMap/papillon && cd papillon
./demo.sh            # the simple demo, at http://localhost:8080
./demo.sh advanced   # the simple demo plus Building Compliance, a much larger application
./demo.sh stop       # delete everything it made
```

It starts PostgreSQL, two nodes and a load balancer, with Equipment Requests, [Case Management](docs/CASES.md), [Common Ground](docs/EVALUATE.md#common-ground--neighborhood-grants), [Northline](docs/EVALUATE.md#northline--service-status), [Pressroom](docs/EVALUATE.md#pressroom--print-shop-board), Ledger Lane, Dispatch, [Night Orchard](docs/EVALUATE.md#night-orchard--summer-passes) and [Tideworks](docs/EVALUATE.md#tideworks--harbor-operations). The landing page links each showcase and the [Field Desk tutorial](docs/TUTORIAL.md). The demo password is `papillon-demo`.

`./demo.sh advanced` adds [Building Compliance](docs/COMPLIANCE.md): inspections of the safety equipment in six buildings, findings with deadlines set by their severity, structural and fire reviews that run at once, corrective actions that go back and forth until they're accepted, and certificates. Site managers see only their own buildings. It comes with seven more people and a year and a half of history. It can be added to a running simple demo.

| Sign in as | To see |
|---|---|
| `ana` | The application, as someone who asks for equipment |
| `ben` | The application, as an approver |
| `dee` | Workbench |
| `jo`, `lou`, `val` | Score a [public proposal](http://localhost:8080/suite/portal/fund), review its budget and award a grant |
| `admin` | Everything, including [Case Management](http://localhost:8080/suite/sites/cases) and the admin console |

[docs/EVALUATE.md](docs/EVALUATE.md) is a guided tour. The demo is for trying things out. Its password and key are public, so don't put it on a network.

## Install it for real

**Containers**, with two nodes behind HAProxy and generated secrets:

```sh
cd deploy && ./make-secrets.sh && podman compose up -d --build
```

**A server**, with a stable Rust toolchain and an existing PostgreSQL:

```sh
cargo build --release      # target/release/papillon
papillon configure         # asks for the database, writes the configuration
papillon doctor            # says what is wrong, if anything
papillon migrate
papillon user add admin --role admin
papillon start
```

**High availability, with dev, test and production**, two ways. Cloud engineers can start with the one-page [quick start](docs/CLOUD.md).

| | What you get | Rehearsed by |
|---|---|---|
| [Kubernetes](docs/KUBERNETES.md) | A Helm chart with web and engine roles, an environment file each for dev, test and prod, CloudNativePG or a managed database, NetworkPolicy, Istio and Big Bang settings, Argo CD and Flux examples | `tests/kubernetes-envs.sh [cnpg]` on kind: promotion through all three, upgrade under traffic, pod and database-primary loss |
| [Ansible](docs/ANSIBLE.md) | Playbooks for VMs on Debian 13 or RHEL 9: HAProxy pair with a floating address, PostgreSQL primary and standby, rolling upgrades, fenced failover, backups, offline (air-gapped) installs | `tests/ansible.sh containers` on Debian and `EL=rocky` on Rocky Linux 9: install, failover, rejoin, upgrade under traffic |

For DoD identity (CAC sign-in through the enterprise IdP, SCIM provisioning, the sign-in notice) see [ICAM](docs/ICAM.md). For an authorization to operate, see [AUTHORIZATION](docs/AUTHORIZATION.md).

Settings come from files or from environment variables such as `PAPILLON_DB_HOST`, and `papillon settings` lists them all. Read [Before real use](docs/OPERATIONS.md#before-real-use) first: you need TLS in front, and PostgreSQL TLS is off by default.

## Move applications

```sh
papillon check app.zip                       # what it contains, and what Papillon can't run yet. Needs no server
papillon key add pipeline --user admin       # an API key for your pipeline
papillon deploy inspect app.zip --customization prod.properties
papillon deploy import  app.zip --customization prod.properties
papillon deploy export  <application UUID> -o app.zip
```

Each object imports or fails on its own. Tables and missing columns are created, and nothing is ever dropped. [More about deploying](docs/OPERATIONS.md#deploy-applications).

## How complete is it?

| Question | What we know |
|---|---|
| Do Appian packages import? | All 11 that we found in public repositories do, from versions 7.11 to 26.6, without a failed object. |
| Do they run? | Partly. Of 261 rules and interfaces in those packages, 126 run with blank inputs. 91 others need objects that their authors didn't publish, and 44 stop for other reasons, including real gaps. |
| Does Appian accept what Papillon exports? | Not tested. Inspect the package there before you import it. |
| Will my application work? | `papillon check app.zip` lists what it uses that Papillon is known to lack. |

[COMPATIBILITY](docs/COMPATIBILITY.md) has the evidence and assumptions, and [TODO](docs/TODO.md) lists what is understood but not built.

## How it fits together

```mermaid
flowchart LR
  P([People]) --> L[TLS proxy or<br>load balancer]
  C([Pipelines]) --> L
  L --> A[papillon node]
  L --> B[papillon node]
  A --> D[(PostgreSQL)]
  B --> D
```

All state is in PostgreSQL, so any node can answer any request and you can lose one at any time. The same program serves pages, runs processes and timers, and is the command line.

| Folder | Holds |
|---|---|
| `crates/expr` | The expression language |
| `crates/package` | Packages and object XML |
| `crates/process` | Process models and the engine that runs them |
| `crates/server` | HTTP, database, records, security, command line |
| `crates/pglite` | Lets the server use a PostgreSQL in the same browser tab, for the sample |
| `web` | Workbench and applications: plain JavaScript, no build step |
| `site` | The sample on GitHub Pages |
| `deploy`, `examples`, `tests`, `tools` | Container and service files, the sample application, tests, build scripts |

## Documentation

| | |
|---|---|
| [TERMS](docs/TERMS.md) | Switch between Papillon and industry product names |
| [TUTORIAL](docs/TUTORIAL.md) | Build a field notebook in Workbench in 30 minutes |
| [EVALUATE](docs/EVALUATE.md) | A guided tour, for users, designers and operators |
| [OPERATIONS](docs/OPERATIONS.md) | Install, configure, cluster, upgrade, back up, monitor, deploy |
| [SSO](docs/SSO.md) | Single sign-on, provisioning and roles from your identity provider |
| [CLOUD](docs/CLOUD.md) | Quick start for cloud engineers: pick Kubernetes or VMs, deploy dev, test and prod |
| [KUBERNETES](docs/KUBERNETES.md) | Helm chart, dev/test/prod environments, database failover, GitOps |
| [ANSIBLE](docs/ANSIBLE.md) | VM playbooks: HA install, upgrades, failover, backups, air-gapped installs |
| [AI](docs/AI.md) | AI Abilities: Anthropic, Amazon Bedrock or a self-hosted model, what is sent and what is logged |
| [ICAM](docs/ICAM.md) | DAF and DoD ICAM: CAC sign-in, automated provisioning, the sign-in notice |
| [Data modelling](docs/DATA.md) | Relationships, many-to-many, views, indexes and large tables |
| [Courses](docs/COURSES.md) | Doing Appian's Associate, Senior and Lead developer exercises in Papillon, topic by topic |
| [Authorization](docs/AUTHORIZATION.md) | For AOs and assessors: DoD IL2/4/5 and FedRAMP Moderate deployments, NIST 800-53 control statements, SBOM, OSCAL and checklist evidence |
| [COMPATIBILITY](docs/COMPATIBILITY.md) | What works with Appian packages, how we know, and what we assumed |
| [ARCHITECTURE](docs/ARCHITECTURE.md) | How it works inside |
| [TODO](docs/TODO.md) | What is missing |

## Develop

```sh
cargo build                     # target/debug/papillon
tests/all.sh                    # every test, including a browser
tests/all.sh quick              # without the browser
tools/audit.sh                  # check Cargo.lock against RustSec advisories
tools/build_site.sh serve       # the browser sample, at http://localhost:8090/papillon/
tests/all.sh site               # build the browser sample and test it
```

The audit needs network access and Podman or Docker. It mounts only `Cargo.lock` read-only, caches `cargo-audit` in the `papillon-audit` volume and returns a nonzero status for vulnerabilities.

The tests need Rust, Node, Python 3, openssl, xmlsec1 and Podman or Docker.
The IMAP fixture installs Hoodiecrow in a disposable Node container with host networking.
To run just the mail server locally, install `hoodiecrow-imap@2.1.0` in a temporary directory and run
`IMAP_LOCAL=1 NODE_PATH=/path/to/that/directory/node_modules tests/all.sh quick`.
PostgreSQL still uses the test database container.

**Contributions are welcome.** [TODO](docs/TODO.md) is a good place to find something to do. The most useful help is trying a real package and [opening an issue](https://github.com/AnonyMap/papillon/issues) with what `papillon check` says. Remove anything confidential first, and please don't send Appian's own code, artwork or documentation.

**Found a security problem?** Please don't put the details in a public issue. Open one that says only that you have something to report.

## License

[MIT](LICENSE). The browser sample also ships [PGlite](https://pglite.dev), which is under Apache 2.0.

Papillon is an independent project. It isn't made or endorsed by Appian Corporation, and "Appian" is their trademark. Papillon contains none of their code, artwork or documentation.
