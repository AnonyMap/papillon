#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
image=${PAPILLON_IMAGE:-localhost/papillon-ubi}
# EL_BASE=rocky builds on Rocky Linux 9 instead, the same packages without Red Hat's registry
args=()
if [[ ${EL_BASE:-} == rocky ]]; then args=(--build-arg BUILD_BASE=docker.io/rockylinux/rockylinux:9-ubi --build-arg RUNTIME_BASE=docker.io/rockylinux/rockylinux:9-minimal); fi
podman build --format docker "${args[@]}" -f deploy/Containerfile.ubi -t "$image" .
podman run --rm --read-only --cap-drop=all --network=none \
    --tmpfs /var/lib/papillon:rw,uid=10001,gid=10001,mode=0700 \
    --tmpfs /tmp:rw,nosuid,nodev,noexec --entrypoint /bin/sh "$image" -ec '
    test "$UID" = 10001
    test ! -w /usr/local/bin
    test -w "$PAPILLON_HOME"
    test -r /usr/share/papillon/examples/equipment-requests.zip
    xmlsec1 --version
    for cmd in pg_dump pg_restore psql; do
        case "$("$cmd" --version)" in *" 17."*) ;; *) exit 1 ;; esac
    done
    papillon configure --unattended --set db.host=localhost
'
