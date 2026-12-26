use std::collections::BTreeMap;

use starry_core::{
    HostConfig, SshConfig, StarryError, generate_ed25519_keypair, generate_host_name,
    parse_host_stats, validate_unix_username,
};

#[test]
fn parses_host_stats_output() {
    let raw = "CPU=4\nMEM=1200/7980MiB\nDISK=14.2G/20.0G\n";
    let stats = parse_host_stats(raw);
    assert_eq!(stats.cpus, "4");
    assert_eq!(stats.mem, "1200/7980MiB");
    assert_eq!(stats.disk_free, "14.2G");
    assert_eq!(stats.disk_total, "20.0G");
    assert_eq!(
        stats.to_string(),
        "cpu=4 mem=1200/7980MiB disk=14.2G/20.0G free"
    );
}

#[test]
fn generates_unique_host_names() {
    let mut existing = BTreeMap::new();
    let first = generate_host_name("198.51.100.10", &existing);
    assert_eq!(first, "node-198-51-100-10");

    existing.insert(
        first,
        HostConfig {
            address: "198.51.100.10".to_string(),
            ssh: SshConfig {
                login: "root".to_string(),
                port: 22,
                password: Some("p".to_string()),
                key: None,
            },
            wg: None,
        },
    );

    let second = generate_host_name("198.51.100.10", &existing);
    assert_eq!(second, "node-198-51-100-10-2");
}

#[test]
fn validates_unix_usernames() {
    assert!(validate_unix_username("starry").is_ok());
    assert!(validate_unix_username("deploy_1-a").is_ok());
    assert!(matches!(
        validate_unix_username("").unwrap_err(),
        StarryError::Validation(_)
    ));
    assert!(matches!(
        validate_unix_username("root; rm -rf /").unwrap_err(),
        StarryError::Validation(_)
    ));
    assert!(matches!(
        validate_unix_username("Admin").unwrap_err(),
        StarryError::Validation(_)
    ));
}

#[test]
fn generates_ed25519_keypair_via_ssh_keygen() {
    let (priv_key, pub_key) = generate_ed25519_keypair("starry@test").unwrap();
    assert!(priv_key.contains("BEGIN OPENSSH PRIVATE KEY"));
    assert!(pub_key.starts_with("ssh-ed25519 "));
    assert!(pub_key.ends_with("starry@test"));
}

#[test]
fn askpass_selects_new_password_on_first_login_prompts() {
    use starry_core::{is_password_change_required, select_askpass_response};

    assert_eq!(
        select_askpass_response("root@1.2.3.4's password:", "old", Some("new")),
        "old"
    );
    assert_eq!(
        select_askpass_response("Current password:", "old", Some("new")),
        "old"
    );
    assert_eq!(
        select_askpass_response("New password:", "old", Some("new")),
        "new"
    );
    assert_eq!(
        select_askpass_response("Retype new password:", "old", Some("new")),
        "new"
    );
    assert_eq!(select_askpass_response("New password:", "old", None), "old");

    assert!(is_password_change_required(
        "You are required to change your password immediately (administrator enforced)."
    ));
    assert!(is_password_change_required("Your password has expired."));
    assert!(!is_password_change_required(
        "Permission denied, please try again."
    ));
}
