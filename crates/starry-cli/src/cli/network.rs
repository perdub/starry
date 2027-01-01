use std::path::PathBuf;

use clap::{Args, Subcommand};
use starry_core::{StarryConfig, load_tree};

use super::docker::{apply, privileged_script, ssh};

#[derive(Debug, Args)]
pub struct NetworkArgs {
    #[command(subcommand)]
    action: Action,
}

#[derive(Debug, Subcommand)]
enum Action {
    /// Create the routed Docker network and refresh private DNS
    PrivateUp {
        host: String,
        #[arg(default_value = ".")]
        path: PathBuf,
    },
    /// Validate or apply the explicit host input-port policy
    Firewall {
        host: String,
        #[arg(default_value = ".")]
        path: PathBuf,
        #[arg(long)]
        apply: bool,
    },
    /// Install configured Rama TCP and UDP listeners on a systemd host
    ProxyUp {
        host: String,
        #[arg(default_value = ".")]
        path: PathBuf,
    },
    /// Create a host-local WireGuard key if needed and print its public key
    Key {
        host: String,
        #[arg(default_value = ".")]
        path: PathBuf,
    },
    /// Print WireGuard settings without the private key
    Render {
        host: String,
        #[arg(default_value = ".")]
        path: PathBuf,
    },
    /// Apply WireGuard settings on the selected host
    Up {
        host: String,
        #[arg(default_value = ".")]
        path: PathBuf,
    },
}

pub fn run(
    mut args: NetworkArgs,
    ctx: &super::CliContext,
) -> Result<(), Box<dyn std::error::Error>> {
    let configured_path = match &mut args.action {
        Action::Key { path, .. }
        | Action::Render { path, .. }
        | Action::Up { path, .. }
        | Action::PrivateUp { path, .. }
        | Action::ProxyUp { path, .. }
        | Action::Firewall { path, .. } => path,
    };
    if configured_path == std::path::Path::new(".") {
        *configured_path = ctx.config_dir.clone();
    }
    let (host, path) = match &args.action {
        Action::Key { host, path }
        | Action::Render { host, path }
        | Action::Up { host, path }
        | Action::PrivateUp { host, path }
        | Action::ProxyUp { host, path }
        | Action::Firewall { host, path, .. } => (host, path),
    };
    let config = StarryConfig::from_value(&load_tree(path)?)?;
    let target = config.hosts.get(host).ok_or("Unknown host")?;
    match args.action {
        Action::PrivateUp { .. } => {
            private_up(&config, host, path)?;
        }
        Action::Firewall { apply: change, .. } => {
            let policy = config
                .network
                .firewall
                .get(host)
                .ok_or("Host has no firewall policy")?;
            if change {
                super::network_firewall::apply_rules(target, path, policy)?;
            } else {
                print!("{}", policy.render()?);
            }
        }
        Action::ProxyUp { .. } => {
            for (protocol, bind, upstream) in config.network.rama_routes(&config, host)? {
                let mut command = ssh(target, path)?;
                command.arg(privileged_script(
                    INSTALL_PROXY,
                    &[
                        &bind.port().to_string(),
                        &bind.to_string(),
                        &upstream.to_string(),
                        protocol.as_str(),
                    ],
                ));
                apply(&mut command, "")?;
            }
        }
        Action::Key { .. } => {
            let mut command = ssh(target, path)?;
            command.arg(privileged_script(KEY_SCRIPT, &[]));
            apply(&mut command, "")?;
        }
        Action::Render { .. } => print!("{}", config.network.wireguard(host)?),
        Action::Up { .. } => {
            let manifest = config.network.wireguard(host)?;
            let public_key = &config.network.mesh[host].public_key;
            let mut command = ssh(target, path)?;
            let nonce = tempfile::NamedTempFile::new()?;
            let transaction = nonce
                .path()
                .file_name()
                .and_then(|name| name.to_str())
                .ok_or("Could not allocate a network transaction ID")?;
            command.arg(privileged_script(UP_SCRIPT, &[public_key, transaction]));
            apply(&mut command, &manifest)?;
            let mut confirm = ssh(target, path)?;
            confirm.arg(privileged_script(CONFIRM_SCRIPT, &[transaction]));
            apply(&mut confirm, "")?;
        }
    }
    Ok(())
}

pub(super) fn private_up(
    config: &StarryConfig,
    host: &str,
    path: &std::path::Path,
) -> Result<(), Box<dyn std::error::Error>> {
    let prefix = config
        .private_prefix(host)?
        .ok_or("Host has no container prefix")?;
    let subnet = format!("{prefix}/64");
    let dns = std::net::Ipv6Addr::from(u128::from(prefix) + 0x53).to_string();
    let mut command = ssh(&config.hosts[host], path)?;
    command.arg(privileged_script(PRIVATE_UP_SCRIPT, &[&subnet, &dns]));
    apply(&mut command, &config.private_dns_hosts()?)
}

