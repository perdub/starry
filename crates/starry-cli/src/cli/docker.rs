use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use clap::{Args, Subcommand};
use starry_core::{HostConfig, StarryConfig, load_tree};

mod import;

#[derive(Debug, Args)]
pub struct DockerArgs {
    #[command(subcommand)]
    action: DockerAction,
}

#[derive(Debug, Subcommand)]
enum DockerAction {
    /// List existing containers and their IDs before choosing what to import
    Discover {
        host: String,
        #[arg(default_value = ".")]
        path: PathBuf,
    },
    /// Upload the host's Compose configuration and install a Linux agent
    InstallAgent {
        host: String,
        #[arg(default_value = ".")]
        path: PathBuf,
        #[arg(long, default_value = "starry")]
        project: String,
        #[arg(long, default_value_t = 60, value_parser = clap::value_parser!(u64).range(1..))]
        interval: u64,
    },
    /// Reconcile Docker services on the current server
    Agent {
        host: String,
        #[arg(default_value = ".")]
        path: PathBuf,
        #[arg(long, default_value = "starry")]
        project: String,
        #[arg(long, default_value_t = 60, value_parser = clap::value_parser!(u64).range(1..))]
        interval: u64,
        #[arg(long)]
        once: bool,
    },
    /// Inspect containers on a host and print a YAML fragment
    Import {
        host: String,
        #[arg(default_value = ".")]
        path: PathBuf,
        /// Merge the imported fragment into the local configuration
        #[arg(long)]
        write: bool,
        /// Explicit names to include in the saved import
        #[arg(long = "container", required_if_eq("write", "true"))]
        containers: Vec<String>,
    },
    /// Record the identity of an existing container without restarting it
    Adopt {
        host: String,
        service: String,
        #[arg(default_value = ".")]
        path: PathBuf,
        #[arg(long)]
        container: Option<String>,
        #[arg(long, default_value = "starry")]
        project: String,
    },
    /// Print the Compose configuration for a host
    Render {
        host: String,
        #[arg(default_value = ".")]
        path: PathBuf,
    },
    /// Preview desired service hashes and observed container state without changing the host
    Plan {
        host: String,
        #[arg(default_value = ".")]
        path: PathBuf,
        #[arg(long, default_value = "starry")]
        project: String,
        /// Explicitly review replacement of one adopted service
        #[arg(long)]
        replace_adopted: Option<String>,
        /// Include the installed Compose agent's configuration in the plan
        #[arg(long, conflicts_with = "replace_adopted")]
        sync_agent: bool,
    },
    /// Apply a previously reviewed plan to a host
    Apply {
        host: String,
        #[arg(default_value = ".")]
        path: PathBuf,
        #[arg(long, default_value = "starry")]
        project: String,
        #[arg(long)]
        expect_plan: String,
        /// Replace the adopted service selected in the reviewed plan
        #[arg(long)]
        replace_adopted: Option<String>,
        /// Commit the healthy configuration to the installed Compose agent
        #[arg(long, conflicts_with = "replace_adopted")]
        sync_agent: bool,
    },
    /// Start services on a host over SSH using Docker Compose
    Up {
        host: String,
        #[arg(default_value = ".")]
        path: PathBuf,
        #[arg(long, default_value = "starry")]
        project: String,
    },
}

