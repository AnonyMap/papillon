#!/usr/bin/env bash
# Run from the repository root on the staging machine. See docs/ANSIBLE.md.
set -euo pipefail
umask 077
out=${1:-papillon-offline.tar.gz}
image=${PAPILLON_IMAGE:-localhost/papillon}
binary=${PAPILLON_BINARY:-target/release/papillon}
chart=${PAPILLON_CHART:-deploy/helm/papillon}
[[ $# -le 1 && ! -e $out && ! -L $out ]] || { echo "Provide a new output path" >&2; exit 2; }
[[ -x $binary && -f $chart/Chart.yaml ]] || { echo "Need executable $binary and $chart/Chart.yaml" >&2; exit 1; }
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
root=$work/papillon-offline
mkdir -p "$root/collections" "$root/chart"
install -m755 "$binary" "$root/papillon"
# Never include untracked vault files or local edits to example inventories.
# The playbooks come from HEAD and the binary, image and chart from the working tree: they must agree
[ -z "$(git status --porcelain)" ] || { echo "Commit or stash your changes first, so every part of the bundle is from one commit" >&2; exit 1; }
git archive HEAD deploy/ansible deploy/papillon.service docs/ANSIBLE.md | tar -x -C "$root"
helm package "$chart" -d "$root/chart"
ansible-galaxy collection list --format json > "$work/list.json"
python3 - "$work/list.json" "$root/collections/ansible_collections" <<'PY'
import json
from pathlib import Path
import shutil
import sys

installed = json.loads(Path(sys.argv[1]).read_text())
pending = ['ansible.posix', 'community.general', 'community.postgresql', 'kubernetes.core']
seen = set()
while pending:
    name = pending.pop()
    if name in seen:
        continue
    seen.add(name)
    parts = name.split('.')
    base = next((Path(d) for d, entries in installed.items() if name in entries), None)
    if base is None:
        raise SystemExit(f'Missing collection {name}')
    src = base.joinpath(*parts)
    info = json.loads((src / 'MANIFEST.json').read_text())['collection_info']
    print(name, info['version'])
    pending.extend(info['dependencies'])
    shutil.copytree(src, Path(sys.argv[2]).joinpath(*parts),
                    ignore=shutil.ignore_patterns('__pycache__', '*.pyc', '.git'))
PY
podman save --output "$root/image.tar" "$image"
test -s "$root/image.tar"
(
    cd "$root"
    find . -type f ! -path ./SHA256SUMS -print0 | LC_ALL=C sort -z | xargs -0 sha256sum > SHA256SUMS
)
tar -czf "$work/bundle.tar.gz" -C "$work" papillon-offline
mv "$work/bundle.tar.gz" "$out"
sha256sum "$out"
