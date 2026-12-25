use std::fs;
use std::process::Command;

use tempfile::tempdir;

fn bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_starry"))
}

#[test]
fn help_works_for_root_and_groups() {
    for args in [
        &["--help"][..],
        &["config", "--help"][..],
        &["hosts", "--help"][..],
        &["help", "config", "set"][..],
        &["help", "hosts", "add"][..],
    ] {
        let out = bin().args(args).output().unwrap();
        assert!(out.status.success(), "failed for args {args:?}");
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(
            stdout.contains("Usage:") || stdout.contains("Примеры:"),
            "unexpected help output for {args:?}: {stdout}"
        );
    }
}

#[test]
fn cli_end_to_end_config_and_hosts_flow() {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join("starry"), "version: \"1.0\"\n").unwrap();
    let p = dir.path().to_str().unwrap();

    // hosts add с явным именем
    let out = bin()
        .args([
            "hosts",
            "add",
            "bocchi",
            "--address",
            "198.51.100.10",
            "--login",
            "root",
            "--port",
            "2222",
            "--password",
            "secret",
            "-c",
            p,
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stderr).contains("starry version "));

    // hosts add с автогенерацией имени
    let out = bin()
        .args([
            "hosts",
            "add",
            "--address",
            "198.51.100.11",
            "--login",
            "admin",
            "--password",
            "pass2",
            "-c",
            p,
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains("node-198-51-100-11"));

    // hosts ls --no-stats
    let out = bin()
        .args(["hosts", "ls", p, "--no-stats"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("bocchi: root@198.51.100.10:2222 (auth: password)"));
    assert!(stdout.contains("node-198-51-100-11: admin@198.51.100.11:22 (auth: password)"));
    assert!(!stdout.contains("secret"));

    // config set / get / validate
    let out = bin()
        .args(["config", "set", "cluster.name", "kessoku", p])
        .output()
        .unwrap();
    assert!(out.status.success());

    let out = bin()
        .args(["config", "get", "cluster.name", p])
        .output()
        .unwrap();
    assert!(out.status.success());
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "kessoku");

    let out = bin().args(["config", "validate", p]).output().unwrap();
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("хостов: 2"));

    // hosts rm
    let out = bin().args(["hosts", "rm", "bocchi", p]).output().unwrap();
    assert!(out.status.success());
    let out = bin()
        .args(["hosts", "rm", "node-198-51-100-11", p])
        .output()
        .unwrap();
    assert!(out.status.success());

    let out = bin().args(["hosts", p, "--no-stats"]).output().unwrap();
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("Хосты не заданы."));
}
