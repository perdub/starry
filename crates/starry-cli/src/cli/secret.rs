use clap::{Args, Subcommand};
use serde_yaml_ng::Value;
use starry_core::{
    StarryConfig, StarryError, decrypt_secret, encrypt_secret, generate_master_key, load_tree_raw,
    resolve_master_key, set_value,
};

use super::CliContext;

#[derive(Debug, Args)]
#[command(
    about = "Encrypt secrets with AES-256-GCM (`enc:` block + `!enc.<name>` references)",
    after_help = "\
Examples:
  starry secret keygen
  starry secret set bocchi_wg_key \"<secret>\"
  starry secret get bocchi_wg_key
  starry secret ls
  # Then reference it anywhere in config:
  #   private_key: \"!enc.bocchi_wg_key\""
)]
pub struct SecretArgs {
    #[command(subcommand)]
    pub action: SecretAction,
}

#[derive(Debug, Subcommand)]
pub enum SecretAction {
    /// Generate a new 32-byte STARRY_MASTER_KEY in base64
    Keygen,

    /// Encrypt a value and store it under `enc.<name>`
    Set {
        /// Key name inside the `enc:` block
        name: String,

        /// Plaintext secret value
        value: String,

        /// Master key in base64 (defaults to STARRY_MASTER_KEY env var)
        #[arg(long)]
        master_key: Option<String>,
    },

    /// Decrypt and print the secret stored at `enc.<name>`
    Get {
        /// Key name inside the `enc:` block
        name: String,

        /// Master key in base64 (defaults to STARRY_MASTER_KEY env var)
        #[arg(long)]
        master_key: Option<String>,
    },

    /// List all secret names inside the `enc:` block (without values)
    #[command(visible_alias = "list")]
    Ls,
}

pub fn run(args: SecretArgs, ctx: &CliContext) -> Result<(), Box<dyn std::error::Error>> {
    match args.action {
        SecretAction::Keygen => {
            println!("{}", generate_master_key()?);
            Ok(())
        }
        SecretAction::Set {
            name,
            value,
            master_key,
        } => {
            if name.trim().is_empty() || name.contains('.') {
                return Err(Box::new(StarryError::Validation(format!(
                    "invalid secret name `{name}` (must be non-empty and contain no dots)"
                ))));
            }
            let key = resolve_master_key(master_key.as_deref())?;
            let path = format!("enc.{name}");
            let envelope = encrypt_secret(&key, &path, &value)?;
            set_value(&ctx.config_dir, &path, Value::String(envelope))?;
            println!("OK: encrypted `{path}` (reference: `!{path}`)");
            Ok(())
        }
        SecretAction::Get { name, master_key } => {
            let key = resolve_master_key(master_key.as_deref())?;
            let tree = load_tree_raw(&ctx.config_dir)?;
            let cfg = StarryConfig::from_value(&tree)?;
            let path = format!("enc.{name}");
            let envelope = cfg
                .enc
                .get(&name)
                .ok_or_else(|| StarryError::KeyNotFound(path.clone()))?;
            let plain = decrypt_secret(&key, &path, envelope)?;
            println!("{plain}");
            Ok(())
        }
        SecretAction::Ls => {
            let tree = load_tree_raw(&ctx.config_dir)?;
            let cfg = StarryConfig::from_value(&tree)?;
            if cfg.enc.is_empty() {
                println!("No secrets in `enc:`.");
            } else {
                for name in cfg.enc.keys() {
                    println!("{name} -> !enc.{name}");
                }
            }
            Ok(())
        }
    }
}
