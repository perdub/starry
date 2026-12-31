use std::fs;
use std::path::{Path, PathBuf};

use clap::{Args, Subcommand};
use starry_core::{
    FieldSpec, HostConfig, SshConfig, StarryConfig, StarryError,
    bootstrap_user_with_password_change, format_interfaces_summary, generate_ed25519_keypair,
    generate_host_name, load_tree, probe_host, probe_host_agent, remove_host, resolve_field,
    set_host,
};

use super::CliContext;

/// Declarative parameter specifications for `starry hosts add`.
const SPEC_NAME: FieldSpec<'static> = FieldSpec {
    flag: "name",
    question: "What name do you want to use (Enter to auto-generate)?",
    description: "host name in configuration",
    default: None,
    required: false,
};

const SPEC_ADDRESS: FieldSpec<'static> = FieldSpec {
    flag: "--address",
    question: "What server address (IP or domain)?",
    description: "server IP address or domain name",
    default: None,
    required: true,
};

const SPEC_LOGIN: FieldSpec<'static> = FieldSpec {
    flag: "--login",
    question: "What SSH login?",
    description: "SSH username",
    default: Some("root"),
    required: true,
};

const SPEC_PORT: FieldSpec<'static> = FieldSpec {
    flag: "--port",
    question: "What SSH port?",
    description: "SSH port (1..=65535)",
    default: Some("22"),
    required: true,
};

const SPEC_AUTH_MODE: FieldSpec<'static> = FieldSpec {
    flag: "--password | --key | --key-file",
    question: "Auth method (password / key)?",
    description: "SSH authentication method",
    default: Some("password"),
    required: true,
};

const SPEC_PASSWORD: FieldSpec<'static> = FieldSpec {
    flag: "--password",
    question: "SSH password?",
    description: "SSH password",
    default: None,
    required: true,
};

const SPEC_KEY_PATH: FieldSpec<'static> = FieldSpec {
    flag: "--key-file",
    question: "Path to SSH private key file?",
    description: "path to SSH private key file",
    default: None,
    required: true,
};

const SPEC_BOOTSTRAP_USER: FieldSpec<'static> = FieldSpec {
    flag: "--user",
    question: "User to create with sudo and Ed25519 key (optional, Enter to skip)?",
    description: "user to create during --bootstrap",
    default: None,
    required: false,
};

#[derive(Debug, Args)]
#[command(
    about = "Manage hosts and SSH settings",
    after_help = "\
Examples:
  starry hosts ls
  starry hosts ls --no-stats
  starry hosts add
  starry hosts add bocchi --non-interactive --address 198.51.100.10 --login root --password secret
  starry hosts add --non-interactive --address 198.51.100.10 --login root --password secret --bootstrap --user starry
  starry hosts rm bocchi"
)]
pub struct HostsArgs {
    #[command(subcommand)]
    pub action: Option<HostsAction>,

    /// Do not query hosts over SSH (show config data only)
    #[arg(long)]
    pub no_stats: bool,
}

#[derive(Debug, Subcommand)]
pub enum HostsAction {
    /// List hosts with CPU, RAM, disk, and network interfaces over SSH
    #[command(visible_alias = "list")]
    Ls {
        /// Do not query hosts over SSH (show config data only)
        #[arg(long)]
        no_stats: bool,
    },

    /// Add or update a host (interactive prompts or flags with --non-interactive)
    Add(HostAddArgs),

    /// Remove a host from configuration
    #[command(visible_alias = "delete")]
    Rm {
        /// Host name
        name: String,
    },
}

#[derive(Debug, Args)]
pub struct HostAddArgs {
    /// Host name (prompted or auto-generated from address when omitted)
    pub name: Option<String>,

    /// IP address or domain name
    #[arg(long)]
    pub address: Option<String>,

    /// SSH login username
    #[arg(long)]
    pub login: Option<String>,

    /// SSH port (default: 22)
    #[arg(long)]
    pub port: Option<u16>,

    /// SSH password
    #[arg(long, conflicts_with_all = ["key", "key_file"])]
    pub password: Option<String>,

    /// Inline SSH private key content
    #[arg(long, conflicts_with_all = ["password", "key_file"])]
    pub key: Option<String>,

    /// Path to SSH private key file
    #[arg(long, conflicts_with_all = ["password", "key"])]
    pub key_file: Option<PathBuf>,

    /// New password if the server requires a forced password change on first login
    #[arg(long)]
    pub new_password: Option<String>,

    /// Over SSH, create a user with passwordless sudo, generate an Ed25519 key, and save it to config
    #[arg(long)]
    pub bootstrap: bool,

    /// Username to create when using --bootstrap
    #[arg(long)]
    pub user: Option<String>,
}

pub fn run(args: HostsArgs, ctx: &CliContext) -> Result<(), Box<dyn std::error::Error>> {
    let dir = &ctx.config_dir;

    match args.action {
        None => list_hosts(dir, args.no_stats),
        Some(HostsAction::Ls { no_stats }) => list_hosts(dir, no_stats),
        Some(HostsAction::Add(add_args)) => add_host(add_args, dir, ctx.non_interactive),
        Some(HostsAction::Rm { name }) => {
            remove_host(dir, &name)?;
            println!("OK: removed host `{name}`");
            Ok(())
        }
    }
}

