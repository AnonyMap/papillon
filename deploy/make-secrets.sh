#!/bin/sh
# Creates the secrets compose.yaml needs. Existing ones are kept.
set -eu
cd "$(dirname "$0")"
# secrets/ is private to you. The folder inside it is readable, because containers run as another user.
mkdir -p secrets; chmod 700 secrets; mkdir -p secrets/papillon; chmod 755 secrets/papillon
new() { f=secrets/papillon/$1; [ -s "$f" ] || head -c "$2" /dev/urandom | base64 | tr -d '\n' > "$f"; chmod 644 "$f"; }
new db_password 24; new secret_key 32; new admin_password 15
echo "Secrets are in $(pwd)/secrets/papillon. Back up secret_key: without it, stored credentials can't be read."
echo "First sign-in: admin / $(cat secrets/papillon/admin_password)"
