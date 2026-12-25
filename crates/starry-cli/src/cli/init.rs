use std::fs;
use std::path::{Path, PathBuf};

use clap::Args;
use starry_core::StarryError;

use super::CliContext;

const DEFAULT_STARRY_FILE: &str = "\
version: \"1.0\"
";

const DEFAULT_HOSTS_FILE: &str = "\
# Добавьте хосты вручную или через:
#   starry hosts add
#
# hosts:
#   bocchi:
#     address: 198.51.100.10
#     ssh:
#       login: root
#       port: 22
#       password: secret
";

#[derive(Debug, Args)]
#[command(
    about = "Инициализировать директорию конфигурации Starry (starry + hosts.yml)",
    after_help = "\
Примеры:
  starry init
  starry init ./my-cluster
  starry init --init-dir ./my-cluster
  starry init --init-dir ./my-cluster --force"
)]
pub struct InitArgs {
    /// Целевая директория (позиционный аргумент; альтернатива --init-dir)
    #[arg(conflicts_with = "init_dir")]
    pub path: Option<PathBuf>,

    /// Целевая директория (флаг; альтернатива позиционному пути)
    #[arg(long = "init-dir", conflicts_with = "path")]
    pub init_dir: Option<PathBuf>,

    /// Перезаписать существующие файлы `starry` и `hosts.yml`
    #[arg(long)]
    pub force: bool,
}

pub fn run(args: InitArgs, ctx: &CliContext) -> Result<(), Box<dyn std::error::Error>> {
    let dir = args
        .init_dir
        .as_deref()
        .or(args.path.as_deref())
        .unwrap_or(ctx.config_dir.as_path());
    fs::create_dir_all(dir).map_err(|source| StarryError::Io {
        path: dir.to_path_buf(),
        source,
    })?;

    let starry_path = dir.join("starry");
    let hosts_path = dir.join("hosts.yml");

    let created_starry = write_if_missing(&starry_path, DEFAULT_STARRY_FILE, args.force)?;
    let created_hosts = write_if_missing(&hosts_path, DEFAULT_HOSTS_FILE, args.force)?;

    if created_starry {
        println!("created {}", starry_path.display());
    } else {
        println!("skipped {} (уже существует)", starry_path.display());
    }

    if created_hosts {
        println!("created {}", hosts_path.display());
    } else {
        println!("skipped {} (уже существует)", hosts_path.display());
    }

    println!("OK: директория {} готова", dir.display());
    Ok(())
}

fn write_if_missing(path: &Path, content: &str, force: bool) -> Result<bool, StarryError> {
    if path.exists() && !force {
        return Ok(false);
    }
    fs::write(path, content).map_err(|source| StarryError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    Ok(true)
}