fn list_hosts(path: &Path, no_stats: bool) -> Result<(), Box<dyn std::error::Error>> {
    let tree = load_tree(path)?;
    let config = StarryConfig::from_value(&tree)?;
    if config.hosts.is_empty() {
        println!("No hosts configured.");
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
        } else if let Ok(agent) = probe_host_agent(host) {
            let mem = match (agent.mem_used_mib, agent.mem_total_mib) {
                (Some(u), Some(t)) => format!("{u}/{t}MiB"),
                _ => "?".to_string(),
            };
            let ifaces = format_interfaces_summary(&agent.interfaces);
            println!("{base} | agent cpu={} mem={mem} {ifaces}", agent.cpus);
        } else {
            match probe_host(host) {
                Ok(stats) => println!("{base} | {stats}"),
                Err(err) => println!("{base} | offline ({err})"),
            }
        }
    }
    Ok(())
}

fn add_host(
    args: HostAddArgs,
    config_dir: &Path,
    non_interactive: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let master_key = starry_core::resolve_master_key(None)?;
    let tree = load_tree(config_dir)?;
    let existing = StarryConfig::from_value(&tree)?.hosts;

    let address = resolve_field(&SPEC_ADDRESS, args.address, non_interactive)?
        .ok_or_else(|| StarryError::Validation("missing `--address`".to_string()))?;

    let raw_name = resolve_field(&SPEC_NAME, args.name, non_interactive)?;
    let host_name = raw_name.unwrap_or_else(|| generate_host_name(&address, &existing));

    let login = resolve_field(&SPEC_LOGIN, args.login, non_interactive)?
        .ok_or_else(|| StarryError::Validation("missing `--login`".to_string()))?;

    let port_str = resolve_field(
        &SPEC_PORT,
        args.port.map(|p| p.to_string()),
        non_interactive,
    )?
    .unwrap_or_else(|| "22".to_string());
    let port: u16 = port_str
        .parse()
        .map_err(|_| StarryError::Validation(format!("invalid port `{port_str}`")))?;

    let (password, key) = match (args.password, args.key, args.key_file) {
        (Some(p), None, None) => (Some(p), None),
        (None, Some(k), None) => (None, Some(k)),
        (None, None, Some(kf)) => {
            let content =
                fs::read_to_string(&kf).map_err(|source| StarryError::Io { path: kf, source })?;
            (None, Some(content))
        }
        (None, None, None) => {
            if non_interactive {
                return Err(Box::new(StarryError::Validation(
                    "in --non-interactive mode specify `--password`, `--key`, or `--key-file`"
                        .to_string(),
                )));
            }
            let mode = resolve_field(&SPEC_AUTH_MODE, None, false)?
                .unwrap_or_else(|| "password".to_string())
                .to_ascii_lowercase();
            if mode.starts_with('k') {
                let kf = resolve_field(&SPEC_KEY_PATH, None, false)?
                    .ok_or_else(|| StarryError::Validation("missing key file path".to_string()))?;
                let kf_path = PathBuf::from(kf);
                let content = fs::read_to_string(&kf_path).map_err(|source| StarryError::Io {
                    path: kf_path,
                    source,
                })?;
                (None, Some(content))
            } else {
                let p = resolve_field(&SPEC_PASSWORD, None, false)?
                    .ok_or_else(|| StarryError::Validation("missing password".to_string()))?;
                (Some(p), None)
            }
        }
        _ => {
            return Err(Box::new(StarryError::Validation(
                "specify only one auth method: --password, --key, or --key-file".to_string(),
            )));
        }
    };

    let initial_host = HostConfig {
        address,
        ssh: SshConfig {
            login,
            port,
            password,
            key,
        },
        wg: None,
    };
    initial_host.validate(&host_name)?;

    let bootstrap_user_name = if args.bootstrap {
        Some(args.user.unwrap_or_else(|| "starry".to_string()))
    } else if non_interactive {
        None
    } else {
        resolve_field(&SPEC_BOOTSTRAP_USER, args.user, false)?
    };

    let mut final_host = if let Some(target_user) = bootstrap_user_name {
        let (priv_key, pub_key) = generate_ed25519_keypair(&format!("starry@{host_name}"))?;
        eprintln!(
            "Bootstrapping user `{target_user}` with sudo and SSH key on {}...",
            initial_host.address
        );
        bootstrap_user_with_password_change(
            &initial_host,
            &target_user,
            &pub_key,
            args.new_password.as_deref(),
        )?;
        HostConfig {
            address: initial_host.address,
            ssh: SshConfig {
                login: target_user,
                port: initial_host.ssh.port,
                password: None,
                key: Some(priv_key),
            },
            wg: None,
        }
    } else {
        initial_host
    };

    if let Some(password) = &mut final_host.ssh.password {
        *password = starry_core::encrypt_secret(
            &master_key,
            &format!("hosts.{host_name}.ssh.password"),
            password,
        )?;
    }
    if let Some(key) = &mut final_host.ssh.key {
        *key =
            starry_core::encrypt_secret(&master_key, &format!("hosts.{host_name}.ssh.key"), key)?;
    }
    set_host(config_dir, &host_name, &final_host)?;
    println!(
        "OK: saved host `{host_name}` ({}@{}:{}, auth: {})",
        final_host.ssh.login,
        final_host.address,
        final_host.ssh.port,
        final_host.ssh.auth_kind()
    );
    Ok(())
}
