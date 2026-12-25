use std::fs;
use std::path::Path;

use starry_core::{StarryError, get_path, load_tree};
use tempfile::tempdir;

fn write(base: &Path, rel: &str, content: &str) {
    let full = base.join(rel);
    if let Some(parent) = full.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(full, content).unwrap();
}

#[test]
fn mounts_root_starry_and_hosts_file() {
    let dir = tempdir().unwrap();
    write(dir.path(), "starry", "version: \"1.0\"\ncluster: demo\n");
    write(
        dir.path(),
        "hosts",
        "127.0.0.1 localhost\n10.99.0.1 bocchi\n",
    );

    let tree = load_tree(dir.path()).unwrap();

    assert_eq!(get_path(&tree, "version").unwrap().as_str(), Some("1.0"));
    assert_eq!(get_path(&tree, "cluster").unwrap().as_str(), Some("demo"));
    assert_eq!(
        get_path(&tree, "hosts").unwrap().as_str(),
        Some("127.0.0.1 localhost\n10.99.0.1 bocchi\n")
    );
}

#[test]
fn mounts_nested_directories_and_deep_merges_yaml() {
    let dir = tempdir().unwrap();
    write(
        dir.path(),
        "starry",
        "nodes:\n  bocchi:\n    ip: 10.99.0.1\n",
    );
    write(
        dir.path(),
        "nodes/bocchi/meta.yml",
        "role: gateway\nport: 2222\n",
    );
    write(dir.path(), "nodes/bocchi/hosts", "10.99.0.1 bocchi.local\n");
    write(
        dir.path(),
        "nodes/nijika.yaml",
        "ip: 10.99.0.2\nrole: worker\n",
    );
    write(
        dir.path(),
        "services/web/nginx.conf",
        "server { listen 80; }\n",
    );

    let tree = load_tree(dir.path()).unwrap();

    assert_eq!(
        get_path(&tree, "nodes.bocchi.ip").unwrap().as_str(),
        Some("10.99.0.1")
    );
    assert_eq!(
        get_path(&tree, "nodes.bocchi.meta.role").unwrap().as_str(),
        Some("gateway")
    );
    assert_eq!(
        get_path(&tree, "nodes.bocchi.meta.port").unwrap().as_u64(),
        Some(2222)
    );
    assert_eq!(
        get_path(&tree, "nodes.bocchi.hosts").unwrap().as_str(),
        Some("10.99.0.1 bocchi.local\n")
    );
    assert_eq!(
        get_path(&tree, "nodes.nijika.ip").unwrap().as_str(),
        Some("10.99.0.2")
    );
    let web = get_path(&tree, "services.web")
        .unwrap()
        .as_mapping()
        .unwrap();
    assert_eq!(
        web.get("nginx.conf").unwrap().as_str(),
        Some("server { listen 80; }\n")
    );
}

#[test]
fn ignores_hidden_files_and_directories() {
    let dir = tempdir().unwrap();
    write(dir.path(), "starry", "name: test\n");
    write(dir.path(), ".git/config", "[core]\n");
    write(dir.path(), ".env", "SECRET=123\n");

    let tree = load_tree(dir.path()).unwrap();
    assert_eq!(get_path(&tree, "name").unwrap().as_str(), Some("test"));
    assert!(get_path(&tree, ".git").is_none());
    assert!(get_path(&tree, ".env").is_none());
}

#[test]
fn errors_when_root_file_missing() {
    let dir = tempdir().unwrap();
    write(dir.path(), "hosts", "127.0.0.1 localhost\n");

    let err = load_tree(dir.path()).unwrap_err();
    assert!(matches!(err, StarryError::MissingRootFile(_)));
}

#[test]
fn errors_when_multiple_root_files_exist() {
    let dir = tempdir().unwrap();
    write(dir.path(), "starry", "a: 1\n");
    write(dir.path(), "starry.yml", "b: 2\n");

    let err = load_tree(dir.path()).unwrap_err();
    assert!(matches!(err, StarryError::Conflict { .. }));
}

#[test]
fn errors_when_root_file_is_not_mapping() {
    let dir = tempdir().unwrap();
    write(dir.path(), "starry", "- item1\n- item2\n");

    let err = load_tree(dir.path()).unwrap_err();
    assert!(matches!(err, StarryError::RootMustBeMapping(_)));
}

#[test]
fn errors_on_file_and_dir_conflict() {
    let dir = tempdir().unwrap();
    write(dir.path(), "starry", "hosts: inline\n");
    write(dir.path(), "hosts", "127.0.0.1 localhost\n");

    let err = load_tree(dir.path()).unwrap_err();
    assert!(matches!(err, StarryError::Conflict { .. }));
}

#[test]
fn supports_empty_starry_file() {
    let dir = tempdir().unwrap();
    write(dir.path(), "starry", "");
    write(dir.path(), "hosts", "127.0.0.1 localhost\n");

    let tree = load_tree(dir.path()).unwrap();
    assert_eq!(
        get_path(&tree, "hosts").unwrap().as_str(),
        Some("127.0.0.1 localhost\n")
    );
}