pub fn run(
    mut args: DockerArgs,
    ctx: &super::CliContext,
) -> Result<(), Box<dyn std::error::Error>> {
    let path = match &mut args.action {
        DockerAction::Discover { path, .. }
        | DockerAction::InstallAgent { path, .. }
        | DockerAction::Agent { path, .. }
        | DockerAction::Import { path, .. }
        | DockerAction::Adopt { path, .. }
        | DockerAction::Render { path, .. }
        | DockerAction::Plan { path, .. }
        | DockerAction::Apply { path, .. }
        | DockerAction::Up { path, .. } => path,
    };
    if path == Path::new(".") {
        *path = ctx.config_dir.clone();
    }
    match args.action {
        DockerAction::Discover { host, path } => {
            let config = StarryConfig::from_value(&load_tree(&path)?)?;
            let target = config.hosts.get(&host).ok_or("Unknown host")?;
            let mut command = ssh(target, &path)?;
            command.arg("docker ps --all --no-trunc --format 'table {{.Names}}\t{{.Image}}\t{{.Status}}\t{{.ID}}'");
            apply(&mut command, "")?;
        }
        DockerAction::InstallAgent {
            host,
            path,
            project,
            interval,
        } => {
            validate_project(&project)?;
            let config = StarryConfig::from_value(&load_tree(&path)?)?;
            let yaml = super::postgres::runtime_compose(&config, &host, &path)?;
            let mut command = ssh(&config.hosts[&host], &path)?;
            command.arg(privileged_script(
                INSTALL_AGENT_SCRIPT,
                &[&project, &interval.to_string()],
            ));
            apply(&mut command, &yaml)?;
        }
        DockerAction::Agent {
            host,
            path,
            project,
            interval,
            once,
        } => {
            run_agent(&host, &path, &project, interval, once)?;
        }
        DockerAction::Import {
            host,
            path,
            write,
            containers,
        } => {
            let config = StarryConfig::from_value(&load_tree(&path)?)?;
            let target = config.hosts.get(&host).ok_or("Unknown host")?;
            let fragment = import::inspect(ssh(target, &path)?, &host, &containers)?.fragment;
            eprintln!(
                "Environment values are omitted. Review the imported settings before adoption."
            );
            let yaml = serde_yaml_ng::to_string(&fragment)?;
            if write {
                let overlay = serde_yaml_ng::from_str(&yaml)?;
                starry_core::tree::add_overlay(&path, &overlay, |tree| {
                    StarryConfig::from_value(tree).map(|_| ())
                })?;
            } else {
                print!("{yaml}");
            }
        }
        DockerAction::Adopt {
            host,
            service,
            path,
            container,
            project,
        } => {
            let original = container.as_deref().unwrap_or(&service);
            validate_token(original)?;
            validate_token(&service)?;
            validate_project(&project)?;
            let config = StarryConfig::from_value(&load_tree(&path)?)?;
            let compose = config.compose_for(&host)?;
            let desired = compose["services"].get(&service).ok_or("Unknown service")?;
            let target = &config.hosts[&host];
            let imported = import::inspect(ssh(target, &path)?, &host, &[original.to_owned()])?;
            let source = imported.fragment["services"]
                .get(original)
                .ok_or("Unknown source container")?;
            let desired: serde_json::Value = serde_yaml_ng::from_value(desired.clone())?;
            if desired["volumes"] != source["volumes"] || desired["ports"] != source["ports"] {
                return Err(
                    "Adoption requires the original mounts and published ports from docker import"
                        .into(),
                );
            }
            for (name, value) in imported.fragment["volumes"]
                .as_object()
                .into_iter()
                .flatten()
            {
                if desired["volumes"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|mount| mount["source"].as_str() == Some(name))
                    && serde_yaml_ng::to_value(value)? != compose["volumes"][name]
                {
                    return Err(
                        "Adoption requires the existing Docker volumes to be external".into(),
                    );
                }
            }
            let mut command = ssh(target, &path)?;
            let id = imported
                .ids
                .get(original)
                .ok_or("Unknown source container ID")?;
            command.arg(privileged_script(ADOPT_SCRIPT, &[&project, &service, id]));
            apply(&mut command, "")?;
        }
        DockerAction::Render { host, path } => {
            let config = StarryConfig::from_value(&load_tree(path)?)?;
            print!("{}", serde_yaml_ng::to_string(&config.compose_for(&host)?)?);
        }
        DockerAction::Plan {
            host,
            path,
            project,
            replace_adopted,
            sync_agent,
        } => {
            validate_project(&project)?;
            let config = StarryConfig::from_value(&load_tree(&path)?)?;
            let yaml = super::postgres::runtime_compose(&config, &host, &path)?;
            let mut command = ssh(&config.hosts[&host], &path)?;
            command.arg(plan_command(
                &project,
                "",
                replace_adopted.as_deref(),
                sync_agent,
                "",
            )?);
            apply(&mut command, &yaml)?;
        }
        DockerAction::Apply {
            host,
            path,
            project,
            expect_plan,
            replace_adopted,
            sync_agent,
        } => {
            validate_project(&project)?;
            if expect_plan.len() != 64 || !expect_plan.bytes().all(|byte| byte.is_ascii_hexdigit())
            {
                return Err("Expected plan must be a SHA-256 token from docker plan".into());
            }
            let config = StarryConfig::from_value(&load_tree(&path)?)?;
            let yaml = super::postgres::runtime_compose(&config, &host, &path)?;
            let mut command = ssh(&config.hosts[&host], &path)?;
            command.arg(plan_command(
                &project,
                &expect_plan,
                replace_adopted.as_deref(),
                sync_agent,
                "",
            )?);
            apply(&mut command, &yaml)?;
        }
        DockerAction::Up {
            host,
            path,
            project,
        } => {
            let config = StarryConfig::from_value(&load_tree(&path)?)?;
            let yaml = super::postgres::runtime_compose(&config, &host, &path)?;
            let target = &config.hosts[&host];
            validate_project(&project)?;
            let mut command = ssh(target, &path)?;
            command.arg(format!(
                "if [ -d /var/lib/starry/migrations/{project} ]; then echo 'Project has a pending database migration' >&2; exit 1; fi; for entry in /var/lib/starry/adopted-{project}/*; do if [ -f \"$entry\" ]; then echo 'Project has adopted containers; use docker apply' >&2; exit 1; fi; done; docker compose --project-name {project} -f - up -d"
            ));
            apply(&mut command, &yaml)?;
        }
    }
    Ok(())
}

