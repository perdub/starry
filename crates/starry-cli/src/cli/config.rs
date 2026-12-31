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
    about = "Manage the YAML configuration tree",
    after_help = "\
Examples:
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
    /// Assemble and print the merged YAML tree from the config directory
    #[command(visible_alias = "dump")]
    Show {
        /// Output format
        #[arg(short, long, value_enum, default_value_t = OutputFormat::Yaml)]
        format: OutputFormat,
    },

    /// Validate YAML syntax, references, and host schema
    Validate,

    /// Read a value or subtree by dotted key (e.g. `hosts` or `hosts.bocchi.address`)
    Get {
        /// Dotted key path
        key: String,

        /// Output format
        #[arg(short, long, value_enum, default_value_t = OutputFormat::Yaml)]
        format: OutputFormat,
    },

    /// Write a value at the given dotted key
    Set {
        /// Dotted key path (e.g. `cluster.name` or `hosts.bocchi.ssh.port`)
        key: String,

        /// Value (parsed as YAML by default; pass `--raw` to store as plain string)
        value: String,

        /// Store value strictly as a string without YAML parsing
        #[arg(long)]
        raw: bool,
    },

    /// Copy a value or subtree to a new key
    Copy { from: String, to: String },

    /// Delete a key (or mounted file) from the configuration
    #[command(visible_alias = "delete")]
    Rm {
        /// Dotted key path
        key: String,
    },

    /// Compress the entire config directory into gzip + base64
    Export {
        /// Output file path (prints to stdout when omitted)
        #[arg(short, long)]
        output: Option<PathBuf>,
    },

    /// Extract a gzip + base64 bundle back into the config directory
    Import {
        /// Base64 string, bundle file path, or `-` to read from stdin
        input: String,

        /// Allow overwriting existing files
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
                "OK: config in {} is valid (top-level keys: {top_keys}, hosts: {})",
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
            println!("OK: set `{key}`");
        }
        ConfigAction::Copy { from, to } => {
            let tree = load_tree(dir)?;
            let value = get_path(&tree, &from).ok_or(StarryError::KeyNotFound(from))?;
            if get_path(&tree, &to).is_some() {
                return Err(format!("Key `{to}` already exists").into());
            }
            set_value(dir, &to, value.clone())?;
        }
        ConfigAction::Rm { key } => {
            remove_value(dir, &key)?;
            println!("OK: removed `{key}`");
        }
        ConfigAction::Export { output } => {
            let encoded = export_bundle(dir)?;
            if let Some(out_path) = output {
                fs::write(&out_path, format!("{encoded}\n")).map_err(|source| StarryError::Io {
                    path: out_path.clone(),
                    source,
                })?;
                eprintln!(
                    "OK: bundle written to {} ({} bytes)",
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
            println!("OK: imported {count} files into {}", dir.display());
        }
    }

    Ok(())
}
