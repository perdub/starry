use clap::{Args, Subcommand};
use serde_yaml_ng::Value;
use starry_core::{
    StarryConfig, StarryError, decrypt_secret, encrypt_secret, generate_master_key, load_tree_raw,
    resolve_master_key, set_value,
};

use super::CliContext;

#[derive(Debug, Args)]
#[command(
    about = "Шифрование секретов AES-256-GCM (блок `enc:` + ссылки `!enc.<name>`)",
    after_help = "\
Примеры:
  starry secret keygen
  starry secret set bocchi_wg_key \"<secret>\"
  starry secret get bocchi_wg_key
  starry secret ls
  # Затем в любом месте конфига можно ссылаться:
  #   private_key: \"!enc.bocchi_wg_key\""
)]
pub struct SecretArgs {
    #[command(subcommand)]
    pub action: SecretAction,
}

#[derive(Debug, Subcommand)]
pub enum SecretAction {
    /// Сгенерировать новый 32-байтовый STARRY_MASTER_KEY в base64
    Keygen,

    /// Зашифровать значение и сохранить в `enc.<name>`
    Set {
        /// Имя ключа внутри блока `enc:`
        name: String,

        /// Открытое значение секрета
        value: String,

        /// Мастер-ключ в base64 (по умолчанию из env STARRY_MASTER_KEY)
        #[arg(long)]
        master_key: Option<String>,
    },

    /// Расшифровать и вывести секрет из `enc.<name>`
    Get {
        /// Имя ключа внутри блока `enc:`
        name: String,

        /// Мастер-ключ в base64 (по умолчанию из env STARRY_MASTER_KEY)
        #[arg(long)]
        master_key: Option<String>,
    },

    /// Вывести список ключей в блоке `enc:` (без значений)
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
                    "некорректное имя секрета `{name}` (не должно быть пустым или содержать точку)"
                ))));
            }
            let key = resolve_master_key(master_key.as_deref())?;
            let path = format!("enc.{name}");
            let envelope = encrypt_secret(&key, &path, &value)?;
            set_value(&ctx.config_dir, &path, Value::String(envelope))?;
            println!("OK: секрет `{path}` зашифрован (ссылка: `!{path}`)");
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
                println!("Секреты в блоке `enc:` не заданы.");
            } else {
                for name in cfg.enc.keys() {
                    println!("{name} -> !enc.{name}");
                }
            }
            Ok(())
        }
    }
}
