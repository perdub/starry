#!/usr/bin/env bash
set -euo pipefail

starry=$(realpath "${1:-target/debug/starry}")
mkdir -p "$PWD/target/qemu-fleet/images"
work=$(mktemp -d "$PWD/target/qemu-fleet/run.XXXXXX")
mkdir -p "$work/config"
config="$work/config"
ssh_dir=$(mktemp -d)
key="$ssh_dir/ssh_key"
known_hosts="$ssh_dir/known_hosts"
pids=()

guest() {
    local port=$1
    shift
    ssh -o BatchMode=yes -o ConnectTimeout=5 -o StrictHostKeyChecking=yes \
        -o "UserKnownHostsFile=$known_hosts" -i "$key" -p "$port" starry@127.0.0.1 "$@"
}

cleanup() {
    local status=$?
    if (( status != 0 )); then
        for port in 22221 22222; do
            guest "$port" 'sudo docker ps -a; sudo wg show; sudo journalctl -n 100 --no-pager' \
                > "$work/guest-$port.log" 2>&1 || true
        done
    fi
    for pid in "${pids[@]}"; do kill "$pid" 2>/dev/null || true; done
    wait || true
    rm -f -- "$key" "$key.pub" "$known_hosts"
    rmdir -- "$ssh_dir"
    exit "$status"
}
trap cleanup EXIT

accel=tcg
if [[ -r /dev/kvm && -w /dev/kvm ]]; then accel=kvm; fi
touch "$known_hosts"
ssh-keygen -q -t ed25519 -N '' -f "$key"
mkdir -p "$work/bin"
export STARRY_TEST_KNOWN_HOSTS="$known_hosts"
cat > "$work/bin/ssh" <<'EOF'
#!/bin/sh
exec /usr/bin/ssh -o "UserKnownHostsFile=$STARRY_TEST_KNOWN_HOSTS" "$@"
EOF
chmod +x "$work/bin/ssh"
export PATH="$work/bin:$PATH"

boot() {
    local name=$1 image_url=$2 ssh_port=$3 wg_port=$4 extra=$5
    local base="$PWD/target/qemu-fleet/images/$name-base.qcow2"
    local disk="$work/$name.qcow2"
    if [[ ! -s $base ]]; then
        curl --fail --silent --show-error --location --retry 3 "$image_url" -o "$base.partial"
        mv "$base.partial" "$base"
    fi
    qemu-img create -f qcow2 -F qcow2 -b "$base" "$disk" 14G
    cat > "$work/$name-user-data" <<EOF
#cloud-config
users:
  - name: starry
    shell: /bin/bash
    groups: [sudo]
    sudo: ALL=(ALL) NOPASSWD:ALL
    ssh_authorized_keys:
      - $(cat "$key.pub")
ssh_pwauth: false
EOF
    printf 'instance-id: starry-%s\nlocal-hostname: %s\n' "$name" "$name" > "$work/$name-meta-data"
    cloud-localds "$work/$name-seed.iso" "$work/$name-user-data" "$work/$name-meta-data"
    qemu-system-x86_64 -accel "$accel" -m 2304 -smp 2 \
        -display none -serial "file:$work/$name-console.log" \
        -drive "file=$disk,if=virtio" -drive "file=$work/$name-seed.iso,format=raw,if=virtio,readonly=on" \
        -netdev "user,id=net0,hostfwd=tcp:127.0.0.1:$ssh_port-:22,hostfwd=udp:127.0.0.1:$wg_port-:51820$extra" \
        -device virtio-net-pci,netdev=net0 &
    pids+=("$!")
}

boot edge https://cloud-images.ubuntu.com/noble/current/noble-server-cloudimg-amd64.img 22221 15181 \
    ',hostfwd=tcp:127.0.0.1:18443-:443,hostfwd=tcp:127.0.0.1:18080-:8080'
boot app https://cloud.debian.org/images/cloud/bookworm/latest/debian-12-genericcloud-amd64.qcow2 22222 15182 ''

ready() {
    local port=$1
    for attempt in {1..120}; do
        if ssh-keyscan -t ed25519 -T 8 -p "$port" 127.0.0.1 > "$work/key-$port" 2>/dev/null \
            && [[ -s $work/key-$port ]]; then
            cat "$work/key-$port" >> "$known_hosts"
            if guest "$port" true 2>/dev/null; then return; fi
        fi
        sleep 2
    done
    echo "Guest SSH did not become ready on port $port" >&2
    return 1
}

