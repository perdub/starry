pub mod agent;
pub mod config;
pub mod hosts;
pub mod init;
pub mod mesh;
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
    about = "Starry — CLI и агент для работы с YAML-деревом конфигурации, хостами и сетью",
    after_help = "\
Примеры:
  starry config show
  starry config validate
  starry config export -o starry.bundle
  starry config import starry.bundle --overwrite
  starry hosts ls
  starry hosts add
  starry hosts add bocchi --non-interactive --address 198.51.100.10 --login root --password secret
  starry agent status

Подробнее о группе команд: starry help <группа>"
)]
pub struct Cli {
    /// Директория с конфигурацией (по умолчанию текущая папка)
    #[arg(short = 'c', long = "config", global = true, default_value = ".")]
    pub config: PathBuf,

    /// Не задавать вопросы интерактивно — требовать все параметры через флаги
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
    /// Инициализировать папку конфигурации (создаёт `starry` и `hosts.yml`)
    Init(init::InitArgs),

    /// Работа с YAML-деревом конфигурации (show, get, set, rm, validate, export, import)
    Config(config::ConfigArgs),

    /// Управление хостами и SSH-параметрами (ls, add, rm)
    Hosts(hosts::HostsArgs),

    /// Серверный демон для мониторинга хоста и сети (status, run)
    Agent(agent::AgentArgs),

    /// Шифрование секретов AES-256-GCM (блок `enc:` и ссылки `!enc.<name>`)
    Secret(secret::SecretArgs),

    /// WireGuard-меш (`starry0`): ключи, порты, IPv6 ULA /48 и конфиг
    Mesh(mesh::MeshArgs),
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
        Commands::Secret(args) => secret::run(args, &ctx),
        Commands::Mesh(args) => mesh::run(args, &ctx),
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
