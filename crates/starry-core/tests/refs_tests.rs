use std::fs;

use starry_core::{StarryError, get_path, load_tree, load_tree_raw, resolve_refs};
use tempfile::tempdir;

#[test]
fn resolves_scalar_and_subtree_references_from_folder() {
    let dir = tempdir().unwrap();
    fs::write(
        dir.path().join("starry"),
        r#"
defaults:
  ssh:
    login: starry
    port: 2222
    password: secret
enc:
  bocchi_wg: "ENC[AES256_GCM:v1:nonce:ct]"
hosts:
  bocchi:
    address: 198.51.100.10
    ssh: "!defaults.ssh"
    wg:
      private_key: "!enc.bocchi_wg"
literal: "!!not-a-ref"
"#,
    )
    .unwrap();

    // В raw-дереве ссылка сохраняется как есть.
    let raw = load_tree_raw(dir.path()).unwrap();
    assert_eq!(
        get_path(&raw, "hosts.bocchi.wg.private_key")
            .unwrap()
            .as_str(),
        Some("!enc.bocchi_wg")
    );

    // В обычном load_tree раскрываются и скаляры, и целые поддеревья.
    let tree = load_tree(dir.path()).unwrap();
    assert_eq!(
        get_path(&tree, "hosts.bocchi.wg.private_key")
            .unwrap()
            .as_str(),
        Some("ENC[AES256_GCM:v1:nonce:ct]")
    );
    assert_eq!(
        get_path(&tree, "hosts.bocchi.ssh.login").unwrap().as_str(),
        Some("starry")
    );
    assert_eq!(
        get_path(&tree, "hosts.bocchi.ssh.port").unwrap().as_u64(),
        Some(2222)
    );
    assert_eq!(
        get_path(&tree, "literal").unwrap().as_str(),
        Some("!not-a-ref")
    );
}

#[test]
fn detects_cyclic_and_missing_references() {
    let cyclic: serde_yaml_ng::Value = serde_yaml_ng::from_str("a: \"!b\"\nb: \"!a\"\n").unwrap();
    assert!(matches!(
        resolve_refs(&cyclic).unwrap_err(),
        StarryError::Validation(_)
    ));

    let missing: serde_yaml_ng::Value = serde_yaml_ng::from_str("a: \"!nope.here\"\n").unwrap();
    assert!(matches!(
        resolve_refs(&missing).unwrap_err(),
        StarryError::Validation(_)
    ));
}
