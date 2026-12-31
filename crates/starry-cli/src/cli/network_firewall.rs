use std::path::Path;

use starry_core::{HostConfig, firewall::HostFirewall};

use super::docker::{apply, privileged_script, ssh};

pub fn apply_rules(
    host: &HostConfig,
    config_dir: &Path,
    policy: &HostFirewall,
) -> Result<(), Box<dyn std::error::Error>> {
    let nonce = tempfile::NamedTempFile::new()?;
    let transaction = nonce
        .path()
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_prefix('.'))
        .ok_or("Could not allocate a firewall transaction ID")?;
    let mut command = ssh(host, config_dir)?;
    command.arg(privileged_script(STAGE, &[transaction]));
    apply(&mut command, &policy.render()?)?;

    let mut confirm = ssh(host, config_dir)?;
    confirm.arg(privileged_script(CONFIRM, &[transaction]));
    apply(&mut confirm, "")
}

const STAGE: &str = r#"
set -eu
umask 077
exec 9>/run/starry-firewall.lock
flock -n 9 || { echo "Another firewall operation is running" >&2; exit 1; }
[ -d /run/systemd/system ] || { echo "Firewall rollback requires systemd" >&2; exit 1; }
pending=/run/starry-firewall-pending
mkdir -m 700 "$pending"
armed=no
cleanup() {
    if [ "$armed" = no ]; then
        rm -f -- "$pending/token" "$pending/previous" "$pending/batch" "$pending/rules" "$pending/rollback"
        rmdir -- "$pending"
    fi
}
trap cleanup EXIT
printf "%s\n" "$1" > "$pending/token"
cat > "$pending/rules"
if nft list table inet starry_guard > "$pending/previous" 2>/dev/null; then
    test -f /var/lib/starry/firewall-managed ||
        { echo "Refusing to overwrite an unmanaged starry_guard table" >&2; exit 1; }
    printf "delete table inet starry_guard\n" > "$pending/batch"
else
    : > "$pending/batch"
fi
cat "$pending/rules" >> "$pending/batch"
nft --check --file "$pending/batch"
cat > "$pending/rollback" <<EOF
set -eu
exec 9>/run/starry-firewall.lock
flock 9
test -r "$pending/token" || exit 0
test "\$(cat "$pending/token")" = "$1" || exit 0
if nft list table inet starry_guard >/dev/null 2>&1; then
    printf "delete table inet starry_guard\n" > "$pending/batch"
else
    : > "$pending/batch"
fi
cat "$pending/previous" >> "$pending/batch"
nft --file "$pending/batch"
rm -f -- "$pending/token" "$pending/previous" "$pending/batch" "$pending/rules" "$pending/rollback"
rmdir -- "$pending"
EOF
systemd-run --quiet --unit="starry-firewall-rollback-$1" --on-active=60s /bin/sh "$pending/rollback"
armed=yes
nft --file "$pending/batch"
"#;

const CONFIRM: &str = r#"
set -eu
umask 077
exec 9>/run/starry-firewall.lock
flock -n 9 || { echo "Firewall rollback is already running" >&2; exit 1; }
pending=/run/starry-firewall-pending
[ "$(cat "$pending/token")" = "$1" ] || { echo "Firewall transaction is no longer pending" >&2; exit 1; }
nft list table inet starry_guard >/dev/null
install -d -m 755 /var/lib/starry
touch /var/lib/starry/firewall-managed
systemctl stop "starry-firewall-rollback-$1.timer"
rm -f -- "$pending/token" "$pending/previous" "$pending/batch" "$pending/rules" "$pending/rollback"
rmdir -- "$pending"
"#;
