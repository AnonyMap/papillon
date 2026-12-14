#!/usr/bin/env bash
# Builds the sample, tests it in a browser, and publishes it to GitHub Pages (the gh-pages branch).
set -euo pipefail
cd "$(dirname "$0")/.."
tests/all.sh site
T=$(mktemp -d); trap 'git worktree remove --force "$T/w" 2>/dev/null || true; git branch -qD gh-pages-new 2>/dev/null || true; rm -rf "$T"' EXIT
if git fetch -q origin gh-pages 2>/dev/null; then git worktree add -q --detach "$T/w" FETCH_HEAD; else git worktree add -q --detach "$T/w"; git -C "$T/w" checkout -q --orphan gh-pages-new; fi
git -C "$T/w" rm -rqf . ; cp -r target/pages/. "$T/w/"; git -C "$T/w" add -A
git -C "$T/w" diff --cached --quiet && { echo "Nothing changed."; exit; }
git -C "$T/w" commit -qm "Sample built from $(git rev-parse --short HEAD)"
git -C "$T/w" push -q origin HEAD:gh-pages
echo "Published. GitHub takes a minute or two to show it."
