use std::process::ExitCode;

use clap::{Parser, Subcommand, ValueEnum};
use starry_core::{collect_status, run_monitor_loop};

#[cfg(unix)]
mod ipc;
#[cfg(unix)]
mod proxy;

#[cfg(windows)]
fn enable_utf8_console() {
    const CP_UTF8: u32 = 65001;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetConsoleOutputCP(code_page_id: u32) -> i32;
        fn SetConsoleCP(code_page_id: u32) -> i32;
    }
    unsafe {
        let _ = SetConsoleOutputCP(CP_UTF8);
        let _ = SetConsoleCP(CP_UTF8);
    }
}

#[cfg(not(windows))]
fn enable_utf8_console() {}

#[derive(Debug, Parser)]
#[command(
    name = "starry-agent",
    version,
    about = "Starry daemon for host resource and network interface monitoring"
)]
struct AgentCli {
    #[command(subcommand)]
    command: AgentCommand,
}

#[derive(Debug, Subcommand)]
enum AgentCommand {
    #[cfg(unix)]
    /// Forward TCP connections to a fixed upstream using Rama
    ProxyTcp {
        #[arg(long)]
        bind: std::net::SocketAddr,
        #[arg(long)]
        upstream: std::net::SocketAddr,
    },
    #[cfg(unix)]
    /// Forward UDP datagrams to a fixed upstream using Rama sockets
    ProxyUdp {
        #[arg(long)]
        bind: std::net::SocketAddr,
        #[arg(long)]
        upstream: std::net::SocketAddr,
    },
    #[cfg(unix)]
    /// Serve requests on a local Unix socket
    Serve {
        #[arg(long, default_value = "/run/starry/agent.sock")]
        socket: std::path::PathBuf,
    },

    #[cfg(unix)]
    /// Query the local agent
    Request {
        #[arg(value_enum)]
        operation: Operation,
        #[arg(long, default_value = "/run/starry/agent.sock")]
        socket: std::path::PathBuf,
    },
    /// Show current host status and discovered network interfaces
    Status {
        /// Output format
        #[arg(short, long, value_enum, default_value_t = OutputFormat::Text)]
        format: OutputFormat,
    },

    /// Run monitoring loop (prints JSON snapshots every N seconds)
    Run {
        /// Polling interval in seconds
        #[arg(long, default_value_t = 15)]
        interval: u64,
    },
}

#[cfg(unix)]
#[derive(Debug, Clone, Copy, ValueEnum)]
enum Operation {
    Status,
    Capabilities,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum OutputFormat {
    Text,
    Json,
}

fn main() -> ExitCode {
    enable_utf8_console();

    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("Error: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let cli = AgentCli::parse();
    match cli.command {
        #[cfg(unix)]
        AgentCommand::ProxyTcp { bind, upstream } => proxy::serve(bind, upstream),
        #[cfg(unix)]
        AgentCommand::ProxyUdp { bind, upstream } => proxy::serve_udp(bind, upstream),
        #[cfg(unix)]
        AgentCommand::Serve { socket } => ipc::serve(&socket),
        #[cfg(unix)]
        AgentCommand::Request { operation, socket } => ipc::request(
            &socket,
            match operation {
                Operation::Status => "status",
                Operation::Capabilities => "capabilities",
            },
        ),
        AgentCommand::Status { format } => {
            let status = collect_status();
            match format {
                OutputFormat::Json => {
                    println!("{}", serde_json::to_string_pretty(&status)?);
                }
                OutputFormat::Text => {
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
        AgentCommand::Run { interval } => run_monitor_loop(interval),
    }
}
