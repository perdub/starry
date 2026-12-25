use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand, ValueEnum};
use serde_yaml_ng::Value;
use starry::{
    HostConfig, SshConfig, StarryConfig, StarryError, get_path, load_tree, remove_host,
    remove_value, set_host, set_value,
};

const BUILD_VERSION: &str = concat!(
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
    about = "Загрузчик, редактор и валидатор YAML-дерева конфигурации Starry"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Собрать и вывести итоговое YAML-дерево из папки
    Show {
        /// Путь к директории с конфигурацией (по умолчанию текущая)
        #[arg(default_value = ".")]
        path: PathBuf,

        /// Формат вывода
        #[arg(short, long, value_enum, default_value_t = OutputFormat::Yaml)]
        format: OutputFormat,
    },

    /// Проверить структуру, синтаксис YAML и схему хостов в папке
    Validate {
        /// Путь к директории с конфигурацией (по умолчанию текущая)
        #[arg(default_value = ".")]
        path: PathBuf,
    },

    /// Вывести список хостов из конфигурации (без раскрытия паролей и ключей)
    Hosts {
        /// Путь к директории с конфигурацией (по умолчанию текущая)
        #[arg(default_value = ".")]
        path: PathBuf,
    },

    /// Управление хостами (add / rm)
    Host {
        #[command(subcommand)]
        action: HostAction,
    },

    /// Получить значение или поддерево по ключу (например `hosts` или `hosts.bocchi.address`)
    Get {
        /// Ключ, разделённый точками
        key: String,

        /// Путь к директории с конфигурацией (по умолчанию текущая)
        #[arg(default_value = ".")]
        path: PathBuf,

        /// Формат вывода
        #[arg(short, long, value_enum, default_value_t = OutputFormat::Yaml)]
        format: OutputFormat,
    },

    /// Записать значение по ключу в конфигурацию
    Set {
        /// Ключ, разделённый точками (например `cluster` или `hosts.bocchi.ssh.port`)
        key: String,

        /// Значение (по умолчанию разбирается как YAML; с `--raw` пишется как строка)
        value: String,

        /// Путь к директории с конфигурацией (по умолчанию текущая)
        #[arg(default_value = ".")]
        path: PathBuf,

        /// Записать значение строго как строку, не парсить как YAML
        #[arg(long)]
        raw: bool,
    },

    /// Удалить ключ (или отдельный смонтированный файл) из конфигурации
    Rm {
        /// Ключ, разделённый точками
        key: String,

        /// Путь к директории с конфигурацией (по умолчанию текущая)
        #[arg(default_value = ".")]
        path: PathBuf,
    },
}

#[derive(Debug, Subcommand)]
enum HostAction {
    /// Добавить или обновить хост в конфигурации
    Add(HostAddArgs),

    /// Удалить хост из конфигурации
    Rm {
        /// Имя хоста
        name: String,

        /// Путь к директории с конфигурацией (по умолчанию текущая)
        #[arg(default_value = ".")]
        path: PathBuf,
    },
}

#[derive(Debug, Args)]
struct HostAddArgs {
    /// Имя хоста
    name: String,

    /// IP-адрес или доменное имя
    #[arg(long)]
    address: String,

    /// Имя пользователя SSH
    #[arg(long)]
    login: String,

    /// Порт SSH (по умолчанию 22)
    #[arg(long, default_value_t = 22)]
    port: u16,

    /// Пароль SSH
    #[arg(long, conflicts_with_all = ["key", "key_file"])]
    password: Option<String>,

    /// Содержимое приватного SSH-ключа
    #[arg(long, conflicts_with_all = ["password", "key_file"])]
    key: Option<String>,

    /// Путь к файлу с приватным SSH-ключом
    #[arg(long, conflicts_with_all = ["password", "key"])]
    key_file: Option<PathBuf>,

    /// Путь к директории с конфигурацией (по умолчанию текущая)
    #[arg(default_value = ".")]
    path: PathBuf,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum OutputFormat {
    Yaml,
    Json,
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("Ошибка: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();
    eprintln!("starry version {BUILD_VERSION}");

    match cli.command {
        Commands::Show { path, format } => {
            let tree = load_tree(&path)?;
            print_value(&tree, format, false)?;
        }
        Commands::Validate { path } => {
            let tree = load_tree(&path)?;
            let config = StarryConfig::from_value(&tree)?;
            let top_keys = tree.as_mapping().map(|m| m.len()).unwrap_or(0);
            println!(
                "OK: конфигурация в {} корректна (ключей верхнего уровня: {top_keys}, хостов: {})",
                path.display(),
                config.hosts.len()
            );
        }
        Commands::Hosts { path } => {
            let tree = load_tree(&path)?;
            let config = StarryConfig::from_value(&tree)?;
            if config.hosts.is_empty() {
                println!("Хосты не заданы.");
            } else {
                for (name, host) in &config.hosts {
                    println!(
                        "{name}: {}@{}:{} (auth: {})",
                        host.ssh.login,
                        host.address,
                        host.ssh.port,
                        host.ssh.auth_kind()
                    );
                }
            }
        }
        Commands::Host { action } => match action {
            HostAction::Add(args) => {
                let key = match (args.key, args.key_file) {
                    (Some(k), None) => Some(k),
                    (None, Some(kf)) => Some(
                        fs::read_to_string(&kf)
                            .map_err(|source| StarryError::Io { path: kf, source })?,
                    ),
                    _ => None,
                };
                let host = HostConfig {
                    address: args.address,
                    ssh: SshConfig {
                        login: args.login,
                        port: args.port,
                        password: args.password,
                        key,
                    },
                };
                set_host(&args.path, &args.name, &host)?;
                println!(
                    "OK: хост `{}` сохранён ({}@{}:{}, auth: {})",
                    args.name,
                    host.ssh.login,
                    host.address,
                    host.ssh.port,
                    host.ssh.auth_kind()
                );
            }
            HostAction::Rm { name, path } => {
                remove_host(&path, &name)?;
                println!("OK: хост `{name}` удалён");
            }
        },
        Commands::Get { key, path, format } => {
            let tree = load_tree(&path)?;
            let value =
                get_path(&tree, &key).ok_or_else(|| StarryError::KeyNotFound(key.clone()))?;
            print_value(value, format, true)?;
        }
        Commands::Set {
            key,
            value,
            path,
            raw,
        } => {
            let parsed = if raw {
                Value::String(value)
            } else {
                serde_yaml_ng::from_str(&value).unwrap_or_else(|_| Value::String(value))
            };
            set_value(&path, &key, parsed)?;
            println!("OK: ключ `{key}` записан");
        }
        Commands::Rm { key, path } => {
            remove_value(&path, &key)?;
            println!("OK: ключ `{key}` удалён");
        }
    }

    Ok(())
}

fn print_value(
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
