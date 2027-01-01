pub mod agent;
pub mod bundle;
pub mod config;
pub mod crypto;
pub mod error;
pub mod firewall;
pub mod mesh;
pub mod network;
pub mod postgres;
pub mod private_network;
pub mod prompt;
pub mod refs;
pub mod ssh;
pub mod tree;

pub use agent::{
    AgentStatus, NetworkInterface, classify_interface, collect_status, format_interfaces_summary,
    parse_ip_brief_addr, parse_ip_brief_addr_full, parse_proc_net_dev, run_monitor_loop,
};
pub use bundle::{export_bundle, import_bundle};
pub use config::{HostConfig, SshConfig, StarryConfig, remove_host, set_host};
pub use crypto::{
    ENC_PREFIX, MASTER_KEY_ENV, decode_master_key, decrypt_secret, encrypt_secret,
    generate_master_key, is_encrypted, resolve_master_key,
};
pub use error::StarryError;
pub use mesh::{
    LISTEN_PORT_MAX, LISTEN_PORT_MIN, MESH_INTERFACE, MESH_KEEPALIVE_SECS, WgNodeConfig,
    allocate_mesh_subnet, generate_wg_keypair, random_listen_port, render_wg_config,
};
pub use prompt::{FieldSpec, resolve_field, resolve_field_with_io};
pub use refs::resolve_refs;
pub use ssh::{
    HostStats, bootstrap_user, bootstrap_user_with_password_change, generate_ed25519_keypair,
    generate_host_name, is_password_change_required, parse_host_stats, probe_host,
    probe_host_agent, run_ssh, run_ssh_with_password_change, select_askpass_response, upload_bytes,
    validate_unix_username,
};
pub use tree::{get_path, load_tree, load_tree_raw, remove_value, set_value};