const PRIVATE_UP_SCRIPT: &str = r#"
set -eu
ip link show starry0 >/dev/null
test "$(cat /proc/sys/net/ipv6/conf/all/forwarding)" = 1 || {
    echo "Docker host must have IPv6 forwarding enabled" >&2; exit 1;
}
umask 022
state=/var/lib/starry/private-dns
install -d -m 755 "$state"
exec 9>"$state/lock"
flock -w 30 9
subnet=$1 dns=$2
network=starry-private
container=starry-private-dns
if docker network inspect "$network" >/dev/null 2>&1; then
    actual=$(docker network inspect --format '{{index .Labels "starry.private"}} {{range .IPAM.Config}}{{.Subnet}}{{end}} {{index .Options "com.docker.network.bridge.name"}} {{index .Options "com.docker.network.bridge.enable_ip_masquerade"}}' "$network")
    [ "$actual" = "true $subnet starry-v6 false" ] || {
        echo "Existing starry-private network does not match the requested prefix" >&2; exit 1;
    }
else
    docker network create --label starry.private=true --driver bridge --ipv4=false --ipv6 --subnet "$subnet" \
        --opt com.docker.network.bridge.name=starry-v6 \
        --opt com.docker.network.bridge.enable_ip_masquerade=false \
        --opt com.docker.network.bridge.gateway_mode_ipv6=nat-unprotected "$network" >/dev/null
fi

# Accept routed traffic into the private bridge solely from WireGuard.
command -v nft >/dev/null
install -d -m 755 /etc/starry
cat > /etc/starry/private-forward.nft <<'EOF'
table inet starry_private {
    chain forward {
        type filter hook forward priority -10; policy accept;
        oifname "starry-v6" iifname != { "starry-v6", "starry0" } ct state new drop
    }
}
EOF
if [ -d /run/systemd/system ]; then
    nft=$(command -v nft)
    cat > /etc/systemd/system/starry-private-firewall.service <<EOF
[Unit]
Description=Protect the Starry private IPv6 bridge
Before=docker.service

[Service]
Type=oneshot
RemainAfterExit=true
ExecStart=$nft -f /etc/starry/private-forward.nft

[Install]
WantedBy=multi-user.target
EOF
    systemctl daemon-reload
    systemctl enable starry-private-firewall.service
fi
if ! nft list table inet starry_private >/dev/null 2>&1; then
    nft -f /etc/starry/private-forward.nft
fi

cat > "$state/Corefile" <<'EOF'
starry:53 {
    errors
    hosts /etc/starry-dns/hosts
}
.:53 {
    errors
    forward . /etc/resolv.conf
}
EOF
staged=$(mktemp "$state/.hosts.XXXXXX")
trap 'rm -f -- "$staged"' EXIT
cat > "$staged"
chmod 644 "$staged"
changed=no
if ! cmp -s "$staged" "$state/hosts"; then changed=yes; fi
mv -f -- "$staged" "$state/hosts"
if docker container inspect "$container" >/dev/null 2>&1; then
    owner=$(docker container inspect --format '{{index .Config.Labels "starry.private"}}' "$container")
    [ "$owner" = true ] || { echo "Existing Starry DNS container is unmanaged" >&2; exit 1; }
    if [ "$changed" = yes ]; then
        docker restart "$container" >/dev/null
    else
        docker start "$container" >/dev/null
    fi
else
    docker run --detach --name "$container" --label starry.private=true --restart unless-stopped \
        --network "$network" --ip6 "$dns" \
        --mount "type=bind,src=$state,dst=/etc/starry-dns,readonly" \
        coredns/coredns:1.12.0 -conf /etc/starry-dns/Corefile >/dev/null
fi
test "$(docker container inspect --format '{{.State.Running}}' "$container")" = true
"#;

const INSTALL_PROXY: &str = r#"
set -eu
unit=starry-rama-$4-$1.service
[ -d /run/systemd/system ] || { echo "Rama proxy installation requires systemd" >&2; exit 1; }
/usr/local/bin/starry-agent "proxy-$4" --help >/dev/null
file=/etc/systemd/system/$unit
candidate=$(mktemp /etc/systemd/system/.starry-rama.XXXXXX)
trap "rm -f -- \"$candidate\" \"$candidate.old\"" EXIT
cat > "$candidate" <<EOF
[Unit]
Description=Starry Rama $4 listener $2
After=network-online.target wg-quick@starry0.service
Wants=network-online.target

[Service]
ExecStart=/usr/local/bin/starry-agent proxy-$4 --bind $2 --upstream $3
DynamicUser=yes
AmbientCapabilities=CAP_NET_BIND_SERVICE
CapabilityBoundingSet=CAP_NET_BIND_SERVICE
NoNewPrivileges=yes
Restart=on-failure
RestartSec=2

[Install]
WantedBy=multi-user.target
EOF
if [ -f "$file" ]; then
    if cmp -s "$file" "$candidate" && systemctl is-active --quiet "$unit"; then exit 0; fi
    cp -- "$file" "$candidate.old"
