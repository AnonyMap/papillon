#!/usr/bin/env bash
# Runs every test. Needs cargo, Node, Python 3, and Podman or Docker.
#   tests/all.sh            everything
#   tests/all.sh quick      without the browser
#   tests/all.sh site       only the sample for GitHub Pages: build it, then use it in a browser
# "Everything" is these four parts in turn. In copies of the checkout they can also run side by side:
#   tests/all.sh unit | e2e | sso | browser
# COURSE_TERMINOLOGY=industry runs the Kestrel walkthrough with industry labels.
# PAPILLON_CORPUS=folder also reads every Appian export found in that folder.
# DEMO_NAME=x PORT=n run the browser tests on their own demo, beside another checkout's.
set -euo pipefail
cd "$(dirname "$0")/.."
E=${CONTAINER_ENGINE:-$(command -v podman || command -v docker)}
# Runs a setup step without its chatter, but shows what it said when it fails
quiet() { local log; log=$(mktemp); "$@" >"$log" 2>&1 || { local code=$?; cat "$log"; rm -f "$log"; echo "Failed: $*"; return $code; }; rm -f "$log"; }
browser_image() {
  local log
  log=$(mktemp)
  if ! "$E" build -t localhost/papillon-browser-test tests/browser-image >"$log" 2>&1; then
    cat "$log" >&2
    rm -f "$log"
    return 1
  fi
  rm -f "$log"
  mkdir -p target/screenshots
}
if [ "${1:-}" = site ]; then
  tools/build_site.sh; browser_image
  python3 tools/serve_site.py target/pages /papillon "${PORT:-18095}" & trap "kill $!" EXIT
  $E run --rm --network host --security-opt label=disable -v "$PWD/tests:/t:ro" -v "$PWD/target/screenshots:/out" localhost/papillon-browser-test python3 /t/site.py "http://127.0.0.1:${PORT:-18095}/papillon" /out; exit
fi
part=${1:-all}
case $part in all|quick|unit|e2e|sso|browser) ;; *) echo "Unknown part: $part. Use quick, unit, e2e, sso, browser or site, or nothing for everything" >&2; exit 2;; esac
runs() { [[ " $* " == *" $part "* ]]; }
if runs all quick unit; then
if command -v ansible >/dev/null && command -v ansible-playbook >/dev/null && command -v ansible-lint >/dev/null \
   && ansible-galaxy collection list 2>/dev/null | grep -q kubernetes.core && ansible-galaxy collection list 2>/dev/null | grep -q community.postgresql; then
  echo "== Ansible production lint"; tests/ansible.sh lint
else
  echo "Skipping Ansible lint (needs ansible, ansible-lint and the kubernetes.core and community.postgresql collections)"
fi
echo "== Rust tests"; cargo test --workspace --quiet
if python3 -c "import tomllib, yaml" 2>/dev/null; then
  echo "== Assessment tools"; python3 tests/assessment.py
else
  echo "Skipping assessment tools (need Python 3.11+ and PyYAML)"
fi
echo "== Expression editing"; node --test tests/ | grep -E "^. (pass|fail) "
if command -v helm >/dev/null && command -v kubeconform >/dev/null; then
  tests/helm.sh
else
  echo "Skipping chart checks (install helm and kubeconform)"
fi
fi
if runs all quick e2e sso browser; then cargo build --quiet; fi
if runs all quick e2e; then
echo "== End to end"
if command -v openssl >/dev/null; then python3 tests/https-ca.py; fi
echo "== Accounts and audit"; python3 crates/server/tests/security.py
echo "== AI services"; python3 tests/ai.py | grep -v "^ok "
echo "== Damaged requests"; python3 tests/damaged.py
if [ "$part" != quick ]; then browser_image; export PAPILLON_TEST_INTAKE=1; fi
python3 tests/e2e.py
fi
if runs all sso; then
echo "== Single sign-on, with Keycloak and OpenLDAP"; python3 tests/sso.py
fi
if ! runs all browser; then echo "Passed: $part"; exit; fi
echo "== Browser"
if [ "$part" = browser ]; then browser_image; fi
export DEMO_NAME=${DEMO_NAME:-papillon-test} PORT=${PORT:-18095}; export PAPILLON_IMAGE=localhost/$DEMO_NAME; trap './demo.sh stop >/dev/null' EXIT; ./demo.sh stop >/dev/null; quiet ./demo.sh advanced
keys=$($E exec "$DEMO_NAME-a" papillon key list)
if [[ -n "$keys" ]]; then echo "The fresh demo retained an API key after setup"; exit 1; fi
$E run --rm --network host --security-opt label=disable -v "$PWD/tests:/t:ro" -v "$PWD/target/screenshots:/out" localhost/papillon-browser-test python3 /t/browser.py "http://127.0.0.1:$PORT" /out
echo "== Kestrel course labs"
# Give the import target its own database and demo name. Avoid neighboring test ports.
course_target="$DEMO_NAME-course-$$"
course_port=$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1])')
trap 'DEMO_NAME="$course_target" ./demo.sh stop >/dev/null; ./demo.sh stop >/dev/null' EXIT
DEMO_NAME="$course_target" PORT="$course_port" quiet ./demo.sh
$E exec "$course_target-a" papillon starter install >/dev/null
course_args=()
if [[ "${COURSE_TERMINOLOGY:-}" == industry ]]; then course_args+=(--industry); fi
$E exec "$DEMO_NAME-a" papillon starter install >/dev/null
$E run --rm --network host --security-opt label=disable -v "$PWD/tests:/t:ro" \
  -v "$PWD/examples/kestrel-deploy.sh:/examples/kestrel-deploy.sh:ro" -v "$PWD/docs/COURSE-LABS.md:/guide.md:ro" \
  localhost/papillon-browser-test python3 /t/course.py "http://127.0.0.1:$PORT" /guide.md "http://127.0.0.1:$course_port" "${course_args[@]}"
progress=$($E exec "$course_target-a" papillon starter check --all)
if [[ $(grep -c '^Lab [0-9]* · Done ·' <<<"$progress") != 10 ]]; then echo "$progress"; exit 1; fi
python3 tests/course.py --operations "http://127.0.0.1:$PORT" "$E" "$DEMO_NAME"
echo "All passed. Screenshots are in target/screenshots."
