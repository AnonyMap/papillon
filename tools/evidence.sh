#!/usr/bin/env bash
# Collect source and local assessment evidence without changing the deployment.
set -euo pipefail
cd "$(dirname "$0")/.."
umask 077
controls=${1:-docs/compliance/controls.yaml}
binary=${PAPILLON_BINARY:-target/release/papillon}
if [[ -z "${PAPILLON_BINARY:-}" && ! -f "$binary" ]] && command -v papillon >/dev/null; then
    binary=$(command -v papillon)
fi
root=target/evidence
mkdir -p "$root"
work=$(mktemp -d "$root/.building.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
failed=0
status() { echo "$*" | tee -a "$work/status.txt" >&2; }

date -u +%FT%TZ >"$work/collected.txt"
if git rev-parse HEAD >"$work/commit.txt" 2>/dev/null; then
    git status --short >"$work/working-tree.txt"
else
    echo "Not a Git checkout" | tee "$work/commit.txt" >"$work/working-tree.txt"
    status "No commit recorded (run from the release's Git checkout)"
    failed=1
fi
cp "$controls" "$work/controls.yaml"
cp docs/compliance/asd-stig.yaml "$work/asd-stig.yaml"
python3 tools/oscal.py "$work/controls.yaml" --markdown "$work/controls.md" >"$work/papillon-component.json"
python3 tools/stig_checklist.py "$work/asd-stig.yaml" >"$work/asd.cklb"
if ! python3 tools/sbom.py >"$work/sbom.json" 2>"$work/metadata.log"; then
    cat "$work/metadata.log" >&2
    exit 1
fi
if [[ -s "$work/metadata.log" ]]; then status "Check offline license coverage in metadata.log"; fi
python3 - "$work/sbom.json" >"$work/licenses.txt" <<'PY'
from collections import Counter
import json, sys
with open(sys.argv[1]) as f:
    crates = [c for c in json.load(f)["components"] if c["bom-ref"].startswith("pkg:cargo/")]
counts = Counter(c["licenses"][0]["expression"] if c.get("licenses") else "UNKNOWN" for c in crates)
print("Cargo.lock packages grouped by declared license")
for license, count in sorted(counts.items()):
    print(count, license)
PY

# Preserve findings even when a tool returns nonzero. Never label a failed run a pass.
report() {
    local file=$1 code=0
    shift
    "$@" >"$work/$file" 2>"$work/$file.stderr" || code=$?
    if [[ "$file" == *.json ]] && ! python3 -m json.tool "$work/$file" >/dev/null 2>&1; then
        mv "$work/$file" "$work/$file.invalid"
        status "$file invalid JSON"
        failed=1
    fi
    status "$* exited $code"
    if (( code != 0 )); then failed=1; fi
}

if command -v cargo-audit >/dev/null; then
    report audit.json cargo audit --json --no-fetch
    # An old advisory database finds nothing new, so say how old it is
    python3 - "$work/audit.json" <<'PY' | tee -a "$work/status.txt" >&2
import json, sys
try:
    with open(sys.argv[1]) as f: db = json.load(f).get("database", {})
except (OSError, ValueError): db = {}
print("Advisory database:", db.get("last-updated") or "date unknown", db.get("last-commit") or "")
PY
else
    status "Skipped cargo audit (cargo-audit missing)"
    failed=1
fi
if [[ -f "$binary" ]]; then
    if [[ "$binary" != */* ]]; then binary="./$binary"; fi
    # Only the file name, so the evidence doesn't carry this machine's paths
    (cd "$(dirname "$binary")" && sha256sum -- "$(basename "$binary")") >"$work/binary.sha256"
    if [[ -x "$binary" ]] && "$binary" security check --help 2>&1 | grep -F -- '--json' >/dev/null; then
        report security.json "$binary" security check --json
    else
        status "Skipped security check (no executable with JSON support)"
    fi
else
    status "Skipped binary hash and security check ($binary missing)"
fi
report tests.log cargo test --locked --offline --workspace --quiet
{
    echo "cargo test --locked --offline --workspace --quiet"
    grep '^test result:' "$work/tests.log" || echo "No Rust test summaries. Check tests.log and tests.log.stderr."
} >"$work/tests.txt"
if [[ -n "${TEST_LOG:-}" ]]; then
    cp "$TEST_LOG" "$work/supplied-tests.log"
    status "Additional test log supplied by operator"
fi
(cd "$work" && sha256sum -- * > .sums)
mv "$work/.sums" "$work/SHA256SUMS"
out="$root/$(date -u +%F)"
if [[ -e "$out" ]]; then out="$out-${work##*.}"; fi
mv -T "$work" "$out"
trap - EXIT
echo "$out"
exit "$failed"
