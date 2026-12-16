#!/usr/bin/env bash
# Static checks by default. Pass "containers" for the disposable systemd cluster.
set -euo pipefail
cd "$(dirname "$0")/.."
root=$PWD
mkdir -p target
work=$(mktemp -d "$root/target/ansible.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
export ANSIBLE_HOME="$work/home" ANSIBLE_LOCAL_TEMP="$work/tmp"
# Homebrew runs ansible-lint in a different venv from the Ansible distribution.
lib=$(ansible --version | sed -n 's|.*module location = \(.*\)/ansible$|\1|p')
export ANSIBLE_COLLECTIONS_PATH="${ANSIBLE_COLLECTIONS_PATH:-$HOME/.ansible/collections:/usr/share/ansible/collections}:$lib"
cd deploy/ansible
ansible-lint --offline --profile production .
if [[ ${1:-} == lint ]]; then exit; fi
for play in *.yml; do
    ansible-playbook --syntax-check -i inventories/prod.yml "$play"
done
for play in failover rejoin; do
    if ansible-playbook -i inventories/dev.yml "$play.yml" > "$work/pair.log" 2>&1; then
        echo "$play unexpectedly accepted an inventory without a replica" >&2
        exit 1
    fi
    grep -F "groups.get('standby'" "$work/pair.log" || { cat "$work/pair.log"; exit 1; }
done
monitoring=(ansible-playbook -e "ansible_remote_tmp=$work/remote")
"${monitoring[@]}" -i inventories/prod.yml monitoring.yml -e "prometheus_output=$work/jobs.yml" -e papillon_prometheus_source=10.42.3.50
for target in 21:8080 22:8080 31:8080 32:8080 11:8405 12:8405; do
    grep -F "10.42.3.$target" "$work/jobs.yml"
done
if command -v promtool >/dev/null; then promtool check config "$work/jobs.yml"; fi
"${monitoring[@]}" -i inventories/dev.yml monitoring.yml -e "prometheus_output=$work/jobs.yml"
[[ $(grep -c 'targets:' "$work/jobs.yml") == 3 ]]
if grep -q '8405' "$work/jobs.yml"; then exit 1; fi
if [[ ${1:-} != containers ]]; then exit; fi

prefix="pp-${work##*.}"
prefix=${prefix,,}
hosts=()
cleanup() {
    status=$?
    if [[ $status != 0 ]]; then
        for host in "${hosts[@]}"; do
            [[ $host == *-build ]] && continue
            echo "== $host" >&2; podman exec "$host" journalctl -u papillon -u postgresql -u papillon-db --no-pager -n 25 >&2 2>/dev/null || true
        done
    fi
    if [[ -n ${KEEP:-} ]]; then echo "Left running: ${hosts[*]}" >&2; return; fi
    for host in "${hosts[@]}"; do podman rm -f "$host" >/dev/null || true; done
    podman network rm "$prefix" >/dev/null || true
    rm -rf "$work"
}
podman network create "$prefix" >/dev/null
trap cleanup EXIT
# EL=rocky runs the same test on Rocky Linux 9 hosts, standing in for RHEL 9, with a binary built there
if [[ ${EL:-} == rocky ]]; then
    podman build -q --target build --build-arg BUILD_BASE=docker.io/rockylinux/rockylinux:9-ubi -f "$root/deploy/Containerfile.ubi" -t localhost/papillon-ansible-build-el "$root"
    build_image=localhost/papillon-ansible-build-el host_image=localhost/papillon-ansible-host-el
    host_base='FROM docker.io/rockylinux/rockylinux:9
RUN dnf -y install systemd python3 sudo acl ca-certificates procps-ng && dnf clean all
# Hosts come with PGDG 17 configured, as ANSIBLE.md asks (an internal mirror in production)
RUN dnf -y install https://download.postgresql.org/pub/repos/yum/reporpms/EL-9-x86_64/pgdg-redhat-repo-latest.noarch.rpm && dnf -qy module disable postgresql && dnf clean all'
else
    podman build -q --target build -f "$root/deploy/Containerfile" -t localhost/papillon-ansible-build "$root"
    build_image=localhost/papillon-ansible-build host_image=localhost/papillon-ansible-host
    host_base='FROM docker.io/library/debian:trixie
RUN apt-get update && apt-get install -y systemd systemd-sysv python3 python3-apt sudo acl ca-certificates'
fi
podman build -q -t "$host_image" -f - "$work" <<IMAGE
$host_base
# Rootless containers can't make the mount namespaces the unit's sandboxing asks for (exit 226/NAMESPACE).
# Real VMs keep it; only these test hosts turn it off.
RUN mkdir -p /etc/systemd/system/papillon.service.d && printf '[Service]\\nProtectSystem=no\\nProtectHome=no\\nPrivateTmp=no\\nPrivateDevices=no\\nProtectKernelTunables=no\\nProtectControlGroups=no\\n' > /etc/systemd/system/papillon.service.d/zz-container-test.conf
CMD ["/sbin/init"]
IMAGE
podman create --name "$prefix-build" "$build_image" /bin/true >/dev/null
hosts+=("$prefix-build")
podman cp "$prefix-build:/src/target/release/papillon" "$work/papillon"
cat > "$work/hosts.yml" <<YAML
---
all:
  vars:
    ansible_connection: containers.podman.podman
    ansible_user: root
    ansible_python_interpreter: /usr/bin/python3
    ansible_podman_mount_detection: false
    papillon_binary: $work/papillon
    papillon_url: http://localhost:8080
    papillon_settings:
      ai.provider: openai
      ai.url: http://127.0.0.1:9/v1
      ai.model: "test \"model\" 100%"
      ai.fallbacks: false
    papillon_secrets:
      ai.api-key: not-a-real-key
YAML
if [[ ${EL:-} == rocky ]]; then
    # No SELinux or firewall inside containers: tasks/el.yml skips only those
    printf '    papillon_container_test: true\n    papillon_edge_cidr: 0.0.0.0/0\n' >> "$work/hosts.yml"
fi
cat >> "$work/hosts.yml" <<YAML
  hosts:
YAML
for node in db1 db2 web1 web2 worker1 worker2 lb1; do
    name="$prefix-$node"
    ports=()
    if [[ $node == lb1 ]]; then ports=(-p 127.0.0.1::8080); fi
    # systemd applies the unit's sandboxing, which needs CAP_SYS_ADMIN inside a rootless container
    podman run -d --systemd=always --cap-add SYS_ADMIN --network "$prefix" --name "$name" "${ports[@]}" "$host_image" >/dev/null
    hosts+=("$name")
    ip=$(podman inspect -f '{{range .NetworkSettings.Networks}}{{.IPAddress}}{{end}}' "$name")
    [[ -n $ip ]]
    printf '    %s:\n      ansible_host: %s\n      papillon_address: %s\n' "$node" "$name" "$ip" >> "$work/hosts.yml"
done
printf '  children:\n    engine:\n      hosts:\n        worker2: {}\n' >> "$work/hosts.yml"
openssl rand -hex 24 > "$work/pass"
for key in secret_key db_password replication_password admin_password; do
    printf 'vault_%s: "%s"\n' "$key" "$(openssl rand -hex 32)"
done | ansible-vault encrypt --vault-password-file "$work/pass" --output "$work/vault" -
play=(ansible-playbook -i inventories/test.yml -i "$work/hosts.yml" --vault-password-file "$work/pass" -e "@$work/vault")
"${play[@]}" site.yml
# Other settings and secrets reach the service, quoted, with the secret only in its file
podman exec "$prefix-web1" systemctl show papillon -p Environment --value | grep -q 'PAPILLON_AI_FALLBACKS=false' || { echo "papillon_settings didn't reach the service" >&2; exit 1; }
podman exec "$prefix-web1" sh -c 'test "$(stat -c %a /etc/papillon/setting-ai.api-key)" = 400 && ! grep -rq not-a-real-key /etc/systemd/system/papillon.service.d' || { echo "papillon_secrets isn't kept apart" >&2; exit 1; }
podman exec "$prefix-web1" systemctl is-active -q papillon || { echo "a node with AI settings didn't start" >&2; exit 1; }
"${play[@]}" backup.yml -e backup_id=smoke
invocation() { podman exec "$prefix-$1" systemctl show papillon -p InvocationID --value; }
if "${play[@]}" restore.yml -e backup_id=smoke -e papillon_env=prod > "$work/env.log" 2>&1; then exit 1; fi
grep -F 'Backup environment differs' "$work/env.log"
declare -A before
for node in web1 web2 worker1; do before[$node]=$(invocation "$node"); done
if "${play[@]}" failover.yml > "$work/fence.log" 2>&1; then exit 1; fi
grep -F fenced_primary "$work/fence.log"
podman exec "$prefix-db1" systemctl stop papillon-db
"${play[@]}" failover.yml -e fenced_primary=db1
for node in web1 web2 worker1; do [[ $(invocation "$node") == "${before[$node]}" ]]; done
sed -e 's/db1:/old:/' -e 's/db2:/db1:/' -e 's/old:/db2:/' inventories/test.yml > "$work/swapped.yml"
play[2]="$work/swapped.yml"
"${play[@]}" rejoin.yml -e rejoin_host=db1
"${play[@]}" backup.yml -e backup_id=promoted
# A byte after the ELF image forces a real binary replacement with the same schema.
printf '\0' >> "$work/papillon"
url="http://$(podman port "$prefix-lb1" 8080/tcp)/health/ready"
python3 "$root/tests/ansible_traffic.py" "$url" "${play[@]}" upgrade.yml
for node in web1 web2 worker1; do
    after=$(invocation "$node")
    [[ -n ${before[$node]} && -n $after && $after != "${before[$node]}" ]]
done
printf '\0' >> "$work/papillon"
python3 "$root/tests/ansible_traffic.py" "$url" "${play[@]}" site.yml
podman exec "$prefix-worker2" systemctl stop papillon
last=$(invocation worker1)
printf '\0' >> "$work/papillon"
if "${play[@]}" upgrade.yml --limit worker1 > "$work/engine.log" 2>&1; then exit 1; fi
grep -F 'last running engine' "$work/engine.log"
[[ $(invocation worker1) == "$last" ]]
# With the spare down, the upgrade must refuse to withdraw the last live node.
podman exec "$prefix-web2" systemctl stop papillon
sleep 6
last=$(invocation web1)
printf '\0' >> "$work/papillon"
if "${play[@]}" upgrade.yml --limit web1 > "$work/refusal.log" 2>&1; then
    echo "Upgrade unexpectedly accepted a single healthy backend" >&2
    exit 1
fi
grep -F 'without another healthy server' "$work/refusal.log" || { cat "$work/refusal.log"; exit 1; }
[[ $(invocation web1) == "$last" ]]
[[ $(curl --silent --show-error -o /dev/null -w '%{http_code}' "$url") == 200 ]]
