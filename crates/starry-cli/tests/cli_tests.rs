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
        &["agent", "--help"][..],
        &["help", "config", "export"][..],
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
fn init_creates_starry_and_hosts_files_and_validates() {
    let dir = tempdir().unwrap();
    let target = dir.path().join("new-cluster");
    let p = target.to_str().unwrap();

    let out = bin().args(["init", "--init-dir", p]).output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(target.join("starry").is_file());
    assert!(target.join("hosts.yml").is_file());

    // Повторный запуск без --force не затирает существующий файл.
    fs::write(target.join("starry"), "version: \"1.0\"\ncustom: true\n").unwrap();
    let out = bin().args(["init", "--init-dir", p]).output().unwrap();
    assert!(out.status.success());
    assert!(
        fs::read_to_string(target.join("starry"))
            .unwrap()
            .contains("custom: true")
    );

    // config validate проходит сразу.
    let out = bin()
        .args(["-c", p, "config", "validate"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );

    // С --force файл перезаписывается шаблоном.
    let out = bin()
        .args(["init", "--init-dir", p, "--force"])
        .output()
        .unwrap();
    assert!(out.status.success());
    assert!(
        !fs::read_to_string(target.join("starry"))
            .unwrap()
            .contains("custom: true")
    );

    // Позиционный путь тоже работает: `starry init <dir>`.
    let target2 = dir.path().join("positional-cluster");
    let p2 = target2.to_str().unwrap();
    let out = bin().args(["init", p2]).output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(target2.join("starry").is_file());
    assert!(target2.join("hosts.yml").is_file());
}

#[test]
fn cli_end_to_end_config_hosts_bundle_and_agent_flow() {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join("starry"), "version: \"1.0\"\n").unwrap();
    let p = dir.path().to_str().unwrap();

    // hosts add с явным именем и --non-interactive
    let out = bin()
        .args([
            "-c",
            p,
            "--non-interactive",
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
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stderr).contains("starry version "));

    // hosts add с автогенерацией имени и --non-interactive (проверяем и алиас --notinteractive)
    let out = bin()
        .args([
            "-c",
            p,
            "--notinteractive",
            "hosts",
            "add",
            "--address",
            "198.51.100.11",
            "--login",
            "admin",
            "--password",
            "pass2",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains("node-198-51-100-11"));

    // hosts add в --non-interactive без --address должен упасть с понятной ошибкой
    let out = bin()
        .args(["-c", p, "--non-interactive", "hosts", "add"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("--address"));

    // hosts ls --no-stats
    let out = bin()
        .args(["-c", p, "hosts", "ls", "--no-stats"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("bocchi: root@198.51.100.10:2222 (auth: password)"));
    assert!(stdout.contains("node-198-51-100-11: admin@198.51.100.11:22 (auth: password)"));
    assert!(!stdout.contains("secret"));

    // config set / get / validate
    let out = bin()
        .args(["-c", p, "config", "set", "cluster.name", "kessoku"])
        .output()
        .unwrap();
    assert!(out.status.success());

    let out = bin()
        .args(["-c", p, "config", "get", "cluster.name"])
        .output()
        .unwrap();
    assert!(out.status.success());
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "kessoku");

    let out = bin()
        .args(["-c", p, "config", "validate"])
        .output()
        .unwrap();
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("хостов: 2"));

    // config export / import в новую папку
    let out = bin().args(["-c", p, "config", "export"]).output().unwrap();
    assert!(out.status.success());
    let bundle = String::from_utf8_lossy(&out.stdout).trim().to_string();
    assert!(!bundle.is_empty());

    let dir2 = tempdir().unwrap();
    let p2 = dir2.path().to_str().unwrap();
    let out = bin()
        .args(["-c", p2, "config", "import", &bundle])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );

    let out = bin()
        .args(["-c", p2, "config", "validate"])
        .output()
        .unwrap();
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("хостов: 2"));

    // agent status --format json
    let out = bin()
        .args(["agent", "status", "--format", "json"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(json.get("hostname").is_some());
    assert!(json.get("interfaces").is_some());

    // hosts rm
    let out = bin()
        .args(["-c", p, "hosts", "rm", "bocchi"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let out = bin()
        .args(["-c", p, "hosts", "rm", "node-198-51-100-11"])
        .output()
        .unwrap();
    assert!(out.status.success());

    let out = bin()
        .args(["-c", p, "hosts", "--no-stats"])
        .output()
        .unwrap();
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("Хосты не заданы."));
}