provision() {
    guest "$1" 'sudo cloud-init status --wait && sudo sh -eu' <<'EOF'
export DEBIAN_FRONTEND=noninteractive
apt-get -o Acquire::Languages=none update -q
apt-get install -y -q --no-install-recommends docker.io wireguard-tools curl
install -d /usr/local/lib/docker/cli-plugins
curl -fsSL --retry 3 https://github.com/docker/compose/releases/download/v2.35.1/docker-compose-linux-x86_64 \
    -o /usr/local/lib/docker/cli-plugins/docker-compose
chmod 755 /usr/local/lib/docker/cli-plugins/docker-compose
usermod -aG docker starry
systemctl enable --now docker
EOF
}

echo "Waiting for Ubuntu and Debian guests"
ready 22221
ready 22222
provision 22221 & edge_setup=$!
provision 22222 & app_setup=$!
wait "$edge_setup"
wait "$app_setup"

cat > "$config/starry.yaml" <<EOF
hosts:
  edge: {address: 127.0.0.1, ssh: {login: starry, port: 22221, key: "$key"}}
  app: {address: 127.0.0.1, ssh: {login: starry, port: 22222, key: "$key"}}
EOF

echo "Testing agent installation and Unix socket requests over SSH"
"$starry" -c "$config" agent deploy edge --agent-bin "$(dirname "$starry")/starry-agent"
"$starry" -c "$config" agent remote-status edge --capabilities | grep -q '"capabilities"'
guest 22221 'sudo systemctl restart starry-agent.service'
for attempt in {1..15}; do
    if "$starry" -c "$config" agent remote-status edge >/dev/null 2>&1; then break; fi
    sleep 1
done
"$starry" -c "$config" agent remote-status edge | grep -q '"status"'

echo "Testing selected Docker import, adoption without restart, and volume retention"
guest 22222 'docker run -d --name legacy -p 8088:80 -v legacy-data:/var/cache/nginx nginx:alpine'
guest 22222 'docker exec legacy sh -c "echo retained >/var/cache/nginx/starry-test"'
legacy_before=$(guest 22222 'docker inspect --format "{{.Id}} {{.State.StartedAt}}" legacy')
"$starry" docker import app "$config" --write --container legacy
"$starry" docker adopt app legacy "$config" --project adopted-fixture
[[ $(guest 22222 'docker inspect --format "{{.Id}} {{.State.StartedAt}}" legacy') == "$legacy_before" ]]
token=$("$starry" docker plan app "$config" --project adopted-fixture | awk '/^plan / { print $2 }')
"$starry" docker apply app "$config" --project adopted-fixture --expect-plan "$token"
[[ $(guest 22222 'docker inspect --format "{{.Id}} {{.State.StartedAt}}" legacy') == "$legacy_before" ]]
[[ $(guest 22222 'docker exec legacy cat /var/cache/nginx/starry-test') == retained ]]
"$starry" -c "$config" config rm services.legacy

echo "Testing local backup and restore to a new volume"
guest 22222 'docker stop legacy' >/dev/null
backup_id=$("$starry" -c "$config" backup app run legacy-data)
"$starry" -c "$config" backup app verify "$backup_id"
"$starry" -c "$config" backup app restore "$backup_id" legacy-restored
[[ $(guest 22222 'docker run --rm --network none -v legacy-restored:/data:ro alpine:3 cat /data/starry-test') == retained ]]
guest 22222 'docker start legacy' >/dev/null

echo "Testing WireGuard, service names, and TCP/HTTPS ingress"
edge_key=$("$starry" network key edge "$config")
app_key=$("$starry" network key app "$config")
cat > "$config/network.yaml" <<EOF
mesh:
  edge: {address: 10.77.0.1, endpoint: "10.0.2.2:15181", listen_port: 51820, public_key: "$edge_key"}
  app: {address: 10.77.0.2, endpoint: "10.0.2.2:15182", listen_port: 51820, public_key: "$app_key"}
ingress:
  edge:
    bind: 0.0.0.0
    rama_tcp: {8081: app.web}
    internal_tls: true
    https: {web.starry.test: app.web}
    tcp: {8080: app.web}
EOF
guest 22222 'docker run -d --restart unless-stopped --name smoke-registry -p 127.0.0.1:5000:5000 registry:2 &&
    docker tag nginx:alpine localhost:5000/starry-web:rolling &&
    docker push localhost:5000/starry-web:rolling'
"$starry" -c "$config" config set services.web '{image: "localhost:5000/starry-web:rolling", x-starry: {hosts: [app], mesh_port: {port: 8000, target: 80}}}'
"$starry" -c "$config" config set services.client '{image: alpine:3, command: [sleep, infinity], x-starry: {hosts: [edge]}}'
"$starry" -c "$config" config validate
"$starry" network up edge "$config"
"$starry" network up app "$config"
plan=$("$starry" docker plan app "$config")
printf '%s\n' "$plan" | grep -Fx 'create web'
token=$(printf '%s\n' "$plan" | awk '/^plan / { print $2 }')
"$starry" docker apply app "$config" --expect-plan "$token"
"$starry" docker up edge "$config"
"$starry" network proxy-up edge "$config"
guest 22221 'curl -fsS http://127.0.0.1:8081/' | grep -q 'Welcome to nginx'

