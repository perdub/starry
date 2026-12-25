use std::fs;
use std::path::{Path, PathBuf};

use clap::{Args, Subcommand};
use starry::{
    HostConfig, SshConfig, StarryConfig, StarryError, bootstrap_user, generate_ed25519_keypair,
    generate_host_name, load_tree, probe_host, remove_host, set_host,
};

#[derive(Debug, Args)]
#[command(
    about = "Управление хостами и параметрами SSH",
    after_help = "\
Примеры:
  starry hosts ls ./cfg
  starry hosts ls ./cfg --no-stats
  starry hosts add bocchi --address 198.51.100.10 --login root --password secret -c ./cfg
  starry hosts add --address 198.51.100.10 --login root --password secret --bootstrap --user starry -c ./cfg
  starry hosts rm bocchi ./cfg"
)]
pub struct HostsArgs {
    #[command(subcommand)]
    pub action: Option<HostsAction>,

    /// Путь к директории с конфигурацией (используется, если подкоманда не указана)
    #[arg(default_value = ".")]
    pub path: PathBuf,

    /// Не опрашивать хосты по SSH (только данные из конфигурации)
    #[arg(long)]
    pub no_stats: bool,
}

#[derive(Debug, Subcommand)]
pub enum HostsAction {
    /// Вывести список хостов с ресурсами по SSH (диск, RAM, CPU)
    #[command(visible_alias = "list")]
    Ls {
        /// Путь к директории с конфигурацией (по умолчанию текущая)
        #[arg(default_value = ".")]
        path: PathBuf,

        /// Не опрашивать хосты по SSH (только данные из конфигурации)
        #[arg(long)]
        no_stats: bool,
    },

    /// Добавить или обновить хост (поддерживает автогенерацию имени и --bootstrap)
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
    /// Имя хоста (если не указано, генерируется из адреса)
    pub name: Option<String>,

    /// IP-адрес или доменное имя
    #[arg(long)]
    pub address: String,

    /// Имя пользователя SSH для первичного входа (или сохранения без --bootstrap)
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

    /// По SSH создать пользователя, выдать sudo без пароля, сгенерировать Ed25519-ключ и сохранить его в конфиг
    #[arg(long)]
    pub bootstrap: bool,

    /// Имя создаваемого пользователя при --bootstrap
    #[arg(long, default_value = "starry")]
    pub user: String,

    /// Путь к директории с конфигурацией
    #[arg(short = 'c', long = "config", default_value = ".")]
    pub config: PathBuf,
}

pub fn run(args: HostsArgs) -> Result<(), Box<dyn std::error::Error>> {
    match args.action {
        None => list_hosts(&args.path, args.no_stats),
        Some(HostsAction::Ls { path, no_stats }) => list_hosts(&path, no_stats),
        Some(HostsAction::Add(add_args)) => add_host(add_args),
        Some(HostsAction::Rm { name, path }) => {
            remove_host(&path, &name)?;
            println!("OK: хост `{name}` удалён");
            Ok(())
        }
    }
}

fn list_hosts(path: &Path, no_stats: bool) -> Result<(), Box<dyn std::error::Error>> {
    let tree = load_tree(path)?;
    let config = StarryConfig::from_value(&tree)?;
    if config.hosts.is_empty() {
        println!("Хосты не заданы.");
        return Ok(());
    }

    for (name, host) in &config.hosts {
        let base = format!(
            "{name}: {}@{}:{} (auth: {})",
            host.ssh.login,
            host.address,
            host.ssh.port,
            host.ssh.auth_kind()
        );
        if no_stats {
            println!("{base}");
        } else {
            match probe_host(host) {
                Ok(stats) => println!("{base} | {stats}"),
                Err(err) => println!("{base} | offline ({err})"),
            }
        }
    }
    Ok(())
}

fn add_host(args: HostAddArgs) -> Result<(), Box<dyn std::error::Error>> {
    let tree = load_tree(&args.config)?;
    let existing = StarryConfig::from_value(&tree)?.hosts;
    let host_name = args
        .name
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| generate_host_name(&args.address, &existing));

    let key = match (args.key, args.key_file) {
        (Some(k), None) => Some(k),
        (None, Some(kf)) => {
            Some(fs::read_to_string(&kf).map_err(|source| StarryError::Io { path: kf, source })?)
        }
        _ => None,
    };

    let initial_host = HostConfig {
        address: args.address,
        ssh: SshConfig {
            login: args.login,
            port: args.port,
            password: args.password,
            key,
        },
    };
    initial_host.validate(&host_name)?;

    let final_host = if args.bootstrap {
        let (priv_key, pub_key) = generate_ed25519_keypair(&format!("starry@{host_name}"))?;
        eprintln!(
            "Настраиваю пользователя `{}` с sudo и SSH-ключом на {}...",
            args.user, initial_host.address
        );
        bootstrap_user(&initial_host, &args.user, &pub_key)?;
        HostConfig {
            address: initial_host.address,
            ssh: SshConfig {
                login: args.user,
                port: initial_host.ssh.port,
                password: None,
                key: Some(priv_key),
            },
        }
    } else {
        initial_host
    };

    set_host(&args.config, &host_name, &final_host)?;
    println!(
        "OK: хост `{host_name}` сохранён ({}@{}:{}, auth: {})",
        final_host.ssh.login,
        final_host.address,
        final_host.ssh.port,
        final_host.ssh.auth_kind()
    );
    Ok(())
}
