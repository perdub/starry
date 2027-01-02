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
            guest "$port" 'sudo docker ps -a; sudo wg show; ip -6 route show; sudo nft list table inet starry_private;
                for container in starry-private-dns starry-postgres-edge starry-postgres-app; do
                    sudo docker logs --tail 50 "$container" 2>/dev/null || true
                done
                sudo journalctl -n 100 --no-pager' \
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
if [ "${STARRY_TEST_DROP_FIREWALL_ACK:-}" = yes ]; then
    for argument do
        case "$argument" in
            *"Firewall transaction is no longer pending"*) exit 42 ;;
        esac
    done
fi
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
apt-get install -y -q --no-install-recommends ca-certificates wireguard-tools curl nftables iputils-ping openssl
. /etc/os-release
install -d -m 755 /etc/apt/keyrings
curl -fsSL --retry 3 "https://download.docker.com/linux/$ID/gpg" -o /etc/apt/keyrings/docker.asc
chmod a+r /etc/apt/keyrings/docker.asc
printf 'deb [arch=amd64 signed-by=/etc/apt/keyrings/docker.asc] https://download.docker.com/linux/%s %s stable\n' \
    "$ID" "$VERSION_CODENAME" > /etc/apt/sources.list.d/docker.list
apt-get -o Acquire::Languages=none update -q
apt-get install -y -q --no-install-recommends docker-ce docker-ce-cli containerd.io
install -d /usr/local/lib/docker/cli-plugins
curl -fsSL --retry 3 https://github.com/docker/compose/releases/download/v2.35.1/docker-compose-linux-x86_64 \
    -o /usr/local/lib/docker/cli-plugins/docker-compose
chmod 755 /usr/local/lib/docker/cli-plugins/docker-compose
docker compose version
printf 'net.ipv6.conf.all.forwarding=1\n' > /etc/sysctl.d/90-starry-fixture.conf
sysctl -p /etc/sysctl.d/90-starry-fixture.conf
usermod -aG docker starry
systemctl enable --now docker
EOF
}

