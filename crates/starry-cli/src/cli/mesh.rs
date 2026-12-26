use std::collections::BTreeSet;

use clap::{Args, Subcommand};
use serde_yaml_ng::Value;
use starry_core::{
    StarryConfig, WgNodeConfig, allocate_mesh_subnet, decrypt_secret, encrypt_secret,
    generate_wg_keypair, is_encrypted, load_tree, load_tree_raw, random_listen_port,
    render_wg_config, resolve_master_key, set_value,
};

use super::CliContext;

#[derive(Debug, Args)]
#[command(
    about = "WireGuard-меш (`starry0`): ключи, случайные порты, IPv6 ULA /48 и безопасный конфиг",
    after_help = "\
Примеры:
  starry mesh init
  starry mesh init --public bocchi
  starry mesh ls
  starry mesh show bocchi
  starry mesh show bocchi --raw"
)]
pub struct MeshArgs {
    #[command(subcommand)]
    pub action: MeshAction,
}

#[derive(Debug, Subcommand)]
pub enum MeshAction {
    /// Сгенерировать WG-ключи, случайный порт и /48 IPv6 ULA для хостов без секции `wg`
    Init {
        /// Имена публичных входных нод (через запятую или повторным флагом)
        #[arg(long = "public", value_delimiter = ',')]
        public_nodes: Vec<String>,

        /// Мастер-ключ для шифрования приватных ключей в `enc:` (иначе STARRY_MASTER_KEY)
        #[arg(long)]
        master_key: Option<String>,
    },

    /// Показать все ноды меша
    #[command(visible_alias = "list")]
    Ls,

    /// Показать безопасный конфиг `starry0` для указанной ноды (без 0.0.0.0/0 и ::/0)
    Show {
        /// Имя хоста
        host: String,

        /// Показать реальный PrivateKey вместо `<masked>`
        #[arg(long)]
        raw: bool,

        /// Мастер-ключ для расшифровки `ENC[...]` при `--raw`
        #[arg(long)]
        master_key: Option<String>,
    },
}

pub fn run(args: MeshArgs, ctx: &CliContext) -> Result<(), Box<dyn std::error::Error>> {
    match args.action {
        MeshAction::Init {
            public_nodes,
            master_key,
        } => init_mesh(ctx, &public_nodes, master_key.as_deref()),
        MeshAction::Ls => list_mesh(ctx),
        MeshAction::Show {
            host,
            raw,
            master_key,
        } => show_mesh(ctx, &host, raw, master_key.as_deref()),
    }
}

fn init_mesh(
    ctx: &CliContext,
    public_nodes: &[String],
    master_key_opt: Option<&str>,
) -> Result<(), Box<dyn std::error::Error>> {
    let public_set: BTreeSet<&str> = public_nodes.iter().map(String::as_str).collect();
    let tree_raw = load_tree_raw(&ctx.config_dir)?;
    let mut cfg = StarryConfig::from_value(&tree_raw)?;

    let master_key = match master_key_opt {
        Some(k) => Some(resolve_master_key(Some(k))?),
        None => resolve_master_key(None).ok(),
    };

    let host_names: Vec<String> = cfg.hosts.keys().cloned().collect();
    let mut initialized = 0usize;

    for name in host_names {
        if cfg.hosts[&name].wg.is_some() {
            continue;
        }
        let (priv_b64, pub_b64) = generate_wg_keypair()?;
        let listen_port = random_listen_port()?;
        let (address, prefix) = allocate_mesh_subnet(&cfg.hosts);
        let is_public = public_set.contains(name.as_str());

        let stored_priv = if let Some(mk) = &master_key {
            let enc_name = format!("{name}_wg_private_key");
            let enc_path = format!("enc.{enc_name}");
            let envelope = encrypt_secret(mk, &enc_path, &priv_b64)?;
            set_value(&ctx.config_dir, &enc_path, Value::String(envelope))?;
            format!("!{enc_path}")
        } else {
            priv_b64
        };

        let wg = WgNodeConfig {
            private_key: stored_priv,
            public_key: pub_b64,
            listen_port,
            address,
            prefix,
            public: is_public,
            exit: false,
        };

        let wg_val = serde_yaml_ng::to_value(&wg)?;
        set_value(&ctx.config_dir, &format!("hosts.{name}.wg"), wg_val)?;
        if let Some(h) = cfg.hosts.get_mut(&name) {
            h.wg = Some(wg);
        }
        initialized += 1;
    }

    if initialized == 0 {
        println!("OK: все хосты уже настроены для меша.");
    } else if master_key.is_some() {
        println!(
            "OK: инициализировано нод меша: {initialized} (приватные ключи зашифрованы в `enc:` со ссылками `!enc.*`)"
        );
    } else {
        println!(
            "OK: инициализировано нод меша: {initialized} (подсказка: задайте STARRY_MASTER_KEY для шифрования ключей в `enc:`)"
        );
    }

    Ok(())
}

fn list_mesh(ctx: &CliContext) -> Result<(), Box<dyn std::error::Error>> {
    let tree = load_tree(&ctx.config_dir)?;
    let cfg = StarryConfig::from_value(&tree)?;
    let mut found = false;

    for (name, host) in &cfg.hosts {
        let Some(wg) = &host.wg else {
            continue;
        };
        found = true;
        let role = if wg.public { "public" } else { "nat" };
        println!(
            "{name}: {} ({role}) port={} pubkey={}",
            wg.address, wg.listen_port, wg.public_key
        );
    }

    if !found {
        println!("Ноды меша не настроены (запустите `starry mesh init`).");
    }

    Ok(())
}

fn show_mesh(
    ctx: &CliContext,
    host_name: &str,
    raw: bool,
    master_key_opt: Option<&str>,
) -> Result<(), Box<dyn std::error::Error>> {
    let tree_raw = load_tree_raw(&ctx.config_dir)?;
    let tree_resolved = load_tree(&ctx.config_dir)?;
    let mut cfg = StarryConfig::from_value(&tree_resolved)?;

    if raw
        && let Some(host) = cfg.hosts.get_mut(host_name)
        && let Some(wg) = host.wg.as_mut()
        && is_encrypted(&wg.private_key)
    {
        let mk = resolve_master_key(master_key_opt)?;
        let aad_path = tree_raw
            .as_mapping()
            .and_then(|m| m.get("hosts"))
            .and_then(|v| v.as_mapping())
            .and_then(|m| m.get(host_name))
            .and_then(|v| v.as_mapping())
            .and_then(|m| m.get("wg"))
            .and_then(|v| v.as_mapping())
            .and_then(|m| m.get("private_key"))
            .and_then(|v| v.as_str())
            .and_then(|s| s.strip_prefix('!'))
            .map(ToString::to_string)
            .unwrap_or_else(|| format!("hosts.{host_name}.wg.private_key"));
        wg.private_key = decrypt_secret(&mk, &aad_path, &wg.private_key)?;
    }

    let rendered = render_wg_config(host_name, &cfg.hosts, !raw)?;
    print!("{rendered}");
    Ok(())
}
