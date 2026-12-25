use std::fs;
use std::path::PathBuf;

use clap::{Args, Subcommand};
use starry::{HostConfig, SshConfig, StarryConfig, StarryError, load_tree, remove_host, set_host};

#[derive(Debug, Args)]
#[command(
    about = "Управление хостами и параметрами SSH",
    after_help = "\
Примеры:
  starry hosts ls ./cfg
  starry hosts add bocchi --address 198.51.100.10 --login root --port 22 --password secret ./cfg
  starry hosts add nijika --address 198.51.100.11 --login admin --key-file ~/.ssh/id_ed25519 ./cfg
  starry hosts rm bocchi ./cfg"
)]
pub struct HostsArgs {
    #[command(subcommand)]
    pub action: Option<HostsAction>,

    /// Путь к директории с конфигурацией (используется, если подкоманда не указана)
    #[arg(default_value = ".")]
    pub path: PathBuf,
}

#[derive(Debug, Subcommand)]
pub enum HostsAction {
    /// Вывести список хостов (без раскрытия паролей и ключей)
    #[command(visible_alias = "list")]
    Ls {
        /// Путь к директории с конфигурацией (по умолчанию текущая)
        #[arg(default_value = ".")]
        path: PathBuf,
    },

    /// Добавить или обновить хост в конфигурации
    Add(HostAddArgs),

    /// Удалить хост из конфигурации
    #[command(visible_alias = "delete")]
    Rm {
        /// Имя хоста
        name: String,

        /// Путь к директории с конфигурацией (по умолчанию текущая)
        #[arg(default_value = ".")]
        path: PathBuf,
    },
}

#[derive(Debug, Args)]
pub struct HostAddArgs {
    /// Имя хоста
    pub name: String,

    /// IP-адрес или доменное имя
    #[arg(long)]
    pub address: String,

    /// Имя пользователя SSH
    #[arg(long)]
    pub login: String,

    /// Порт SSH (по умолчанию 22)
    #[arg(long, default_value_t = 22)]
    pub port: u16,

    /// Пароль SSH
    #[arg(long, conflicts_with_all = ["key", "key_file"])]
    pub password: Option<String>,

    /// Содержимое приватного SSH-ключа
    #[arg(long, conflicts_with_all = ["password", "key_file"])]
    pub key: Option<String>,

    /// Путь к файлу с приватным SSH-ключом
    #[arg(long, conflicts_with_all = ["password", "key"])]
    pub key_file: Option<PathBuf>,

    /// Путь к директории с конфигурацией (по умолчанию текущая)
    #[arg(default_value = ".")]
    pub path: PathBuf,
}

pub fn run(args: HostsArgs) -> Result<(), Box<dyn std::error::Error>> {
    match args.action {
        None => list_hosts(&args.path),
        Some(HostsAction::Ls { path }) => list_hosts(&path),
        Some(HostsAction::Add(add_args)) => add_host(add_args),
        Some(HostsAction::Rm { name, path }) => {
            remove_host(&path, &name)?;
            println!("OK: хост `{name}` удалён");
            Ok(())
        }
    }
}

fn list_hosts(path: &PathBuf) -> Result<(), Box<dyn std::error::Error>> {
    let tree = load_tree(path)?;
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
    Ok(())
}

fn add_host(args: HostAddArgs) -> Result<(), Box<dyn std::error::Error>> {
    let key = match (args.key, args.key_file) {
        (Some(k), None) => Some(k),
        (None, Some(kf)) => {
            Some(fs::read_to_string(&kf).map_err(|source| StarryError::Io { path: kf, source })?)
        }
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
    Ok(())
}