postgres_checks() {
    local pg_config edge_key app_key token node edge_ip app_ip remote_ip
    echo "Testing routed container addresses and host-local PostgreSQL"
    pg_config="$work/postgres-config"
    mkdir "$pg_config"
    "$starry" -c "$config" config show --format json | jq '{hosts}' > "$pg_config/starry.yaml"
    edge_key=$("$starry" -c "$pg_config" network key edge)
    app_key=$("$starry" -c "$pg_config" network key app)
    cat > "$pg_config/network.yaml" <<EOF
mesh:
  edge: {address: 10.77.0.1, ipv6: "fd77::1", endpoint: "10.0.2.2:15181", listen_port: 51820, public_key: "$edge_key", container_prefix: "fd80:1:1::/48"}
  app: {address: 10.77.0.2, ipv6: "fd77::2", endpoint: "10.0.2.2:15182", listen_port: 51820, public_key: "$app_key", container_prefix: "fd80:1:2::/48"}
EOF
    export STARRY_MASTER_KEY=$("$starry" secret keygen)
    "$starry" -c "$pg_config" secret set LOCAL_PASSWORD 'fixture-local-:;@%$'
    "$starry" -c "$pg_config" secret set REMOTE_PASSWORD 'fixture-remote-:;@%$'
    "$starry" -c "$pg_config" config set services.local-client \
        '{image: "postgres:17-bookworm", command: [sleep, infinity], x-starry: {hosts: [edge, app], database: {name: scratch, user: scratch_role, password: "!enc.LOCAL_PASSWORD"}}}'
    "$starry" -c "$pg_config" config set services.remote-client \
        '{image: "postgres:17-bookworm", command: [sleep, infinity], x-starry: {hosts: [edge], database: {instance: app, name: remote_db, user: remote_role, password: "!enc.REMOTE_PASSWORD", extensions: []}}}'
    "$starry" -c "$pg_config" config validate
    for node in edge app; do
        "$starry" -c "$pg_config" network up "$node"
        "$starry" -c "$pg_config" network private-up "$node"
    done
    "$starry" -c "$pg_config" db up edge
    "$starry" -c "$pg_config" db up app
    for node in edge app; do
        token=$("$starry" -c "$pg_config" docker plan "$node" --project postgres-fixture | awk '/^plan / { print $2 }')
        "$starry" -c "$pg_config" docker apply "$node" --project postgres-fixture --expect-plan "$token"
    done
    pg_query() {
        local port=$1 container=$2 query=$3
        guest "$port" "docker exec $container sh -c 'psql \"\$DatabaseConnection\" -Atqc \"\$1\"' -- '$query'"
    }
    edge_ip=$(pg_query 22221 postgres-fixture-local-client-1 'SELECT inet_server_addr()')
    app_ip=$(pg_query 22222 postgres-fixture-local-client-1 'SELECT inet_server_addr()')
    remote_ip=$(pg_query 22221 postgres-fixture-remote-client-1 'SELECT inet_server_addr()')
    [[ $edge_ip == fd80:1:1:* && $app_ip == fd80:1:2:* && $remote_ip == "$app_ip" ]]
    [[ $(pg_query 22221 postgres-fixture-remote-client-1 'SELECT inet_client_addr()') == fd80:1:1:* ]]
    [[ -z $(guest 22222 'docker port starry-postgres-app') ]]
    if pg_query 22221 postgres-fixture-remote-client-1 '\connect scratch'; then
        echo "A PostgreSQL role unexpectedly connected to another database" >&2
        exit 1
    fi
    if guest 22221 "docker exec postgres-fixture-remote-client-1 sh -c 'uri=\$(printf \"%s\" \"\$DatabaseConnection\" | sed \"s/sslmode=verify-full/sslmode=disable/\"); psql \"\$uri\" -w -c \"SELECT 1\"'"; then
        echo "PostgreSQL unexpectedly allowed a connection without TLS" >&2
        exit 1
    fi
    [[ $(pg_query 22222 postgres-fixture-local-client-1 'SELECT count(*) FROM pg_extension') == 4 ]]
    pg_query 22222 postgres-fixture-local-client-1 'CREATE TABLE retained AS SELECT 42 AS value'
    "$starry" -c "$pg_config" db up app
    [[ $(pg_query 22222 postgres-fixture-local-client-1 'SELECT value FROM retained') == 42 ]]

    echo "Testing planned database migration, recovery on failure, and read-only access"
    pg_query 22221 postgres-fixture-remote-client-1 'CREATE TABLE retained AS SELECT 84 AS value'
    "$starry" -c "$pg_config" config set services.remote-client.x-starry.database.instance edge
    "$starry" -c "$pg_config" db up edge
    guest 22221 'docker exec -u postgres starry-postgres-edge psql -X -d remote_db -c "CREATE TABLE migration_obstacle (id integer)"'
    token=$("$starry" -c "$pg_config" db migrate remote-client --from app --project postgres-fixture | awk '/^plan / { print $2 }')
    if "$starry" -c "$pg_config" db migrate remote-client --from app --project postgres-fixture --expect-plan "$token"; then
        echo "Migration unexpectedly replaced a non-empty database" >&2
        exit 1
    fi
    [[ $(pg_query 22221 postgres-fixture-remote-client-1 'SELECT value FROM retained') == 84 ]]
    [[ $(pg_query 22221 postgres-fixture-remote-client-1 'SELECT inet_server_addr()') == "$app_ip" ]]
    guest 22221 'docker exec -u postgres starry-postgres-edge psql -X -d remote_db -c "DROP TABLE migration_obstacle"'
    token=$("$starry" -c "$pg_config" db migrate remote-client --from app --project postgres-fixture | awk '/^plan / { print $2 }')
    "$starry" -c "$pg_config" db migrate remote-client --from app --project postgres-fixture --expect-plan "$token"
    [[ $(pg_query 22221 postgres-fixture-remote-client-1 'SELECT value FROM retained') == 84 ]]
    [[ $(pg_query 22221 postgres-fixture-remote-client-1 'SELECT inet_server_addr()') == "$edge_ip" ]]
    [[ $(guest 22222 'docker exec -u postgres starry-postgres-app psql -X -d remote_db -Atqc "SELECT value FROM retained"') == 84 ]]
    "$starry" -c "$pg_config" db connect edge remote_db --command 'SELECT value FROM retained' | grep -qw 84
    if "$starry" -c "$pg_config" db connect edge remote_db --command 'DELETE FROM retained'; then
        echo "The manual reader unexpectedly wrote to the database" >&2
        exit 1
    fi
    "$starry" -c "$pg_config" db export edge remote_db "$work/remote-db.dump"
    test -s "$work/remote-db.dump"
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

if [[ ${2:-all} == postgres ]]; then
    postgres_checks
    echo "All QEMU PostgreSQL checks passed"
    exit 0
fi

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
guest 22222 'docker run -d --name legacy --restart always -p 8088:80 -v legacy-data:/var/cache/nginx nginx:alpine'
guest 22222 'docker exec legacy sh -c "echo retained >/var/cache/nginx/starry-test"'
legacy_before=$(guest 22222 'docker inspect --format "{{.Id}} {{.State.StartedAt}}" legacy')
"$starry" docker import app "$config" --write --container legacy
"$starry" docker adopt app legacy "$config" --project adopted-fixture
[[ $(guest 22222 'docker inspect --format "{{.Id}} {{.State.StartedAt}}" legacy') == "$legacy_before" ]]
token=$("$starry" docker plan app "$config" --project adopted-fixture | awk '/^plan / { print $2 }')
"$starry" docker apply app "$config" --project adopted-fixture --expect-plan "$token"
[[ $(guest 22222 'docker inspect --format "{{.Id}} {{.State.StartedAt}}" legacy') == "$legacy_before" ]]
[[ $(guest 22222 'docker exec legacy cat /var/cache/nginx/starry-test') == retained ]]
guest 22222 'docker stop legacy' >/dev/null
token=$("$starry" docker plan app "$config" --project adopted-fixture | awk '/^plan / { print $2 }')
"$starry" docker apply app "$config" --project adopted-fixture --expect-plan "$token"
[[ $(guest 22222 'docker inspect --format "{{.Id}} {{.State.Status}}" legacy') == "${legacy_before%% *} running" ]]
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
  edge: {address: 10.77.0.1, ipv6: "fd77::1", endpoint: "10.0.2.2:15181", listen_port: 51820, public_key: "$edge_key"}
  app: {address: 10.77.0.2, ipv6: "fd77::2", endpoint: "10.0.2.2:15182", listen_port: 51820, public_key: "$app_key"}
ingress:
  edge:
    bind: 0.0.0.0
    rama_tcp: {8081: app.web}
    rama_udp: {8082: app.echo}
    internal_tls: true
    https: {web.starry.test: app.web}
    tcp: {8080: app.web}
firewall:
  edge:
    tcp: {8081: ["127.0.0.0/8"]}
EOF
guest 22222 'docker run -d --restart unless-stopped --name smoke-registry -p 127.0.0.1:5000:5000 registry:2 &&
    docker tag nginx:alpine localhost:5000/starry-web:rolling &&
    docker push localhost:5000/starry-web:rolling'
"$starry" -c "$config" config set services.web '{image: "localhost:5000/starry-web:rolling", x-starry: {hosts: [app], mesh_port: {port: 8000, target: 80}}}'
"$starry" -c "$config" config set services.client '{image: alpine:3, command: [sleep, infinity], x-starry: {hosts: [edge]}}'
echo_program=$(cat <<'PY'
import socket

with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as listener:
    listener.bind(("0.0.0.0", 9000))
    while True:
        packet, peer = listener.recvfrom(1024)
        listener.sendto(packet, peer)
PY
)
echo_service=$(jq -cn --arg code "$echo_program" '{
    image: "python:3-alpine",
    command: ["python", "-u", "-c", $code],
    "x-starry": {hosts: ["app"], mesh_port: {port: 8001, target: 9000, protocol: "udp"}}
}')
"$starry" -c "$config" config set services.echo "$echo_service"
"$starry" -c "$config" config validate
"$starry" network up edge "$config"
"$starry" network up app "$config"
guest 22221 'ping -6 -c 2 -W 5 fd77::2'
plan=$("$starry" docker plan app "$config")
printf '%s\n' "$plan" | grep -Fx 'create web'
token=$(printf '%s\n' "$plan" | awk '/^plan / { print $2 }')
"$starry" docker apply app "$config" --expect-plan "$token"
"$starry" docker up edge "$config"
"$starry" network proxy-up edge "$config"
guest 22221 'curl -fsS http://127.0.0.1:8081/' | grep -q 'Welcome to nginx'
guest 22221 'python3 -' <<'PY'
import socket

with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as client:
    client.settimeout(8)
    client.sendto(b"starry-udp", ("127.0.0.1", 8082))
    assert client.recv(32) == b"starry-udp"
PY

echo "Testing firewall confirmation and watchdog rollback"
"$starry" network firewall edge "$config" --apply
guest 22221 'curl -fsS http://127.0.0.1:8081/' | grep -q 'Welcome to nginx'
"$starry" -c "$config" config set network.firewall.edge.tcp '{8081: ["192.0.2.0/24"]}'
if STARRY_TEST_DROP_FIREWALL_ACK=yes "$starry" network firewall edge "$config" --apply; then
    echo "Firewall unexpectedly confirmed without an SSH acknowledgment" >&2
    exit 1
fi
if guest 22221 'curl -fsS --max-time 2 http://127.0.0.1:8081/'; then
    echo "Unconfirmed firewall rule did not take effect" >&2
    exit 1
fi
for attempt in {1..70}; do
    if guest 22221 'sudo test ! -d /run/starry-firewall-pending'; then break; fi
    sleep 2
done
guest 22221 'curl -fsS --max-time 5 http://127.0.0.1:8081/' | grep -q 'Welcome to nginx'
"$starry" -c "$config" config set network.firewall.edge.tcp '{8081: ["127.0.0.0/8"]}'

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
initial_revision=$(git -C "$config" rev-parse HEAD)
"$starry" -c "$config" config set services.web.labels '{starry.fixture.revision: second}'
git -C "$config" add -- starry.yaml
git -C "$config" -c user.name='Starry fixture' -c user.email='fixture@example.invalid' commit -qm 'Fixture deployment update'
bash scripts/apply-revision.sh "$starry" "$config" HEAD app starry --sync-agent
guest 22222 'sudo systemctl start starry-docker-starry.service'
[[ $(guest 22222 'docker inspect --format "{{index .Config.Labels \"starry.fixture.revision\"}}" starry-web-1') == second ]]
previous_healthcheck=$(guest 22222 'docker inspect --format "{{json .Config.Healthcheck}}" starry-web-1')
"$starry" -c "$config" config set services.web.healthcheck '{test: [CMD, "false"], interval: 1s, retries: 1}'
git -C "$config" add -- starry.yaml
git -C "$config" -c user.name='Starry fixture' -c user.email='fixture@example.invalid' commit -qm 'Unhealthy deployment'
if bash scripts/apply-revision.sh "$starry" "$config" HEAD app starry --sync-agent; then
    echo "GitOps applied a revision that failed its health check" >&2
    exit 1
fi
guest 22222 'sudo systemctl start starry-docker-starry.service'
[[ $(guest 22222 'docker inspect --format "{{index .Config.Labels \"starry.fixture.revision\"}}" starry-web-1') == second ]]
[[ $(guest 22222 'docker inspect --format "{{json .Config.Healthcheck}}" starry-web-1') == "$previous_healthcheck" ]]
bash scripts/apply-revision.sh "$starry" "$config" "$initial_revision" app starry --sync-agent
guest 22222 'sudo systemctl start starry-docker-starry.service'
[[ -z $(guest 22222 'docker inspect --format "{{index .Config.Labels \"starry.fixture.revision\"}}" starry-web-1') ]]
"$starry" -c "$config" config rm services.web.labels
"$starry" -c "$config" config rm services.web.healthcheck

echo "Testing explicit replacement of the adopted container"
"$starry" docker import app "$config" --write --container legacy
"$starry" -c "$config" config set services.legacy.healthcheck '{test: [CMD, "false"], interval: 1s, retries: 1}'
token=$("$starry" docker plan app "$config" --project adopted-fixture --replace-adopted legacy | awk '/^plan / { print $2 }')
if "$starry" docker apply app "$config" --project adopted-fixture --replace-adopted legacy --expect-plan "$token"; then
    echo "Replacement with a failing health check unexpectedly succeeded" >&2
    exit 1
fi
[[ $(guest 22222 'docker inspect --format "{{.Id}} {{.State.Status}}" legacy') == "${legacy_before%% *} running" ]]
[[ $(guest 22222 'docker exec legacy cat /var/cache/nginx/starry-test') == retained ]]
[[ $(guest 22222 'docker inspect --format "{{.HostConfig.RestartPolicy.Name}}" legacy') == always ]]
"$starry" -c "$config" config rm services.legacy.healthcheck
token=$("$starry" docker plan app "$config" --project adopted-fixture --replace-adopted legacy | awk '/^plan / { print $2 }')
"$starry" docker apply app "$config" --project adopted-fixture --replace-adopted legacy --expect-plan "$token"
[[ $(guest 22222 'docker inspect --format "{{.State.Status}}" legacy') == exited ]]
[[ $(guest 22222 'docker inspect --format "{{.HostConfig.RestartPolicy.Name}}" legacy') == no ]]
[[ $(guest 22222 'docker exec adopted-fixture-legacy-1 cat /var/cache/nginx/starry-test') == retained ]]
echo "Testing agent recovery after an adopted service transitions to Compose"
adopted_config="$work/adopted-config"
mkdir "$adopted_config"
"$starry" -c "$config" config show --format json |
    jq '{hosts: {app: .hosts.app}, services: {legacy: .services.legacy}, volumes: .volumes}' > "$adopted_config/starry.yaml"
"$starry" -c "$adopted_config" docker install-agent app --project adopted-fixture --interval 5
replacement_id=$(guest 22222 'docker inspect --format "{{.Id}}" adopted-fixture-legacy-1')
guest 22222 'docker rm -f adopted-fixture-legacy-1'
recovered_id=
for attempt in {1..30}; do
    recovered_id=$(guest 22222 'docker inspect --format "{{.Id}} {{.State.Running}}" adopted-fixture-legacy-1' 2>/dev/null || true)
    if [[ $recovered_id == *' true' ]]; then break; fi
    sleep 2
done
[[ $recovered_id == *' true' && ${recovered_id%% *} != "$replacement_id" ]]
[[ $(guest 22222 'docker exec adopted-fixture-legacy-1 cat /var/cache/nginx/starry-test') == retained ]]
[[ $(guest 22222 'docker inspect --format "{{.Id}} {{.State.Status}}" legacy') == "${legacy_before%% *} exited" ]]
"$starry" -c "$config" config rm services.legacy

echo "Testing recovery after Debian reboots"
guest 22222 'sudo systemctl reboot' || true
sleep 10
ready 22222
guest 22222 'systemctl is-enabled starry-docker-starry.timer && systemctl is-active starry-docker-starry.timer'
recovered=no
for attempt in {1..45}; do
    if curl --fail --silent --max-time 3 http://127.0.0.1:18080/ | grep -q 'Welcome to nginx'; then
        [[ $(guest 22222 'docker inspect --format "{{.State.Status}}" legacy') == exited ]]
        recovered=yes
        break
    fi
    sleep 2
done
[[ $recovered == yes ]] || { echo "Ingress did not recover after the app node rebooted" >&2; exit 1; }

postgres_checks
echo "All QEMU fleet checks passed"
