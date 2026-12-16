#!/usr/bin/env bash
# Check the committed dependency versions without installing tools on the host.
set -euo pipefail
cd "$(dirname "$0")/.."
E=${CONTAINER_ENGINE:-$(command -v podman || command -v docker)}
exec "$E" run --rm --security-opt label=disable \
  -v "$PWD/Cargo.lock:/src/Cargo.lock:ro" -w /src \
  -v papillon-audit:/audit -e CARGO_HOME=/audit docker.io/library/rust:1-trixie \
  sh -ec 'cargo install --locked --version 0.23.0 cargo-audit
          export PATH=/audit/bin:$PATH
          exec cargo audit --file Cargo.lock'
