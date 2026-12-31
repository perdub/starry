use std::path::PathBuf;

use clap::{Args, Subcommand};
use serde_yaml_ng::Value;
use starry::{StarryConfig, StarryError, get_path, load_tree, remove_value, set_value};

use super::{OutputFormat, print_value};

#[derive(Debug, Args)]
#[command(
    about = "Manage the YAML configuration tree",
    after_help = "\
Examples:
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
    /// Print the merged configuration tree
    #[command(visible_alias = "dump")]
    Show {
        /// Configuration directory (defaults to the current directory)
        #[arg(default_value = ".")]
        path: PathBuf,

        /// Output format
        #[arg(short, long, value_enum, default_value_t = OutputFormat::Yaml)]
        format: OutputFormat,
    },

    /// Validate the configuration tree, hosts, and services
    Validate {
        /// Configuration directory (defaults to the current directory)
        #[arg(default_value = ".")]
        path: PathBuf,
    },

    /// Get a value or subtree by key, such as `hosts.bocchi.address`
    Get {
        /// Dot-separated key
        key: String,

        /// Configuration directory (defaults to the current directory)
        #[arg(default_value = ".")]
        path: PathBuf,

        /// Output format
        #[arg(short, long, value_enum, default_value_t = OutputFormat::Yaml)]
        format: OutputFormat,
    },

    /// Set a configuration value
    Set {
        /// Dot-separated key, such as `hosts.bocchi.ssh.port`
        key: String,

        /// Value parsed as YAML unless `--raw` is set
        value: String,

        /// Configuration directory (defaults to the current directory)
        #[arg(default_value = ".")]
        path: PathBuf,

        /// Store the value as a literal string
        #[arg(long)]
        raw: bool,
    },

    /// Copy a value or subtree to a new key
    Copy {
        from: String,
        to: String,
        #[arg(default_value = ".")]
        path: PathBuf,
    },

    /// Remove a key or a mounted file
    #[command(visible_alias = "delete")]
    Rm {
        /// Dot-separated key
        key: String,

        /// Configuration directory (defaults to the current directory)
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
                "Valid configuration in {} (top-level keys: {top_keys}, hosts: {})",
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
            println!("Saved key `{key}`");
        }
        ConfigAction::Copy { from, to, path } => {
            let tree = load_tree(&path)?;
            let value = get_path(&tree, &from).ok_or(StarryError::KeyNotFound(from))?;
            if get_path(&tree, &to).is_some() {
                return Err(format!("Key `{to}` already exists").into());
            }
            set_value(&path, &to, value.clone())?;
        }
        ConfigAction::Rm { key, path } => {
            remove_value(&path, &key)?;
            println!("Removed key `{key}`");
        }
    }

    Ok(())
}
