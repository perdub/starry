use clap::{Args, Subcommand};
use starry_core::{StarryConfig, load_tree};

use super::{CliContext, docker};

#[derive(Debug, Args)]
pub struct BackupArgs {
    host: String,
    #[command(subcommand)]
    action: Action,
}

#[derive(Debug, Subcommand)]
enum Action {
    /// List local backup IDs
    List,
    /// Archive a stopped service's existing named Docker volume
    Run { volume: String },
    /// Verify a local archive checksum and structure
    Verify { id: String },
    /// Restore a local archive into a new named volume
    Restore { id: String, volume: String },
}

pub fn run(args: BackupArgs, ctx: &CliContext) -> Result<(), Box<dyn std::error::Error>> {
    let config = StarryConfig::from_value(&load_tree(&ctx.config_dir)?)?;
    let target = config.hosts.get(&args.host).ok_or("Unknown backup host")?;
    let arguments: Vec<&str> = match &args.action {
        Action::List => vec!["list"],
        Action::Run { volume } => vec!["run", volume],
        Action::Verify { id } => vec!["verify", id],
        Action::Restore { id, volume } => vec!["restore", id, volume],
    };
    for argument in &arguments[1..] {
        if !argument.starts_with(|c: char| c.is_ascii_alphanumeric())
            || !argument
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"_.-".contains(&byte))
        {
            return Err("Invalid backup or volume name".into());
        }
    }
    let mut command = docker::ssh(target, &ctx.config_dir)?;
    command.arg(docker::privileged_script(BACKUP_SCRIPT, &arguments));
    docker::apply(&mut command, "")
}

const BACKUP_SCRIPT: &str = r#"
set -eu
umask 077
directory=/var/lib/starry/backups
install -d -m 700 "$directory"
exec 9>"$directory/.lock"
flock -n 9 || { echo "Another backup operation is running" >&2; exit 1; }
verify() {
    cd "$directory/$1"
    sha256sum -c checksum >/dev/null
    tar -tzf volume.tar.gz >/dev/null
}
case "$1" in
    list)
        for item in "$directory"/*; do
            [ -f "$item/checksum" ] || continue
            printf "%s\n" "${item##*/}"
        done
        ;;
    run)
        volume=$2
        docker volume inspect "$volume" >/dev/null
        running=$(docker ps -q --filter "volume=$volume")
        [ -z "$running" ] || { echo "Stop containers using this volume before backing it up" >&2; exit 1; }
        staging=$(mktemp -d "$directory/.staging.XXXXXX")
        trap "rm -f -- \"$staging/volume.tar.gz\" \"$staging/checksum\"; rmdir -- \"$staging\" 2>/dev/null || true" EXIT
        docker run --rm --network none --read-only --mount "type=volume,source=$volume,target=/data,readonly" alpine:3 tar -czf - -C /data . > "$staging/volume.tar.gz"
        (cd "$staging"; sha256sum volume.tar.gz > checksum; tar -tzf volume.tar.gz >/dev/null)
        id=$(date -u +%Y%m%dT%H%M%SZ)-${staging##*.}
        mv -T -- "$staging" "$directory/$id"
        printf "%s\n" "$id"
        ;;
    verify)
        verify "$2"
        printf "Verified %s\n" "$2"
        ;;
    restore)
        id=$2 volume=$3
        verify "$id"
        if docker volume inspect "$volume" >/dev/null 2>&1; then
            echo "Restore requires a new volume name" >&2
            exit 1
        fi
        marker=$(mktemp "$directory/.restore.XXXXXX")
        trap "rm -f -- \"$marker\"" EXIT
        token=${marker##*/}
        created=$(docker volume create --label "starry.restore=$token" "$volume")
        owner=$(docker volume inspect --format "{{index .Labels \"starry.restore\"}}" "$created")
        [ "$owner" = "$token" ] || { echo "Restore target appeared during volume creation" >&2; exit 1; }
        if ! docker run --rm -i --network none --read-only --mount "type=volume,source=$created,target=/data" alpine:3 tar -xzf - -C /data < "$directory/$id/volume.tar.gz"; then
            echo "Restore failed; inspect the incomplete volume before retrying" >&2
            exit 1
        fi
        printf "Restored %s into %s\n" "$id" "$created"
        ;;
esac
"#;