fi
install -m 644 "$candidate" "$file"
if systemctl daemon-reload && systemctl restart "$unit" && sleep 1 && systemctl is-active --quiet "$unit"; then
    systemctl enable "$unit"
else
    if [ -f "$candidate.old" ]; then
        install -m 644 "$candidate.old" "$file"
        systemctl daemon-reload
        systemctl restart "$unit"
    else
        systemctl stop "$unit" || :
        rm -f -- "$file"
        systemctl daemon-reload
    fi
    exit 1
fi
"#;

const KEY_SCRIPT: &str = r#"
set -eu
umask 077
mkdir -p /etc/starry
key=/etc/starry/wireguard.key
if [ ! -s "$key" ]; then
    temporary=$(mktemp /etc/starry/wireguard.XXXXXX)
    trap "rm -f -- \"$temporary\"" EXIT
    wg genkey > "$temporary"
    ln "$temporary" "$key" || test -s "$key"
fi
wg pubkey < "$key"
"#;

const UP_SCRIPT: &str = r#"
set -eu
umask 077
key=/etc/starry/wireguard.key
test "$(wg pubkey < "$key")" = "$1" || { echo "WireGuard public key does not match the host" >&2; exit 1; }
directory=$(mktemp -d)
trap "rm -f -- \"$directory/starry0.conf\" \"$directory/previous\"; rmdir -- \"$directory\"" EXIT
IFS= read -r header
[ "$header" = "[Interface]" ] || exit 1
{ printf "[Interface]\nPrivateKey = "; cat "$key"; cat; } > "$directory/starry0.conf"
mkdir -p /etc/wireguard
config=/etc/wireguard/starry0.conf
pending=/run/starry-wireguard-pending
unit=starry-wireguard-rollback-${2#.}
[ ! -d "$pending" ] || { echo "A WireGuard transaction is already pending" >&2; exit 1; }
if [ -f "$config" ] && cmp -s "$config" "$directory/starry0.conf" && ip link show starry0 >/dev/null 2>&1; then
    exit 0
fi
if [ -f "$config" ]; then cp "$config" "$directory/previous"; fi
if ip link show starry0 >/dev/null 2>&1; then
    test -f "$config" || { echo "An unmanaged starry0 interface already exists" >&2; exit 1; }
fi
if [ -d /run/systemd/system ]; then
    mkdir -m 700 "$pending"
    printf "%s\n" "$2" > "$pending/token"
    if [ -f "$config" ]; then cp "$config" "$pending/previous"; fi
    cat > "$pending/rollback" <<EOF
set -eu
config=/etc/wireguard/starry0.conf
if ip link show starry0 >/dev/null 2>&1; then wg-quick down "\$config"; fi
if [ -f "$pending/previous" ]; then
    install -m 600 "$pending/previous" "\$config"
    wg-quick up "\$config"
else
    rm -f -- "\$config"
    systemctl disable wg-quick@starry0 || :
fi
rm -f -- "$pending/token" "$pending/rollback" "$pending/previous"
rmdir -- "$pending"
EOF
    if ! systemd-run --quiet --unit="$unit" --on-active=90s /bin/sh "$pending/rollback"; then
        rm -f -- "$pending/token" "$pending/rollback" "$pending/previous"
        rmdir -- "$pending"
        exit 1
    fi
fi
if ip link show starry0 >/dev/null 2>&1; then
    wg-quick down "$config"
fi
install -m 600 "$directory/starry0.conf" "$config"
if wg-quick up "$config"; then
    if [ -d /run/systemd/system ]; then
        systemctl enable wg-quick@starry0
    elif command -v rc-update >/dev/null; then
        cat > /etc/init.d/starry-wireguard <<EOF
#!/sbin/openrc-run
description="Starry WireGuard mesh"
depend() { need net; }
start() { ip link show starry0 >/dev/null 2>&1 || wg-quick up starry0; }
stop() { wg-quick down starry0; }
EOF
        chmod 755 /etc/init.d/starry-wireguard
        rc-update add starry-wireguard default
    fi
else
    if [ -d "$pending" ]; then
        systemctl start "$unit.service" || :
        exit 1
    fi
    if [ -f "$directory/previous" ]; then
        install -m 600 "$directory/previous" "$config"
        wg-quick up "$config"
    else
        rm -f -- "$config"
    fi
    exit 1
fi
"#;

const CONFIRM_SCRIPT: &str = r#"
set -eu
pending=/run/starry-wireguard-pending
[ -d "$pending" ] || exit 0
[ "$(cat "$pending/token")" = "$1" ] || { echo "WireGuard transaction has changed" >&2; exit 1; }
ip link show starry0 >/dev/null
unit=starry-wireguard-rollback-${1#.}
systemctl stop "$unit.timer"
if systemctl is-active --quiet "$unit.service"; then
    echo "WireGuard rollback is already running" >&2
    exit 1
fi
rm -f -- "$pending/token" "$pending/rollback" "$pending/previous"
rmdir -- "$pending"
"#;
