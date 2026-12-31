use std::fs;
use std::path::PathBuf;

use clap::{Args, Subcommand, ValueEnum};
use starry_core::{
    HostConfig, StarryConfig, StarryError, collect_status, load_tree, run_monitor_loop, run_ssh,
    upload_bytes,
};

use super::CliContext;
use crate::embedded::{EMBEDDED_AGENT, has_embedded_agent};

#[derive(Debug, Args)]
#[command(
    about = "Server daemon starry-agent: info, deploy over SSH, status, and monitoring",
    after_help = "\
Examples:
  starry agent info
  starry agent status --format json
  starry agent deploy bocchi
  starry agent deploy --all
  starry agent run --interval 15"
)]
pub struct AgentArgs {
    #[command(subcommand)]
    pub action: AgentAction,
}

#[derive(Debug, Subcommand)]
pub enum AgentAction {
    /// Query the deployed agent through SSH
    RemoteStatus {
        host: String,
        /// Report protocol capabilities instead of host status
        #[arg(long)]
        capabilities: bool,
    },
    /// Show whether the starry-agent binary is embedded in this CLI
    Info,

    /// Upload embedded starry-agent over SSH and enable its systemd unit
    Deploy {
        /// Host name from configuration
        host: Option<String>,

        /// Deploy to all hosts in configuration
        #[arg(long)]
        all: bool,

        /// Path to an external starry-agent binary (instead of embedded bytes)
        #[arg(long)]
        agent_bin: Option<PathBuf>,

        /// Remote installation path
        #[arg(long, default_value = "/usr/local/bin/starry-agent")]
        remote_path: String,

        /// Only copy the binary; do not install or start the systemd service
        #[arg(long)]
        no_service: bool,
    },

    /// Show local host status and discovered network interfaces
    Status {
        /// Output format
        #[arg(short, long, value_enum, default_value_t = AgentFormat::Text)]
        format: AgentFormat,
    },

    /// Run local monitoring loop (prints JSON snapshots every N seconds)
    Run {
        /// Polling interval in seconds
        #[arg(long, default_value_t = 15)]
        interval: u64,
    },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum AgentFormat {
    Text,
    Json,
}

pub fn run(args: AgentArgs, ctx: &CliContext) -> Result<(), Box<dyn std::error::Error>> {
    match args.action {
        AgentAction::RemoteStatus { host, capabilities } => {
            let config = StarryConfig::from_value(&load_tree(&ctx.config_dir)?)?;
            let target = config
                .hosts
                .get(&host)
                .ok_or_else(|| StarryError::KeyNotFound(format!("hosts.{host}")))?;
            let operation = if capabilities {
                "capabilities"
            } else {
                "status"
            };
            let command = super::docker::privileged_script(
                "exec /usr/local/bin/starry-agent request \"$1\"",
                &[operation],
            );
            print!(
                "{}",
                run_ssh(&with_key_contents(target, &ctx.config_dir)?, &command)?
            );
            Ok(())
        }
        AgentAction::Info => {
            if has_embedded_agent() {
                println!(
                    "embedded starry-agent: yes ({} bytes)",
                    EMBEDDED_AGENT.len()
                );
            } else {
                println!(
                    "embedded starry-agent: no (dev build; pass --agent-bin <path> on deploy)"
                );
            }
            Ok(())
        }
        AgentAction::Deploy {
            host,
            all,
            agent_bin,
            remote_path,
            no_service,
        } => deploy_agent(ctx, host, all, agent_bin, &remote_path, no_service),
        AgentAction::Status { format } => {
            let status = collect_status();
            match format {
                AgentFormat::Json => {
                    println!("{}", serde_json::to_string_pretty(&status)?);
                }
                AgentFormat::Text => {
                    let mem = match (status.mem_used_mib, status.mem_total_mib) {
                        (Some(u), Some(t)) => format!("{u}/{t} MiB"),
                        _ => "?".to_string(),
                    };
                    println!(
                        "host={} os={}/{} cpu={} mem={mem}",
                        status.hostname, status.os, status.arch, status.cpus
                    );
                    if status.interfaces.is_empty() {
                        println!("  (no network interfaces found)");
                    } else {
                        for iface in &status.interfaces {
                            let addrs = if iface.addrs.is_empty() {
                                "-".to_string()
                            } else {
                                iface.addrs.join(", ")
                            };
                            let mac = iface.mac.as_deref().unwrap_or("-");
                            let mtu = iface
                                .mtu
                                .map(|m| m.to_string())
                                .unwrap_or_else(|| "?".to_string());
                            println!(
                                "  {} [{}|{}] mac={mac} mtu={mtu} addrs=[{addrs}] rx={}B tx={}B",
                                iface.name, iface.kind, iface.state, iface.rx_bytes, iface.tx_bytes
                            );
                        }
                    }
                }
            }
            Ok(())
        }
        AgentAction::Run { interval } => run_monitor_loop(interval),
    }
}

fn deploy_agent(
    ctx: &CliContext,
    host_name: Option<String>,
    all: bool,
    agent_bin: Option<PathBuf>,
    remote_path: &str,
    no_service: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    if !remote_path.starts_with('/')
        || !remote_path
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'-' | b'_' | b'.'))
    {
        return Err(
            "Agent path must be an absolute path without whitespace or shell characters".into(),
        );
    }
    let owned_bytes;
    let bytes: &[u8] = if let Some(path) = agent_bin {
        owned_bytes = fs::read(&path).map_err(|source| StarryError::Io { path, source })?;
        &owned_bytes
    } else if has_embedded_agent() {
        EMBEDDED_AGENT
    } else {
        return Err(Box::new(StarryError::Validation(
            "no embedded starry-agent binary; build with STARRY_EMBEDDED_AGENT_PATH or pass --agent-bin <path>".to_string(),
        )));
    };

    let tree = load_tree(&ctx.config_dir)?;
    let cfg = StarryConfig::from_value(&tree)?;

    let targets: Vec<(&str, &HostConfig)> = if all {
        cfg.hosts.iter().map(|(k, v)| (k.as_str(), v)).collect()
    } else if let Some(name) = host_name {
        let Some((k, v)) = cfg.hosts.get_key_value(&name) else {
            return Err(Box::new(StarryError::KeyNotFound(format!("hosts.{name}"))));
        };
        vec![(k.as_str(), v)]
    } else {
        return Err(Box::new(StarryError::Validation(
            "specify a host name or --all".to_string(),
        )));
    };

    let mut verified = Vec::with_capacity(targets.len());
    for (name, host) in targets {
        let host = with_key_contents(host, &ctx.config_dir)?;
        let platform = run_ssh(&host, "uname -s; uname -m")?;
        let mut lines = platform.lines();
        let os = lines.next().unwrap_or_default().trim();
        let arch = lines.next().unwrap_or_default().trim();
        let expected_machine: u16 = match (os, arch) {
            ("Linux", "x86_64") => 62,
            ("Linux", "aarch64") | ("Linux", "arm64") => 183,
            _ => {
                return Err(
                    format!("Unsupported agent platform for host `{name}`: {os} {arch}").into(),
                );
            }
        };
        if bytes.len() < 20
            || &bytes[..4] != b"\x7fELF"
            || bytes[4] != 2
            || bytes[5] != 1
            || u16::from_le_bytes([bytes[18], bytes[19]]) != expected_machine
        {
            return Err(format!(
                "Agent binary is not a compatible Linux {arch} ELF for host `{name}`"
            )
            .into());
        }
        verified.push((name, host));
    }

    for (name, host) in &verified {
        eprintln!(
            "Deploying starry-agent ({} bytes) to `{name}` ({}) -> {remote_path}...",
            bytes.len(),
            host.address
        );
        if no_service {
            upload_bytes(host, remote_path, bytes, "755")?;
        } else {
            let nonce = tempfile::NamedTempFile::new()?;
            let nonce = nonce
                .path()
                .file_name()
                .and_then(|name| name.to_str())
                .ok_or("Could not allocate an agent staging name")?;
            let staged = format!("{remote_path}.{nonce}");
            let unit = format!(
                "[Unit]\nDescription=Starry Agent\nAfter=network-online.target\nWants=network-online.target\n\n[Service]\nRuntimeDirectory=starry\nRuntimeDirectoryMode=0700\nExecStart={remote_path} serve\nRestart=always\nRestartSec=5\n\n[Install]\nWantedBy=multi-user.target\n"
            );
            upload_bytes(host, &staged, bytes, "755")?;
            let install =
                super::docker::privileged_script(INSTALL_SERVICE, &[remote_path, &staged, &unit]);
            run_ssh(host, &install)?;
        }
        println!("OK: starry-agent installed on `{name}`");
    }

    Ok(())
}