pub(super) fn plan_command(
    project: &str,
    token: &str,
    replacement: Option<&str>,
    sync_agent: bool,
    migration: &str,
) -> Result<String, &'static str> {
    let service = replacement.unwrap_or_default();
    if replacement.is_some() {
        validate_token(service)?;
    }
    if !migration.is_empty()
        && (migration.len() != 64 || !migration.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return Err("Invalid database migration token");
    }
    let adopted = format!("/var/lib/starry/adopted-{project}");
    let ordinary = format!("sh -c '{PLAN_SCRIPT}' -- {project} '{token}' '' no '{migration}'");
    let sync = if sync_agent { "yes" } else { "no" };
    let managed = privileged_script(PLAN_SCRIPT, &[project, token, service, sync, migration]);
    if replacement.is_some() || sync_agent {
        Ok(managed)
    } else {
        Ok(format!(
            "for entry in {adopted}/*; do if [ -f \"$entry\" ]; then {managed}; exit $?; fi; done; {ordinary}"
        ))
    }
}

const PLAN_SCRIPT: &str = r#"
set -eu
project=$1
expected=${2:-}
replacement=${3:-}
sync=${4:-no}
migration=${5:-}
registry=/var/lib/starry/adopted-$project
if [ -d "$registry" ]; then
    exec 8<"$registry"
    flock -w 60 8 || { echo "Another project operation is running" >&2; exit 1; }
fi
pending=/var/lib/starry/migrations/$project
if [ -d "$pending" ]; then
    [ -n "$migration" ] && [ "$(cat "$pending/plan")" = "$migration" ] || {
        echo "Project has a pending database migration" >&2; exit 1;
    }
fi
workdir=$PWD
agent_hash=
if [ "$sync" = yes ]; then
    workdir=/etc/starry/$project
    [ -d "$registry" ] && [ -f "$workdir/reconcile-lock" ] && [ -f "$workdir/compose.yaml" ] || {
        echo "Install or upgrade the Compose agent before using --sync-agent" >&2
        exit 1
    }
    agent_hash=$(sha256sum < "$workdir/compose.yaml")
