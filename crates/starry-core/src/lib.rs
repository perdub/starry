pub mod agent;
pub mod bundle;
pub mod config;
pub mod error;
pub mod prompt;
pub mod ssh;
pub mod tree;

pub use agent::{
    AgentStatus, NetworkInterface, classify_interface, collect_status, format_interfaces_summary,
    parse_ip_brief_addr, parse_ip_brief_addr_full, parse_proc_net_dev, run_monitor_loop,
};
pub use bundle::{export_bundle, import_bundle};
pub use config::{HostConfig, SshConfig, StarryConfig, remove_host, set_host};
pub use error::StarryError;
pub use prompt::{FieldSpec, resolve_field, resolve_field_with_io};
pub use ssh::{
    HostStats, bootstrap_user, bootstrap_user_with_password_change, generate_ed25519_keypair,
    generate_host_name, is_password_change_required, parse_host_stats, probe_host,
    probe_host_agent, run_ssh, run_ssh_with_password_change, select_askpass_response, upload_bytes,
    validate_unix_username,
};
pub use tree::{get_path, load_tree, remove_value, set_value};
