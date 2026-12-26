use std::fs;
use std::path::{Path, PathBuf};

use clap::{Args, CommandFactory};
use starry_core::StarryError;

use super::CliContext;

const DEFAULT_STARRY_FILE: &str = "\
version: \"1.0\"
";

const DEFAULT_HOSTS_FILE: &str = "\
# Add hosts manually or via:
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
    about = "Initialize a Starry configuration directory (creates `starry` and `hosts.yml`)",
    after_help = "\
Examples:
  starry init
  starry init ./my-cluster
  starry init --init-dir ./my-cluster
  starry init --init-dir ./my-cluster --force"
)]
pub struct InitArgs {
    /// Target directory (positional argument; alternative to --init-dir)
    #[arg(conflicts_with = "init_dir")]
    pub path: Option<PathBuf>,

    /// Target directory (flag; alternative to positional path)
    #[arg(long = "init-dir", conflicts_with = "path")]
    pub init_dir: Option<PathBuf>,

    /// Overwrite existing `starry` and `hosts.yml` files
    #[arg(long)]
    pub force: bool,
}

pub fn run(args: InitArgs, ctx: &CliContext) -> Result<(), Box<dyn std::error::Error>> {
    // Treat `starry init help` as a request for help instead of creating a `help/` directory.
    if args.init_dir.is_none() && args.path.as_deref().is_some_and(|p| p == Path::new("help")) {
        let mut cmd = super::Cli::command();
        if let Some(sub) = cmd.find_subcommand_mut("init") {
            sub.print_help()?;
            println!();
        }
        return Ok(());
    }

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
        println!("skipped {} (already exists)", starry_path.display());
    }

    if created_hosts {
        println!("created {}", hosts_path.display());
    } else {
        println!("skipped {} (already exists)", hosts_path.display());
    }

    println!("OK: initialized {}", dir.display());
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
