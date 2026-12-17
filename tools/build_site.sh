#!/usr/bin/env bash
# Builds the sample for GitHub Pages into target/pages: the real server and PostgreSQL, running in the visitor's browser.
#   tools/build_site.sh              build it
#   tools/build_site.sh serve        build it, then serve it at http://localhost:8090/papillon/
# Needs Podman or Docker, Node's npm, and Python 3. BASE=/somewhere changes the folder it is served from.
set -euo pipefail
cd "$(dirname "$0")/.."
E=${CONTAINER_ENGINE:-$(command -v podman || command -v docker)} BASE=${BASE:-/papillon} PGLITE=0.6.3 OUT=target/pages
# npm view @electric-sql/pglite@0.6.3 dist.integrity
PGLITE_SHA512='iTCYXXUbH81ZxLZ2A79/pOSpVfPlP2lzxmWSCKTfvI6C6MoXuouHPl/PJwSPbvdq9YzJX+Vqp0SmsmykrUAYOQ=='
# Use npm's cache, but always verify the archive and unpack into a fresh directory.
mkdir -p target
PG=$(mktemp -d target/pglite.XXXXXXXX)
trap 'rm -rf "$PG"' EXIT
(
  cd "$PG"
  npm pack --silent --ignore-scripts --prefer-offline "@electric-sql/pglite@$PGLITE" >/dev/null
  archive="electric-sql-pglite-$PGLITE.tgz"
  actual=$(node -p "require('crypto').createHash('sha512').update(require('fs').readFileSync(process.argv[1])).digest('base64')" "$archive")
  if [ "$actual" != "$PGLITE_SHA512" ]; then echo "PGlite $PGLITE SHA-512 mismatch" >&2; exit 1; fi
  tar xzf "$archive"
)
echo "Building the server for the browser..."
$E run --rm --security-opt label=disable -v "$PWD:/src" -v papillon-wasm-cargo:/usr/local/cargo/registry -w /src docker.io/library/rust:1-trixie sh -c \
  'rustup target add wasm32-wasip1 >/dev/null 2>&1; CARGO_TARGET_DIR=target/site cargo rustc --quiet --locked --release -p papillon-server --lib --crate-type cdylib --target wasm32-wasip1 -- -C link-arg=-zstack-size=16777216'
rm -rf "$OUT"; mkdir -p "$OUT/suite/static" "$OUT/pglite/fs" "$OUT/images"
cp target/site/wasm32-wasip1/release/papillon_server.wasm "$OUT/papillon.wasm"
cp "$PG"/package/dist/{index,initdb,pglite,chunk-*}.js "$PG"/package/dist/{initdb.wasm,pglite.wasm,pglite.data} "$PG/package/LICENSE" "$OUT/pglite/"
cp "$PG"/package/dist/fs/*.js "$OUT/pglite/fs/"
rm -rf "$PG"; trap - EXIT
cp docs/images/*.png "$OUT/images/" 2>/dev/null || true
cp site/{worker,page,sw}.js site/{index.html,site.css} "$OUT/"
cp web/tour.css web/logo.svg "$OUT/suite/static/"; cat web/app.css site/sample.css >"$OUT/suite/static/app.css"
# Papillon's pages expect to be at the top of a site. Put the folder in front of their addresses
for f in web/*.js; do sed -E "s#(['\"\`])/suite#\1$BASE/suite#g" "$f" >"$OUT/suite/static/$(basename "$f")"; done
sed -e "s#\"/suite/static/core.js\"#\"$BASE/page.js\"#" -e "s#\"/suite/#\"$BASE/suite/#g" -e 's#<title>Papillon#<title>Papillon sample#' web/index.html >"$OUT/suite/index.html"
# Pages answers unknown addresses with 404.html, so links into the sample work on a first visit too
cp "$OUT/suite/index.html" "$OUT/404.html"; touch "$OUT/.nojekyll"
echo "Built $OUT ($(du -sh "$OUT" | cut -f1))"
[ "${1:-}" = serve ] && exec python3 tools/serve_site.py "$OUT" "$BASE" "${PORT:-8090}"
exit 0
