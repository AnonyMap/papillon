#!/usr/bin/env bash
# Runs every test. Needs cargo, Node, Python 3, and Podman or Docker.
#   tests/all.sh            everything
#   tests/all.sh quick      without the browser
# PAPILLON_CORPUS=folder also reads every Appian export found in that folder.
set -euo pipefail
cd "$(dirname "$0")/.."
E=${CONTAINER_ENGINE:-$(command -v podman || command -v docker)}
echo "== Rust tests"; cargo test --workspace --quiet
echo "== Expression editing"; node --test tests/ | grep -E "^. (pass|fail) "
echo "== End to end"; cargo build --quiet; python3 tests/e2e.py
[ "${1:-}" = quick ] && exit
echo "== Browser"
export DEMO_NAME=papillon-test PORT=${PORT:-18095}; trap './demo.sh stop >/dev/null' EXIT; ./demo.sh stop >/dev/null; ./demo.sh >/dev/null
printf 'FROM mcr.microsoft.com/playwright/python:v1.55.0-noble\nRUN pip install -q --break-system-packages playwright==1.55.0\n' | $E build -q -t localhost/papillon-browser-test - >/dev/null 2>&1
mkdir -p target/screenshots
$E run --rm --network host --security-opt label=disable -v "$PWD/tests:/t:ro" -v "$PWD/target/screenshots:/out" localhost/papillon-browser-test python3 /t/browser.py "http://127.0.0.1:$PORT" /out
echo "All passed. Screenshots are in target/screenshots."