fn with_key_contents(
    host: &HostConfig,
    config_dir: &std::path::Path,
) -> Result<HostConfig, StarryError> {
    let mut resolved = host.clone();
    if let Some(key) = &mut resolved.ssh.key
        && !key.contains("-----BEGIN ")
    {
        let path = config_dir.join(&*key);
        *key = fs::read_to_string(&path).map_err(|source| StarryError::Io { path, source })?;
    }
    Ok(resolved)
}

const INSTALL_SERVICE: &str = r#"
set -eu
target=$1 staged=$2 unit_text=$3
unit=/etc/systemd/system/starry-agent.service
exec 9>/run/starry-agent-deploy.lock
flock -n 9 || { rm -f -- "$staged"; echo "Agent deployment is already running" >&2; exit 1; }
work=$(mktemp -d)
changed=no
cleanup() {
    result=$?
    trap - EXIT
    if [ "$result" -ne 0 ] && [ "$changed" = yes ]; then
        if [ -e "$target.previous" ]; then mv -f -- "$target.previous" "$target"; else rm -f -- "$target"; fi
        if [ -e "$work/unit.previous" ]; then
            install -m 644 "$work/unit.previous" "$unit"
            systemctl daemon-reload
            systemctl restart starry-agent.service
        else
            systemctl stop starry-agent.service || :
            rm -f -- "$unit"
            systemctl daemon-reload
        fi
    fi
    rm -f -- "$work/unit.previous" "$staged"
    rmdir -- "$work"
    exit "$result"
}
trap cleanup EXIT
trap "exit 1" HUP INT TERM
command -v systemctl >/dev/null
"$staged" --version >/dev/null
if [ -e "$unit" ]; then cp -- "$unit" "$work/unit.previous"; fi
if [ -e "$target" ]; then cp -- "$target" "$target.previous"; else rm -f -- "$target.previous"; fi
changed=yes
mv -f -- "$staged" "$target"
printf "%s" "$unit_text" > "$unit"
systemctl daemon-reload
systemctl restart starry-agent.service
attempt=0
until "$target" request capabilities; do
    attempt=$((attempt + 1))
    [ "$attempt" -lt 5 ] || exit 1
    sleep 1
done
systemctl enable starry-agent.service
"#;
