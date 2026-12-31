use std::fs;
use std::path::Path;

use starry_core::{StarryConfig, StarryError, load_tree};
use tempfile::tempdir;

fn write(base: &Path, rel: &str, content: &str) {
    let full = base.join(rel);
    if let Some(parent) = full.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(full, content).unwrap();
}

#[test]
fn parses_hosts_with_password_and_key() {
    let dir = tempdir().unwrap();
    write(
        dir.path(),
        "starry",
        r#"
hosts:
  bocchi:
    address: 198.51.100.10
    ssh:
      login: root
      password: secret
  nijika:
    address: 198.51.100.11
    ssh:
      login: admin
      port: 2222
      key: "-----BEGIN OPENSSH PRIVATE KEY-----\nabc\n"
extra_field: kept
"#,
    );

    let tree = load_tree(dir.path()).unwrap();
    let cfg = StarryConfig::from_value(&tree).unwrap();

    assert_eq!(cfg.hosts.len(), 2);

    let bocchi = &cfg.hosts["bocchi"];
    assert_eq!(bocchi.address, "198.51.100.10");
    assert_eq!(bocchi.ssh.login, "root");
    assert_eq!(bocchi.ssh.port, 22);
    assert_eq!(bocchi.ssh.password.as_deref(), Some("secret"));
    assert_eq!(bocchi.ssh.key, None);
    assert_eq!(bocchi.ssh.auth_kind(), "password");

    let nijika = &cfg.hosts["nijika"];
    assert_eq!(nijika.address, "198.51.100.11");
    assert_eq!(nijika.ssh.login, "admin");
    assert_eq!(nijika.ssh.port, 2222);
    assert_eq!(nijika.ssh.password, None);
    assert!(nijika.ssh.key.is_some());
    assert_eq!(nijika.ssh.auth_kind(), "key");
}

#[test]
fn parses_hosts_split_across_folders_and_key_file() {
    let dir = tempdir().unwrap();
    write(dir.path(), "starry", "version: \"1.0\"\n");
    write(
        dir.path(),
        "hosts/ryo.yml",
        "address: 203.0.113.5\nssh:\n  login: deploy\n  port: 22022\n",
    );
    write(
        dir.path(),
        "hosts/ryo/ssh/key",
        "-----BEGIN OPENSSH PRIVATE KEY-----\nkeydata\n",
    );

    let tree = load_tree(dir.path()).unwrap();
    let cfg = StarryConfig::from_value(&tree).unwrap();

    let ryo = &cfg.hosts["ryo"];
    assert_eq!(ryo.address, "203.0.113.5");
    assert_eq!(ryo.ssh.login, "deploy");
    assert_eq!(ryo.ssh.port, 22022);
    assert_eq!(
        ryo.ssh.key.as_deref(),
        Some("-----BEGIN OPENSSH PRIVATE KEY-----\nkeydata\n")
    );
}

#[test]
fn rejects_host_without_password_or_key() {
    let dir = tempdir().unwrap();
    write(
        dir.path(),
        "starry",
        "hosts:\n  srv:\n    address: 1.2.3.4\n    ssh:\n      login: root\n",
    );

    let tree = load_tree(dir.path()).unwrap();
    let err = StarryConfig::from_value(&tree).unwrap_err();
    assert!(matches!(err, StarryError::Validation(_)));
}

#[test]
fn rejects_host_with_both_password_and_key() {
    let dir = tempdir().unwrap();
    write(
        dir.path(),
        "starry",
        "hosts:\n  srv:\n    address: 1.2.3.4\n    ssh:\n      login: root\n      password: p\n      key: k\n",
    );

    let tree = load_tree(dir.path()).unwrap();
    let err = StarryConfig::from_value(&tree).unwrap_err();
    assert!(matches!(err, StarryError::Validation(_)));
}

#[test]
fn rejects_host_with_zero_port() {
    let dir = tempdir().unwrap();
    write(
        dir.path(),
        "starry",
        "hosts:\n  srv:\n    address: 1.2.3.4\n    ssh:\n      login: root\n      port: 0\n      password: p\n",
    );

    let tree = load_tree(dir.path()).unwrap();
    let err = StarryConfig::from_value(&tree).unwrap_err();
    assert!(matches!(err, StarryError::Validation(_)));
}

#[test]
fn rejects_host_with_empty_address_or_login() {
    let dir = tempdir().unwrap();
    write(
        dir.path(),
        "starry",
        "hosts:\n  srv:\n    address: \"  \"\n    ssh:\n      login: root\n      password: p\n",
    );

    let tree = load_tree(dir.path()).unwrap();
    assert!(matches!(
        StarryConfig::from_value(&tree).unwrap_err(),
        StarryError::Validation(_)
    ));

    write(
        dir.path(),
        "starry",
        "hosts:\n  srv:\n    address: 1.2.3.4\n    ssh:\n      login: \"\"\n      password: p\n",
    );
    let tree = load_tree(dir.path()).unwrap();
    assert!(matches!(
        StarryConfig::from_value(&tree).unwrap_err(),
        StarryError::Validation(_)
    ));
}
#[test]
fn repository_example_matches_configuration_schema() {
    let example = include_str!("../../../starry.example.yaml");
    let config = StarryConfig::from_value(&serde_yaml_ng::from_str(example).unwrap()).unwrap();
    assert!(
        config.compose_for("app").unwrap()["services"]
            .get("web")
            .is_some()
    );
}

#[test]
fn compose_contains_only_services_for_selected_host() {
    let tree = serde_yaml_ng::from_str(
        r#"
hosts:
  app: {address: app.example.test, ssh: {login: deploy, key: key}}
  edge: {address: edge.example.test, ssh: {login: deploy, key: key}}
services:
  web:
    image: nginx:alpine
    x-starry: {hosts: [app]}
    ports: ["8080:80"]
    volumes: ["/srv/web:/usr/share/nginx/html:ro"]
    configs: ["nginx"]
  proxy: {image: caddy:alpine, x-starry: {hosts: [edge]}}
configs:
  nginx: {content: 'proxy_set_header Host $host;'}
volumes:
  other-host-volume: {external: true}
"#,
    )
    .unwrap();
    let config = starry_core::StarryConfig::from_value(&tree).unwrap();
    let compose = config.compose_for("app").unwrap();
    assert_eq!(
        compose["services"]["web"]["image"].as_str(),
        Some("nginx:alpine")
    );
    assert_eq!(
        compose["services"]["web"]["volumes"][0].as_str(),
        Some("/srv/web:/usr/share/nginx/html:ro")
    );
    assert!(compose["services"].get("proxy").is_none());
    assert!(compose.get("volumes").is_none());
    assert_eq!(
        compose["configs"]["nginx"]["content"].as_str(),
        Some("proxy_set_header Host $$host;")
    );
}