fi
manifest=$(mktemp)
trap "rm -f -- \"$manifest\"" EXIT
cat > "$manifest"
compose() { docker compose --project-directory "$workdir" --project-name "$project" -f "$manifest" "$@"; }
desired=$(compose config --hash "*")
observed=$(docker ps -a --filter "label=com.docker.compose.project=$project" --format "{{.Label \"com.docker.compose.service\"}} {{.Label \"com.docker.compose.config-hash\"}} {{.State}} {{.ID}}")
observed=$(printf "%s\n" "$observed" | LC_ALL=C sort)
adopted=$(
    for entry in "$registry"/*; do
        [ -f "$entry" ] || continue
        service=${entry##*/}
        id=$(cat "$entry")
        status=$(docker container inspect --format "{{.State.Status}} {{.State.StartedAt}}" "$id") || exit 1
        printf "%s %s %s\n" "$service" "$id" "$status"
    done
)
if [ -n "$replacement" ]; then
    [ -f "$registry/$replacement" ] || { echo "Service is not adopted" >&2; exit 1; }
    printf "%s\n" "$desired" | awk -v service="$replacement" "\$1 == service { found=1 } END { exit !found }" ||
        { echo "Replacement service is missing from the manifest" >&2; exit 1; }
    existing=$(compose ps --all --quiet "$replacement")
    [ -z "$existing" ] || { echo "A Compose container already exists for the replacement" >&2; exit 1; }
fi
manifest_hash=$(sha256sum < "$manifest")
[ "$sync" = no ] || [ -z "$adopted" ] || { echo "Replace remaining adopted containers before syncing the agent" >&2; exit 1; }
token=$(printf "%s\n" "$project" "$manifest_hash" "$desired" "$observed" "$adopted" "$replacement" "$sync" "$agent_hash" | sha256sum)
token=${token%% *}
if [ -n "$expected" ]; then
    [ "$expected" = "$token" ] || { echo "Plan has changed; run docker plan again" >&2; exit 1; }
    exec 9>"$HOME/.starry-compose-$project.lock"
    flock -n 9 || { echo "Another apply is running for this project" >&2; exit 1; }
    current=$(docker ps -a --filter "label=com.docker.compose.project=$project" --format "{{.Label \"com.docker.compose.service\"}} {{.Label \"com.docker.compose.config-hash\"}} {{.State}} {{.ID}}")
    current=$(printf "%s\n" "$current" | LC_ALL=C sort)
    [ "$current" = "$observed" ] || { echo "Container state has changed; run docker plan again" >&2; exit 1; }
    if [ -n "$replacement" ]; then
        id=$(cat "$registry/$replacement")
        status=$(docker container inspect --format "{{.State.Status}}" "$id")
        case "$status" in running|exited|created) ;; *) echo "Unsupported adopted container state: $status" >&2; exit 1 ;; esac
        policy=$(docker container inspect --format "{{.HostConfig.RestartPolicy.Name}} {{.HostConfig.RestartPolicy.MaximumRetryCount}}" "$id")
        restart=${policy%% *}
        retries=${policy#* }
        case "$restart:$retries" in
            on-failure:0) ;;
            on-failure:*) restart=$restart:$retries ;;
            :*) restart=no ;;
        esac
        compose pull "$replacement"
        changed=no
        recover() {
            result=$?
            trap - EXIT
            if [ "$changed" = yes ]; then
                compose rm -sf "$replacement" || echo "Could not remove the failed replacement" >&2
                docker update --restart="$restart" "$id" || echo "Could not restore the original restart policy" >&2
                if [ "$status" = running ]; then
                    docker start "$id" || echo "Could not restart the original container" >&2
                fi
            fi
            rm -f -- "$manifest"
            exit "$result"
        }
        trap recover EXIT
        trap "exit 1" HUP INT TERM
        changed=yes
        docker update --restart=no "$id"
        if [ "$status" = running ]; then docker stop "$id"; fi
        compose up --detach --no-deps --wait --wait-timeout 60 "$replacement"
        install -d -m 755 "$registry/replaced"
        mv -f -- "$registry/$replacement" "$registry/replaced/$replacement"
        changed=no
        printf "Replaced %s; original container %s is retained\n" "$replacement" "$id"
        exit 0
    fi
    if [ -n "$adopted" ]; then
        set --
        managed=no
        while read -r service hash; do
            [ -n "$service" ] || continue
            if [ -f "$registry/$service" ]; then
                id=$(cat "$registry/$service")
                if [ "$(docker container inspect --format "{{.State.Status}}" "$id")" = exited ]; then
                    docker start "$id"
                fi
            else
                managed=yes
            fi
        done <<EOF
