pub mod agent;
pub mod bundle;
pub mod config;
pub mod error;
pub mod prompt;
pub mod ssh;
pub mod tree;

pub use agent::{
    AgentStatus, NetworkInterface, collect_status, parse_ip_brief_addr, parse_proc_net_dev,
    run_monitor_loop,
};
pub use bundle::{export_bundle, import_bundle};
pub use config::{HostConfig, SshConfig, StarryConfig, remove_host, set_host};
pub use error::StarryError;
pub use prompt::{FieldSpec, resolve_field, resolve_field_with_io};
pub use ssh::{
    HostStats, bootstrap_user, generate_ed25519_keypair, generate_host_name, parse_host_stats,
    probe_host, run_ssh, upload_bytes, validate_unix_username,
};
pub use tree::{get_path, load_tree, remove_value, set_value};
