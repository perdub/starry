use std::path::PathBuf;

use clap::{Args, Subcommand};
use serde_yaml_ng::Value;
use starry::{StarryConfig, StarryError, get_path, load_tree, remove_value, set_value};

use super::{OutputFormat, print_value};

#[derive(Debug, Args)]
#[command(
    about = "Работа с YAML-деревом конфигурации",
    after_help = "\
Примеры:
  starry config show ./cfg
  starry config show ./cfg --format json
  starry config get hosts.bocchi.address ./cfg
  starry config set cluster.name kessoku ./cfg
  starry config set hosts \"127.0.0.1 localhost\" ./cfg --raw
  starry config rm cluster.name ./cfg
  starry config validate ./cfg"
)]
pub struct ConfigArgs {
    #[command(subcommand)]
    pub action: ConfigAction,
}

#[derive(Debug, Subcommand)]
pub enum ConfigAction {
    /// Собрать и вывести итоговое YAML-дерево из папки
    #[command(visible_alias = "dump")]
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
        /// Ключ, разделённый точками (например `cluster.name` или `hosts.bocchi.ssh.port`)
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
    #[command(visible_alias = "delete")]
    Rm {
        /// Ключ, разделённый точками
        key: String,

        /// Путь к директории с конфигурацией (по умолчанию текущая)
        #[arg(default_value = ".")]
        path: PathBuf,
    },
}

pub fn run(args: ConfigArgs) -> Result<(), Box<dyn std::error::Error>> {
    match args.action {
        ConfigAction::Show { path, format } => {
            let tree = load_tree(&path)?;
            print_value(&tree, format, false)?;
        }
        ConfigAction::Validate { path } => {
            let tree = load_tree(&path)?;
            let config = StarryConfig::from_value(&tree)?;
            let top_keys = tree.as_mapping().map(|m| m.len()).unwrap_or(0);
            println!(
                "OK: конфигурация в {} корректна (ключей верхнего уровня: {top_keys}, хостов: {})",
                path.display(),
                config.hosts.len()
            );
        }
        ConfigAction::Get { key, path, format } => {
            let tree = load_tree(&path)?;
            let value =
                get_path(&tree, &key).ok_or_else(|| StarryError::KeyNotFound(key.clone()))?;
            print_value(value, format, true)?;
        }
        ConfigAction::Set {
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
        ConfigAction::Rm { key, path } => {
            remove_value(&path, &key)?;
            println!("OK: ключ `{key}` удалён");
        }
    }

    Ok(())
}