$desired
EOF
        # Compose must not start a parallel container for an adopted service.
        while read -r service hash; do
            [ -n "$service" ] || continue
            if [ -f "$registry/$service" ]; then
                [ -z "$(compose ps --all --quiet "$service")" ] || {
                    echo "A Compose container already exists for an adopted service" >&2
                    exit 1
                }
                set -- "$@" --scale "$service=0"
            fi
        done <<EOF
$desired
EOF
        if [ "$managed" = yes ]; then compose up --detach --wait --wait-timeout 60 "$@"; fi
        exit 0
    fi
    umask 077
    state="$HOME/.local/state/starry/$project"
    last_good="$state/last-good.yaml"
    if [ "$sync" = yes ]; then
        state=$workdir
        last_good="$state/compose.yaml"
    fi
    mkdir -p "$state"
    staged=$(mktemp "$state/.manifest.XXXXXX")
    trap "rm -f -- \"$manifest\" \"$staged\"" EXIT
    cat "$manifest" > "$staged"
    if compose up --detach --wait --wait-timeout 60 && mv -f -- "$staged" "$last_good"; then
        exit 0
    elif [ -f "$last_good" ]; then
        echo "Apply failed; restoring the last successful Compose configuration" >&2
        if ! docker compose --project-directory "$workdir" --project-name "$project" -f "$last_good" up --detach --wait --wait-timeout 60; then
            echo "Rollback failed; manual recovery is required" >&2
        fi
        exit 1
    else
        echo "Apply failed; no previous successful Compose configuration is available" >&2
        exit 1
    fi
fi
printf "%s\n" "$desired" | while read -r service hash; do
    [ -n "$service" ] || continue
    matches=$(printf "%s\n" "$observed" | awk -v service="$service" "\$1 == service { print \$2, \$3 }")
    if [ "$service" = "$replacement" ]; then
        action=replace-adopted
    elif [ -f "$registry/$service" ]; then
        action=adopted
    elif [ -z "$matches" ]; then
        action=create
    elif [ "$matches" = "$hash running" ]; then
        action=unchanged
    else
        action=reconcile
    fi
    printf "%s %s\n" "$action" "$service"
done
printf "plan %s\n" "$token"
"#;

const ADOPT_SCRIPT: &str = r#"
set -eu
project=$1 service=$2 source=$3
directory=/var/lib/starry/adopted-$project
install -d -m 755 /var/lib/starry "$directory"
exec 8<"$directory"
flock -n 8 || { echo "Another adoption operation is running" >&2; exit 1; }
[ ! -e "/etc/starry/$project/compose.yaml" ] || {
    echo "Disable and remove the existing Compose agent configuration before adoption" >&2
    exit 1
}
id=$(docker container inspect --format "{{.Id}}" "$source")
temporary=$(mktemp "$directory/.entry.XXXXXX")
trap "rm -f -- \"$temporary\"" EXIT
printf "%s\n" "$id" > "$temporary"
if ! ln "$temporary" "$directory/$service"; then
    [ "$(cat "$directory/$service")" = "$id" ] || {
        echo "Service is already associated with another container" >&2
        exit 1
    }
fi
printf "Adopted %s as %s without restarting it\n" "$id" "$service"
"#;