original=$(guest 22222 'docker inspect --format "{{.Id}}" starry-web-1')
"$starry" docker up app "$config"
[[ $(guest 22222 'docker inspect --format "{{.Id}}" starry-web-1') == "$original" ]]
"$starry" docker plan app "$config" | grep -Fx 'unchanged web'
"$starry" -c "$config" config set services.web.healthcheck '{test: [CMD, "false"], interval: 1s, retries: 1}'
token=$("$starry" docker plan app "$config" | awk '/^plan / { print $2 }')
if "$starry" docker apply app "$config" --expect-plan "$token"; then
    echo "Apply with a failing health check unexpectedly succeeded" >&2
    exit 1
fi
"$starry" -c "$config" config rm services.web.healthcheck
"$starry" docker plan app "$config" | grep -Fx 'unchanged web'
guest 22221 'docker exec starry-client-1 wget -qO- http://web.app.starry:8000' | grep -q 'Welcome to nginx'
curl --fail --retry 10 --retry-connrefused http://127.0.0.1:18080/ | grep -q 'Welcome to nginx'
guest 22221 'docker exec starry-starry-https-1 cat /data/caddy/pki/authorities/local/root.crt' > "$work/caddy-ca.pem"
curl --fail --retry 10 --retry-connrefused --cacert "$work/caddy-ca.pem" \
    --resolve web.starry.test:18443:127.0.0.1 https://web.starry.test:18443/ | grep -q 'Welcome to nginx'

echo "Testing agent recovery and updates under the same image tag"
"$starry" docker install-agent app "$config" --interval 5
original=$(guest 22222 'docker inspect --format "{{.Id}}" starry-web-1')
guest 22222 'docker rm -f starry-web-1'
for attempt in {1..30}; do
    restored=$(guest 22222 'docker inspect --format "{{.Id}}" starry-web-1' 2>/dev/null || true)
    if [[ -n $restored && $original != "$restored" ]]; then break; fi
    sleep 2
done
[[ -n $restored && $original != "$restored" ]]
[[ $(guest 22222 'docker exec legacy cat /var/cache/nginx/starry-test') == retained ]]

original_image=$(guest 22222 'docker inspect --format "{{.Image}}" starry-web-1')
guest 22222 'printf "FROM nginx:alpine\nLABEL starry.smoke.revision=2\n" |
    DOCKER_BUILDKIT=0 docker build -t localhost:5000/starry-web:rolling - &&
    docker push localhost:5000/starry-web:rolling'
for attempt in {1..45}; do
    upgraded=$(guest 22222 'docker inspect --format "{{.Image}}" starry-web-1' 2>/dev/null || true)
    if [[ -n $upgraded && $upgraded != "$original_image" ]]; then break; fi
    sleep 2
done
[[ -n $upgraded && $upgraded != "$original_image" ]]
[[ $(guest 22222 'docker exec legacy cat /var/cache/nginx/starry-test') == retained ]]

echo "Testing apply of an exact Git revision"
git -C "$config" init -q
git -C "$config" add -- starry.yaml network.yaml
git -C "$config" -c user.name='Starry fixture' -c user.email='fixture@example.invalid' commit -qm 'Fixture deployment'
bash scripts/apply-revision.sh "$starry" "$config" HEAD app starry

echo "Testing explicit replacement of the adopted container"
"$starry" docker import app "$config" --write --container legacy
token=$("$starry" docker plan app "$config" --project adopted-fixture --replace-adopted legacy | awk '/^plan / { print $2 }')
"$starry" docker apply app "$config" --project adopted-fixture --replace-adopted legacy --expect-plan "$token"
[[ $(guest 22222 'docker inspect --format "{{.State.Status}}" legacy') == exited ]]
[[ $(guest 22222 'docker exec adopted-fixture-legacy-1 cat /var/cache/nginx/starry-test') == retained ]]
"$starry" -c "$config" config rm services.legacy

echo "Testing recovery after Debian reboots"
guest 22222 'sudo systemctl reboot' || true
sleep 10
ready 22222
guest 22222 'systemctl is-enabled starry-docker-starry.timer && systemctl is-active starry-docker-starry.timer'
for attempt in {1..45}; do
    if curl --fail --silent --max-time 3 http://127.0.0.1:18080/ | grep -q 'Welcome to nginx'; then
        echo "All QEMU fleet checks passed"
        exit 0
    fi
    sleep 2
done
echo "Ingress did not recover after the app node rebooted" >&2
exit 1
