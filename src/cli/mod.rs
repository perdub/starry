pub mod config;
pub mod hosts;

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
    about = "Starry — CLI для работы с YAML-деревом конфигурации и хостами",
    after_help = "\
Примеры:
  starry config show ./cfg
  starry config validate ./cfg
  starry config set hosts.ryo.ssh.port 2222 ./cfg
  starry hosts ls ./cfg
  starry hosts add bocchi --address 198.51.100.10 --login root --password secret ./cfg

Подробнее о группе команд: starry help <группа>"
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Debug, Subcommand)]
pub enum Commands {
    /// Работа с YAML-деревом конфигурации (show, get, set, rm, validate)
    Config(config::ConfigArgs),

    /// Управление хостами и SSH-параметрами (ls, add, rm)
    Hosts(hosts::HostsArgs),
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum OutputFormat {
    Yaml,
    Json,
}

pub fn dispatch(cli: Cli) -> Result<(), Box<dyn std::error::Error>> {
    match cli.command {
        Commands::Config(args) => config::run(args),
        Commands::Hosts(args) => hosts::run(args),
    }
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