const INSTALL_AGENT_SCRIPT: &str = r#"
set -eu
project=$1 interval=$2
registry=/var/lib/starry/adopted-$project
install -d -m 755 /var/lib/starry "$registry"
exec 8<"$registry"
flock -n 8 || { echo "Another adoption operation is running" >&2; exit 1; }
[ ! -d "/var/lib/starry/migrations/$project" ] || {
    echo "Project has a pending database migration" >&2; exit 1;
}
for entry in "$registry"/*; do
    if [ -f "$entry" ]; then
        echo "Replace remaining adopted containers before installing the Compose agent" >&2
        exit 1
    fi
done
if [ -d /run/systemd/system ]; then
    init=systemd
elif command -v rc-service >/dev/null && command -v supervise-daemon >/dev/null; then
    init=openrc
else
    echo "Agent installation requires systemd or OpenRC" >&2
    exit 1
fi
docker=$(command -v docker)
case "$docker" in /*) ;; *) exit 1 ;; esac
umask 077
directory=/etc/starry/$project
mkdir -p "$directory"
temporary=$(mktemp "$directory/compose.XXXXXX")
trap "rm -f -- \"$temporary\"" EXIT
cat > "$temporary"
"$docker" compose --project-name "$project" -f "$temporary" config --quiet
mv -f -- "$temporary" "$directory/compose.yaml"
unit=starry-docker-$project
mkdir -p /usr/local/libexec
runner=/usr/local/libexec/$unit
cat > "$runner" <<EOF
#!/bin/sh
set -eu
exec 8<"$registry"
flock -n 8 || exit 0
[ ! -d "/var/lib/starry/migrations/$project" ] || exit 0
"$docker" compose --project-name "$project" -f "$directory/compose.yaml" pull --ignore-pull-failures || true
"$docker" compose --project-name "$project" -f "$directory/compose.yaml" up -d --pull never
EOF
chmod 755 "$runner"
if [ "$init" = openrc ]; then
    loop=$runner-loop
    cat > "$loop" <<EOF
#!/bin/sh
while :; do
    "$runner"
    sleep "$interval"
done
EOF
    chmod 755 "$loop"
    cat > "/etc/init.d/$unit" <<EOF
#!/sbin/openrc-run
description="Reconcile Starry Docker services ($project)"
supervisor=supervise-daemon
respawn_delay=5
command="$loop"
depend() { need docker; use net; }
EOF
    chmod 755 "/etc/init.d/$unit"
    rc-update add "$unit" default
    exec 8<&-
    rc-service "$unit" restart
    touch "$directory/reconcile-lock"
    exit
fi
cat > "/etc/systemd/system/$unit.service" <<EOF
[Unit]
Description=Reconcile Starry Docker services ($project)
After=docker.service network-online.target
Requires=docker.service

[Service]
Type=oneshot
ExecStart=$runner
EOF
cat > "/etc/systemd/system/$unit.timer" <<EOF
[Unit]
Description=Schedule Starry Docker reconciliation ($project)

[Timer]
OnBootSec=15s
OnUnitInactiveSec=${interval}s

[Install]
WantedBy=timers.target
EOF
systemctl daemon-reload
systemctl enable "$unit.timer"
exec 8<&-
systemctl restart "$unit.timer"
systemctl start "$unit.service"
touch "$directory/reconcile-lock"
"#;

fn validate_token(value: &str) -> Result<(), &'static str> {
    if value.starts_with(|c: char| c.is_ascii_alphanumeric())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
    {
        Ok(())
    } else {
        Err("Invalid Docker name")
    }
}

pub(super) fn validate_project(value: &str) -> Result<(), &'static str> {
    validate_token(value)?;
    if value
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-_".contains(&b))
    {
        Ok(())
    } else {
        Err("Invalid Docker Compose project name")
    }
}

fn run_agent(
    host: &str,
    path: &Path,
    project: &str,
    interval: u64,
    once: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    validate_project(project)?;
    loop {
        let result = (|| {
            let registry = Path::new("/var/lib/starry").join(format!("adopted-{project}"));
            match std::fs::read_dir(registry) {
                Ok(entries) => {
                    for entry in entries {
                        let entry = entry?;
                        if !entry.file_name().to_string_lossy().starts_with('.')
                            && entry.file_type()?.is_file()
                        {
                            return Err("Project has adopted containers; use docker apply".into());
                        }
                    }
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
            let config = StarryConfig::from_value(&load_tree(path)?)?;
            let yaml = super::postgres::runtime_compose(&config, host, path)?;
            let project_arg = format!("--project-name={project}");
            let mut pull = Command::new("docker");
            pull.args([
                "compose",
                &project_arg,
                "-f",
                "-",
                "pull",
                "--ignore-pull-failures",
            ]);
            if let Err(error) = apply(&mut pull, &yaml) {
                eprintln!("Image pull failed; trying cached images: {error}");
            }
            let mut command = Command::new("docker");
            command.args([
                "compose",
                &project_arg,
                "-f",
                "-",
                "up",
                "-d",
                "--pull",
                "never",
            ]);
            apply(&mut command, &yaml)
        })();
        if once {
            return result;
        }
        if let Err(error) = result {
            eprintln!("Failed to apply configuration: {error}");
        }
        std::thread::sleep(std::time::Duration::from_secs(interval));
    }
}

pub(super) fn apply(command: &mut Command, yaml: &str) -> Result<(), Box<dyn std::error::Error>> {
    let mut child = command.stdin(Stdio::piped()).spawn()?;
    let written = child
        .stdin
        .take()
        .expect("piped stdin")
        .write_all(yaml.as_bytes());
    let status = child.wait()?;
    if !status.success() {
        return Err(format!("Command exited with {status}").into());
    }
    written?;
    Ok(())
}

pub(super) struct SshCommand {
    command: Command,
    _key: Option<tempfile::NamedTempFile>,
}

impl std::ops::Deref for SshCommand {
    type Target = Command;

    fn deref(&self) -> &Command {
        &self.command
    }
}

impl std::ops::DerefMut for SshCommand {
    fn deref_mut(&mut self) -> &mut Command {
        &mut self.command
    }
}

pub(super) fn ssh(
    target: &HostConfig,
    path: &Path,
) -> Result<SshCommand, Box<dyn std::error::Error>> {
    ssh_mode(target, path, false)
}

pub(super) fn ssh_mode(
    target: &HostConfig,
    path: &Path,
    tty: bool,
) -> Result<SshCommand, Box<dyn std::error::Error>> {
    let key = target
        .ssh
        .key
        .as_deref()
        .ok_or("Set ssh.key to the path of a local private key")?;
    let mut temporary = None;
    let key_path = if key.contains("-----BEGIN ") {
        let mut file = tempfile::NamedTempFile::new()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            file.as_file()
                .set_permissions(std::fs::Permissions::from_mode(0o600))?;
        }
        file.write_all(key.as_bytes())?;
        let file_path = file.path().to_path_buf();
        temporary = Some(file);
        file_path
    } else {
        path.join(key)
    };
    if !key_path.is_file() {
        return Err("ssh.key does not point to a local key file".into());
    }
    let mut command = Command::new("ssh");
    command
        .args([
            if tty { "-tt" } else { "-T" },
            "-o",
            "BatchMode=yes",
            "-o",
            "StrictHostKeyChecking=yes",
            "-i",
        ])
        .arg(key_path)
        .args([
            "-p",
            &target.ssh.port.to_string(),
            "-l",
            &target.ssh.login,
            "--",
            &target.address,
        ]);
    Ok(SshCommand {
        command,
        _key: temporary,
    })
}

pub(super) fn privileged_script(script: &str, arguments: &[&str]) -> String {
    let quote = |value: &str| format!("'{}'", value.replace('\'', "'\"'\"'"));
    let args = arguments
        .iter()
        .map(|arg| quote(arg))
        .collect::<Vec<_>>()
        .join(" ");
    let command = format!("sh -c {} -- {args}", quote(script));
    format!("if [ \"$(id -u)\" -eq 0 ]; then exec {command}; else exec sudo -n {command}; fi")
}
