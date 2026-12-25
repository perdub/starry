use std::fs;
use std::io::Write;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use flate2::Compression;
use flate2::write::GzEncoder;
use starry_core::{StarryError, export_bundle, import_bundle};
use tempfile::tempdir;

#[test]
fn export_and_import_roundtrip_skips_hidden_files() {
    let src = tempdir().unwrap();
    fs::write(src.path().join("starry"), "version: \"1.0\"\n").unwrap();
    fs::create_dir_all(src.path().join("hosts/ryo/ssh")).unwrap();
    fs::write(src.path().join("hosts/ryo/ssh/key"), "secret-key\n").unwrap();
    fs::write(src.path().join(".env"), "IGNORED=1\n").unwrap();
    fs::create_dir_all(src.path().join(".git")).unwrap();
    fs::write(src.path().join(".git/config"), "[core]\n").unwrap();

    let encoded = export_bundle(src.path()).unwrap();
    assert!(!encoded.is_empty());

    let dst = tempdir().unwrap();
    let count = import_bundle(dst.path(), &encoded, false).unwrap();
    assert_eq!(count, 2);
    assert_eq!(
        fs::read_to_string(dst.path().join("starry")).unwrap(),
        "version: \"1.0\"\n"
    );
    assert_eq!(
        fs::read_to_string(dst.path().join("hosts/ryo/ssh/key")).unwrap(),
        "secret-key\n"
    );
    assert!(!dst.path().join(".env").exists());
    assert!(!dst.path().join(".git").exists());

    // Без overwrite повторный импорт должен вернуть Conflict.
    assert!(matches!(
        import_bundle(dst.path(), &encoded, false).unwrap_err(),
        StarryError::Conflict { .. }
    ));

    // С overwrite проходит успешно.
    assert_eq!(import_bundle(dst.path(), &encoded, true).unwrap(), 2);
}

#[test]
fn import_rejects_path_traversal() {
    let payload = r#"{"version":1,"files":[{"path":"../escape.txt","content":"boom"}]}"#;
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(payload.as_bytes()).unwrap();
    let encoded = STANDARD.encode(encoder.finish().unwrap());

    let dst = tempdir().unwrap();
    let err = import_bundle(dst.path(), &encoded, true).unwrap_err();
    assert!(matches!(err, StarryError::Bundle(_)));
}
