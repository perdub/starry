use clap::{Args, Subcommand, ValueEnum};
use starry::{collect_status, run_monitor_loop};

#[derive(Debug, Args)]
#[command(
    about = "Серверный демон для мониторинга ресурсов и сети",
    after_help = "\
Примеры:
  starry agent status
  starry agent status --format json
  starry agent run --interval 15"
)]
pub struct AgentArgs {
    #[command(subcommand)]
    pub action: AgentAction,
}

#[derive(Debug, Subcommand)]
pub enum AgentAction {
    /// Показать текущее состояние сервера и сетевых интерфейсов
    Status {
        /// Формат вывода
        #[arg(short, long, value_enum, default_value_t = AgentFormat::Text)]
        format: AgentFormat,
    },

    /// Запустить цикл мониторинга (выводит JSON-снимки раз в N секунд)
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

pub fn run(args: AgentArgs) -> Result<(), Box<dyn std::error::Error>> {
    match args.action {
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
                            println!(
                                "  {}: addrs=[{addrs}] rx={}B tx={}B",
                                iface.name, iface.rx_bytes, iface.tx_bytes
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
