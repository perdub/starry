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
    },
    /// Hand an existing container over to a Compose service with rollback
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
        DockerAction::InstallAgent { path, .. }
        | DockerAction::Agent { path, .. }
        | DockerAction::Import { path, .. }
        | DockerAction::Adopt { path, .. }
        | DockerAction::Render { path, .. }
        | DockerAction::Up { path, .. } => path,
    };
    if path == Path::new(".") {
        *path = ctx.config_dir.clone();
    }
    match args.action {
        DockerAction::InstallAgent {
            host,
            path,
            project,
            interval,
        } => {
            validate_project(&project)?;
            let config = StarryConfig::from_value(&load_tree(&path)?)?;
            let yaml = serde_yaml_ng::to_string(&config.compose_for(&host)?)?;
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
        DockerAction::Import { host, path, write } => {
            let config = StarryConfig::from_value(&load_tree(&path)?)?;
            let target = config.hosts.get(&host).ok_or("Unknown host")?;
            let fragment = import::inspect(ssh(target, &path)?, &host)?;
            eprintln!(
                "Review imported environment values and unsupported Docker settings before adoption."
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
            let imported = import::inspect(ssh(target, &path)?, &host)?;
            let source = imported["services"][&host]
                .get(original)
                .ok_or("Unknown source container")?;
            let desired: serde_json::Value = serde_yaml_ng::from_value(desired.clone())?;
            if desired["volumes"] != source["volumes"] || desired["ports"] != source["ports"] {
                return Err(
                    "Adoption requires the original mounts and published ports from docker import"
                        .into(),
                );
            }
            for (name, value) in imported["volumes"].as_object().into_iter().flatten() {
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
            command.arg(format!(
                "sh -c '{}' -- {project} {service} {original}",
                ADOPT_SCRIPT
            ));
            apply(&mut command, &serde_yaml_ng::to_string(&compose)?)?;
        }
        DockerAction::Render { host, path } => {
            let config = StarryConfig::from_value(&load_tree(path)?)?;
            print!("{}", serde_yaml_ng::to_string(&config.compose_for(&host)?)?);
        }
        DockerAction::Up {
            host,
            path,
            project,
        } => {
            let config = StarryConfig::from_value(&load_tree(&path)?)?;
            let yaml = serde_yaml_ng::to_string(&config.compose_for(&host)?)?;
            let target = &config.hosts[&host];
            validate_project(&project)?;
            let mut command = ssh(target, &path)?;
            command.arg(format!(
                "docker compose --project-name {project} -f - up -d"
            ));
            apply(&mut command, &yaml)?;
        }
    }
    Ok(())
}

const ADOPT_SCRIPT: &str = r#"
set -eu
project=$1 service=$2 source=$3
directory=$(mktemp -d)
compose() { docker compose --project-name "$project" -f "$directory/compose.yaml" "$@"; }
rollback=false running=false id=
cleanup() {
    status=$?
    trap - EXIT
    if [ "$rollback" = true ]; then
        compose rm --stop --force "$service" || status=1
        if [ "$running" = true ]; then docker start "$id" || status=1; fi
    fi
    rm -f -- "$directory/compose.yaml"
    rmdir -- "$directory"
    exit "$status"
}
trap cleanup EXIT
trap "exit 1" HUP INT TERM
cat > "$directory/compose.yaml"
compose config --quiet
existing=$(compose ps --all --quiet "$service")
[ -z "$existing" ] || { echo "Target service already exists" >&2; exit 1; }
id=$(docker container inspect --format "{{.Id}}" "$source")
running=$(docker container inspect --format "{{.State.Running}}" "$id")
compose pull "$service"
rollback=true
if [ "$running" = true ]; then docker stop "$id"; fi
compose up --detach --no-deps --wait --wait-timeout 60 "$service"
rollback=false
echo "Adoption succeeded. The original container is retained."
"#;

const INSTALL_AGENT_SCRIPT: &str = r#"
set -eu
project=$1 interval=$2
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
if [ "$init" = openrc ]; then
    mkdir -p /usr/local/libexec
    runner=/usr/local/libexec/$unit
    cat > "$runner" <<EOF
#!/bin/sh
while :; do
    "$docker" compose --project-name "$project" -f "$directory/compose.yaml" pull --ignore-pull-failures
    "$docker" compose --project-name "$project" -f "$directory/compose.yaml" up -d --pull never
    sleep "$interval"
done
EOF
    chmod 755 "$runner"
    cat > "/etc/init.d/$unit" <<EOF
#!/sbin/openrc-run
description="Reconcile Starry Docker services ($project)"
supervisor=supervise-daemon
respawn_delay=5
command="$runner"
depend() { need docker; use net; }
EOF
    chmod 755 "/etc/init.d/$unit"
    rc-update add "$unit" default
    rc-service "$unit" restart
    exit
fi
cat > "/etc/systemd/system/$unit.service" <<EOF
[Unit]
Description=Reconcile Starry Docker services ($project)
After=docker.service network-online.target
Requires=docker.service

[Service]
Type=oneshot
ExecStartPre=-$docker compose --project-name $project -f $directory/compose.yaml pull --ignore-pull-failures
ExecStart=$docker compose --project-name $project -f $directory/compose.yaml up -d --pull never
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
systemctl restart "$unit.timer"
systemctl start "$unit.service"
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

fn validate_project(value: &str) -> Result<(), &'static str> {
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
            let config = StarryConfig::from_value(&load_tree(path)?)?;
            let yaml = serde_yaml_ng::to_string(&config.compose_for(host)?)?;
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
            "-T",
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
