# Papillon

A self-hosted low-code platform written in Rust. It reads and writes Appian application packages, so the same application can live in both.

- **Apps**: forms, dashboards, records, tasks and processes, described in the same expression language and XML that Appian exports.
- **Papillon Designer**, laid out like Appian Designer: build them in the browser. Drag components, draw processes, edit expressions with live preview.
- **Operations**: one binary and PostgreSQL. Any number of interchangeable nodes, health checks, metrics, backups, and a deployment API that existing Appian pipelines can call.

Papillon is an independent project. It isn't made or endorsed by Appian Corporation, and "Appian" is their trademark. Papillon contains none of their code, artwork or documentation.

## Try it

You need Podman or Docker.

```
./demo.sh          # start it
./demo.sh stop     # delete everything it made
```

It starts a two-node cluster with a sample application and four people to sign in as. [docs/EVALUATE.md](docs/EVALUATE.md) is a guided tour.

## How complete is it?

This is version 0.1: a working base, not a finished replacement. It has **not been tried against a live Appian environment**, because we don't have one. What is known:

- All 11 real Appian packages we found in public repositories (versions 7.11 to 26.6) import without a failed object, and unchanged objects export byte for byte.
- Importing isn't the same as running. In those packages, 126 of 261 rules and interfaces run with blank inputs. 91 others need objects that their authors didn't publish, and 44 stop for other reasons, including some real gaps.
- `papillon check package.zip` tells you what your own application uses that Papillon is known to lack.

[docs/COMPATIBILITY.md](docs/COMPATIBILITY.md) has the detail, and [docs/TODO.md](docs/TODO.md) lists what is understood but not built.

## Documentation

| | |
|---|---|
| [EVALUATE](docs/EVALUATE.md) | A guided tour, for users, designers and operators |
| [OPERATIONS](docs/OPERATIONS.md) | Install, configure, cluster, upgrade, back up, monitor, deploy |
| [COMPATIBILITY](docs/COMPATIBILITY.md) | What works with Appian packages, how we know, and what we assumed |
| [ARCHITECTURE](docs/ARCHITECTURE.md) | How it works inside |
| [TODO](docs/TODO.md) | What is missing |

## Develop

```
cargo build                  # target/debug/papillon
tests/all.sh                 # every test, including a browser
tests/all.sh quick           # without the browser
```

MIT licensed. See [LICENSE](LICENSE).
