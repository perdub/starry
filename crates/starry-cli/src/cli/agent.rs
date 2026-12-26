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
    about = "Серверный демон starry-agent: статус, мониторинг и деплой по SSH",
    after_help = "\
Примеры:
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
    /// Показать, встроен ли бинарник starry-agent в этот CLI
    Info,

    /// Скопировать встроенный starry-agent на сервер(ы) по SSH и запустить systemd-сервис
    Deploy {
        /// Имя хоста из конфигурации
        host: Option<String>,

        /// Развернуть на все хосты из конфигурации
        #[arg(long)]
        all: bool,

        /// Путь к внешнему бинарнику starry-agent (вместо встроенного)
        #[arg(long)]
        agent_bin: Option<PathBuf>,

        /// Путь установки на удалённом сервере
        #[arg(long, default_value = "/usr/local/bin/starry-agent")]
        remote_path: String,

        /// Только скопировать бинарник, не создавать и не запускать systemd-юнит
        #[arg(long)]
        no_service: bool,
    },

    /// Показать текущее состояние локального сервера и сетевых интерфейсов
    Status {
        /// Формат вывода
        #[arg(short, long, value_enum, default_value_t = AgentFormat::Text)]
        format: AgentFormat,
    },

    /// Запустить локальный цикл мониторинга (JSON-строки раз в N секунд)
    Run {
        /// Интервал опроса в секундах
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
                        println!("  (сетевые интерфейсы недоступны)");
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
    let owned_bytes;
    let bytes: &[u8] = if let Some(path) = agent_bin {
        owned_bytes = fs::read(&path).map_err(|source| StarryError::Io { path, source })?;
        &owned_bytes
    } else if has_embedded_agent() {
        EMBEDDED_AGENT
    } else {
        return Err(Box::new(StarryError::Validation(
            "в этот бинарник не встроен starry-agent; соберите релиз с STARRY_EMBEDDED_AGENT_PATH или передайте --agent-bin <path>".to_string(),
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
            "укажите имя хоста или флаг --all".to_string(),
        )));
    };

    for (name, host) in targets {
        eprintln!(
            "Деплою starry-agent ({} bytes) на `{name}` ({}) -> {remote_path}...",
            bytes.len(),
            host.address
        );
        upload_bytes(host, remote_path, bytes, "755")?;

        if !no_service {
            let sudo = if host.ssh.login == "root" {
                ""
            } else {
                "sudo -n "
            };
            let unit = format!(
                "[Unit]\nDescription=Starry Agent\nAfter=network-online.target\nWants=network-online.target\n\n[Service]\nExecStart={remote_path} run --interval 15\nRestart=always\nRestartSec=5\n\n[Install]\nWantedBy=multi-user.target\n"
            );
            upload_bytes(
                host,
                "/etc/systemd/system/starry-agent.service",
                unit.as_bytes(),
                "644",
            )?;
            let enable_cmd = format!(
                "if command -v systemctl >/dev/null 2>&1; then \
                   {sudo}systemctl daemon-reload && {sudo}systemctl enable --now starry-agent.service; \
                 fi"
            );
            run_ssh(host, &enable_cmd)?;
        }
        println!("OK: starry-agent установлен на `{name}`");
    }

    Ok(())
}
