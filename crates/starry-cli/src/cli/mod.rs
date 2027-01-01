pub mod agent;
pub mod backup;
pub mod config;
pub mod docker;
pub mod hosts;
pub mod init;
pub mod mesh;
pub mod network;
mod network_firewall;
mod postgres;
pub mod secret;

use std::path::PathBuf;

use clap::{Parser, Subcommand, ValueEnum};
use serde_yaml_ng::Value;

pub const BUILD_VERSION: &str = concat!(
    env!("STARRY_BUILD_VERSION"),
    " (",
    env!("STARRY_GIT_COMMIT"),
    " @ ",
    env!("STARRY_GIT_BRANCH"),
    ") [",
    env!("STARRY_TARGET"),
    "]"
);

#[derive(Debug, Parser)]
#[command(
    name = "starry",
    version = BUILD_VERSION,
    about = "Starry - CLI and agent for YAML config trees, SSH hosts, secrets, and WireGuard mesh",
    after_help = "\
Examples:
  starry init
  starry init ./my-cluster
  starry config show
  starry config validate
  starry config export -o starry.bundle
  starry config import starry.bundle --overwrite
  starry hosts ls
  starry hosts add
  starry hosts add bocchi --non-interactive --address 198.51.100.10 --login root --password secret
  starry agent status
  starry mesh init --public bocchi

More help for a group: starry help <group>"
)]
pub struct Cli {
    /// Configuration directory (defaults to current working directory)
    #[arg(short = 'c', long = "config", global = true, default_value = ".")]
    pub config: PathBuf,

    /// Never prompt interactively; require all parameters via flags
    #[arg(
        long = "non-interactive",
        visible_alias = "notinteractive",
        global = true
    )]
    pub non_interactive: bool,

    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Debug, Subcommand)]
pub enum Commands {
    /// Initialize a configuration directory (`starry` and `hosts.yml`)
    Init(init::InitArgs),

    /// Manage the YAML configuration tree (show, get, set, rm, validate, export, import)
    Config(config::ConfigArgs),

    /// Manage hosts and SSH settings (ls, add, rm)
    Hosts(hosts::HostsArgs),

    /// Server daemon for host and network monitoring (info, deploy, status, run)
    Agent(agent::AgentArgs),
    /// Manage local backups of stopped Docker volumes
    Backup(backup::BackupArgs),

    /// Encrypt secrets with AES-256-GCM (`enc:` block and `!enc.<name>` references)
    Secret(secret::SecretArgs),

    /// WireGuard mesh (`starry0`): keys, random ports, IPv6 ULA /48, and config
    Mesh(mesh::MeshArgs),
    /// Manage Docker services on a host
    Docker(docker::DockerArgs),
    /// Configure and apply WireGuard network settings
    Network(network::NetworkArgs),
    /// Manage PostgreSQL instances and databases
    Db(postgres::PostgresArgs),
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum OutputFormat {
    Yaml,
    Json,
}

pub fn dispatch(cli: Cli) -> Result<(), Box<dyn std::error::Error>> {
    let ctx = CliContext {
        config_dir: cli.config,
        non_interactive: cli.non_interactive,
    };
    match cli.command {
        Commands::Init(args) => init::run(args, &ctx),
        Commands::Config(args) => config::run(args, &ctx),
        Commands::Hosts(args) => hosts::run(args, &ctx),
        Commands::Agent(args) => agent::run(args, &ctx),
        Commands::Backup(args) => backup::run(args, &ctx),
        Commands::Secret(args) => secret::run(args, &ctx),
        Commands::Mesh(args) => mesh::run(args, &ctx),
        Commands::Docker(args) => docker::run(args, &ctx),
        Commands::Network(args) => network::run(args, &ctx),
        Commands::Db(args) => postgres::run(args, &ctx),
    }
}

pub struct CliContext {
    pub config_dir: PathBuf,
    pub non_interactive: bool,
}

pub fn print_value(
    value: &Value,
    format: OutputFormat,
    raw_string: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    match format {
        OutputFormat::Yaml => {
            if raw_string && let Value::String(s) = value {
                print!("{s}");
                if !s.ends_with('\n') {
                    println!();
                }
            } else {
                let yaml = serde_yaml_ng::to_string(value)?;
                print!("{yaml}");
            }
        }
        OutputFormat::Json => {
            let json = serde_json::to_string_pretty(value)?;
            println!("{json}");
        }
    }
    Ok(())
}
