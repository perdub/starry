use std::fs;
use std::path::Path;

use serde_yaml_ng::Value;
use starry_core::{
    HostConfig, SshConfig, StarryConfig, StarryError, get_path, load_tree, remove_host,
    remove_value, set_host, set_value,
};
use tempfile::tempdir;

fn write(base: &Path, rel: &str, content: &str) {
    let full = base.join(rel);
    if let Some(parent) = full.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(full, content).unwrap();
}

#[test]
fn set_value_writes_to_root_starry_file() {
    let dir = tempdir().unwrap();
    write(dir.path(), "starry", "version: \"1.0\"\n");

    set_value(
        dir.path(),
        "cluster.name",
        Value::String("kessoku".to_string()),
    )
    .unwrap();

    let tree = load_tree(dir.path()).unwrap();
    assert_eq!(get_path(&tree, "version").unwrap().as_str(), Some("1.0"));
    assert_eq!(
        get_path(&tree, "cluster.name").unwrap().as_str(),
        Some("kessoku")
    );
}

#[test]
fn set_value_updates_nested_yaml_file_in_place() {
    let dir = tempdir().unwrap();
    write(dir.path(), "starry", "version: \"1.0\"\n");
    write(
        dir.path(),
        "hosts/ryo.yml",
        "address: 203.0.113.5\nssh:\n  login: deploy\n  port: 22\n  password: old\n",
    );

    set_value(dir.path(), "hosts.ryo.ssh.port", Value::from(2222)).unwrap();

    // The root configuration must not gain a hosts key.
    let root_raw = fs::read_to_string(dir.path().join("starry")).unwrap();
    assert!(!root_raw.contains("ryo"));

    let tree = load_tree(dir.path()).unwrap();
    assert_eq!(
        get_path(&tree, "hosts.ryo.ssh.port").unwrap().as_u64(),
        Some(2222)
    );
    assert_eq!(
        get_path(&tree, "hosts.ryo.ssh.login").unwrap().as_str(),
        Some("deploy")
    );
}

#[test]
fn set_value_updates_mounted_text_file_directly() {
    let dir = tempdir().unwrap();
    write(dir.path(), "starry", "version: \"1.0\"\n");
    write(dir.path(), "hosts", "127.0.0.1 localhost\n");

    set_value(
        dir.path(),
        "hosts",
        Value::String("127.0.0.1 localhost\n10.0.0.1 app\n".to_string()),
    )
    .unwrap();

    let raw = fs::read_to_string(dir.path().join("hosts")).unwrap();
    assert_eq!(raw, "127.0.0.1 localhost\n10.0.0.1 app\n");

    let tree = load_tree(dir.path()).unwrap();
    assert_eq!(
        get_path(&tree, "hosts").unwrap().as_str(),
        Some("127.0.0.1 localhost\n10.0.0.1 app\n")
    );
}

#[test]
fn remove_value_removes_from_root_and_mounted_files() {
    let dir = tempdir().unwrap();
    write(dir.path(), "starry", "a: 1\nb: 2\n");
    write(dir.path(), "notes", "hello\n");
    write(
        dir.path(),
        "hosts/ryo.yml",
        "address: 1.2.3.4\nssh:\n  login: root\n  password: p\n",
    );

    remove_value(dir.path(), "a").unwrap();
    remove_value(dir.path(), "notes").unwrap();
    remove_value(dir.path(), "hosts.ryo").unwrap();

    assert!(!dir.path().join("notes").exists());
    assert!(!dir.path().join("hosts/ryo.yml").exists());

    let tree = load_tree(dir.path()).unwrap();
    assert!(get_path(&tree, "a").is_none());
    assert_eq!(get_path(&tree, "b").unwrap().as_u64(), Some(2));
    assert!(get_path(&tree, "notes").is_none());
    assert!(get_path(&tree, "hosts.ryo").is_none());

    let err = remove_value(dir.path(), "missing.key").unwrap_err();
    assert!(matches!(err, StarryError::KeyNotFound(_)));
}

#[test]
fn set_host_and_remove_host_work_and_validate() {
    let dir = tempdir().unwrap();
    write(dir.path(), "starry", "version: \"1.0\"\n");

    let bad = HostConfig {
        address: "10.0.0.1".to_string(),
        ssh: SshConfig {
            login: "root".to_string(),
            port: 22,
            password: None,
            key: None,
        },
        wg: None,
    };
    assert!(matches!(
        set_host(dir.path(), "bad", &bad).unwrap_err(),
        StarryError::Validation(_)
    ));

    let good = HostConfig {
        address: "198.51.100.10".to_string(),
        ssh: SshConfig {
            login: "root".to_string(),
            port: 2222,
            password: Some("secret".to_string()),
            key: None,
        },
        wg: None,
    };
    set_host(dir.path(), "bocchi", &good).unwrap();

    let tree = load_tree(dir.path()).unwrap();
    let cfg = StarryConfig::from_value(&tree).unwrap();
    assert_eq!(cfg.hosts.get("bocchi"), Some(&good));

    remove_host(dir.path(), "bocchi").unwrap();
    let tree_after = load_tree(dir.path()).unwrap();
    let cfg_after = StarryConfig::from_value(&tree_after).unwrap();
    assert!(cfg_after.hosts.is_empty());
}
#[test]
fn overlay_can_reimport_a_service_using_an_existing_external_volume() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    write(root, "starry.yaml", "volumes: {data: {external: true}}\n");
    write(root, "volumes.yaml", "shared: {external: true}\n");
    let overlay = serde_yaml_ng::from_str(
        "volumes: {data: {external: true}, shared: {external: true}}\nservices: {web: {image: nginx}}",
    )
    .unwrap();

    starry_core::tree::add_overlay(root, &overlay, |_| Ok(())).unwrap();
    let first = fs::read_to_string(root.join("starry.yaml")).unwrap();
    starry_core::tree::add_overlay(root, &overlay, |_| Ok(())).unwrap();

    let tree = load_tree(root).unwrap();
    assert_eq!(
        get_path(&tree, "services.web.image").unwrap().as_str(),
        Some("nginx")
    );
    assert_eq!(
        get_path(&tree, "volumes.shared.external")
            .unwrap()
            .as_bool(),
        Some(true)
    );
    assert_eq!(fs::read_to_string(root.join("starry.yaml")).unwrap(), first);
}

#[test]
fn overlay_conflict_does_not_change_config_on_disk() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let original = "services: {app: {web: {image: nginx:alpine}}}\n";
    fs::write(root.join("starry.yaml"), original).unwrap();
    let overlay =
        serde_yaml_ng::from_str("services: {app: {extra: {image: alpine}, web: {image: caddy:2}}}")
            .unwrap();
    let result = starry_core::tree::add_overlay(root, &overlay, |_| Ok(()));
    assert!(
        result
            .unwrap_err()
            .to_string()
            .contains("services.app.web.image")
    );
    assert_eq!(
        fs::read_to_string(root.join("starry.yaml")).unwrap(),
        original
    );
}
