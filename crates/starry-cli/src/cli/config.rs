use std::fs;
use std::io::{self, Read};
use std::path::PathBuf;

use clap::{Args, Subcommand};
use serde_yaml_ng::Value;
use starry_core::{
    StarryConfig, StarryError, export_bundle, get_path, import_bundle, load_tree, remove_value,
    set_value,
};

use super::{CliContext, OutputFormat, print_value};

#[derive(Debug, Args)]
#[command(
    about = "Работа с YAML-деревом конфигурации",
    after_help = "\
Примеры:
  starry config show
  starry config show --format json
  starry config get hosts.bocchi.address
  starry config set cluster.name kessoku
  starry config set hosts \"127.0.0.1 localhost\" --raw
  starry config rm cluster.name
  starry config validate
  starry config export -o starry.bundle
  starry config import starry.bundle --overwrite"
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
        /// Формат вывода
        #[arg(short, long, value_enum, default_value_t = OutputFormat::Yaml)]
        format: OutputFormat,
    },

    /// Проверить структуру, синтаксис YAML и схему хостов в папке
    Validate,

    /// Получить значение или поддерево по ключу (например `hosts` или `hosts.bocchi.address`)
    Get {
        /// Ключ, разделённый точками
        key: String,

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

        /// Записать значение строго как строку, не парсить как YAML
        #[arg(long)]
        raw: bool,
    },

    /// Удалить ключ (или отдельный смонтированный файл) из конфигурации
    #[command(visible_alias = "delete")]
    Rm {
        /// Ключ, разделённый точками
        key: String,
    },

    /// Сжать всю папку конфигурации в gzip + base64
    Export {
        /// Путь к файлу для сохранения (если не указан — вывод в stdout)
        #[arg(short, long)]
        output: Option<PathBuf>,
    },

    /// Разжать gzip + base64 бандл обратно в папку конфигурации
    Import {
        /// Base64-строка, путь к файлу с бандлом или `-` для чтения из stdin
        input: String,

        /// Разрешить перезапись существующих файлов
        #[arg(long)]
        overwrite: bool,
    },
}

pub fn run(args: ConfigArgs, ctx: &CliContext) -> Result<(), Box<dyn std::error::Error>> {
    let dir = &ctx.config_dir;

    match args.action {
        ConfigAction::Show { format } => {
            let tree = load_tree(dir)?;
            print_value(&tree, format, false)?;
        }
        ConfigAction::Validate => {
            let tree = load_tree(dir)?;
            let config = StarryConfig::from_value(&tree)?;
            let top_keys = tree.as_mapping().map(|m| m.len()).unwrap_or(0);
            println!(
                "OK: конфигурация в {} корректна (ключей верхнего уровня: {top_keys}, хостов: {})",
                dir.display(),
                config.hosts.len()
            );
        }
        ConfigAction::Get { key, format } => {
            let tree = load_tree(dir)?;
            let value =
                get_path(&tree, &key).ok_or_else(|| StarryError::KeyNotFound(key.clone()))?;
            print_value(value, format, true)?;
        }
        ConfigAction::Set { key, value, raw } => {
            let parsed = if raw {
                Value::String(value)
            } else {
                serde_yaml_ng::from_str(&value).unwrap_or_else(|_| Value::String(value))
            };
            set_value(dir, &key, parsed)?;
            println!("OK: ключ `{key}` записан");
        }
        ConfigAction::Rm { key } => {
            remove_value(dir, &key)?;
            println!("OK: ключ `{key}` удалён");
        }
        ConfigAction::Export { output } => {
            let encoded = export_bundle(dir)?;
            if let Some(out_path) = output {
                fs::write(&out_path, format!("{encoded}\n")).map_err(|source| StarryError::Io {
                    path: out_path.clone(),
                    source,
                })?;
                eprintln!(
                    "OK: бандл записан в {} ({} байт)",
                    out_path.display(),
                    encoded.len()
                );
            } else {
                println!("{encoded}");
            }
        }
        ConfigAction::Import { input, overwrite } => {
            let encoded = if input == "-" {
                let mut buf = String::new();
                io::stdin().read_to_string(&mut buf)?;
                buf
            } else if PathBuf::from(&input).is_file() {
                fs::read_to_string(&input).map_err(|source| StarryError::Io {
                    path: PathBuf::from(&input),
                    source,
                })?
            } else {
                input
            };

            let count = import_bundle(dir, &encoded, overwrite)?;
            println!("OK: импортировано файлов: {count} (в {})", dir.display());
        }
    }

    Ok(())
}
