use std::fs;
use std::process::Command;

use tempfile::tempdir;

fn bin() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_starry"));
    command.env(
        "STARRY_MASTER_KEY",
        "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=",
    );
    command
}

#[test]
fn hosts_add_requires_master_key_before_writing_credentials() {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join("starry"), "{}\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_starry"))
        .env_remove("STARRY_MASTER_KEY")
        .args([
            "-c",
            dir.path().to_str().unwrap(),
            "--non-interactive",
            "hosts",
            "add",
            "example",
            "--address",
            "192.0.2.1",
            "--login",
            "root",
            "--password",
            "sentinel-password",
        ])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(
        !fs::read_to_string(dir.path().join("starry"))
            .unwrap()
            .contains("sentinel-password")
    );
    assert!(!String::from_utf8_lossy(&output.stderr).contains("sentinel-password"));
}

#[test]
fn help_works_for_root_and_groups() {
    for args in [
        &["--help"][..],
        &["config", "--help"][..],
        &["hosts", "--help"][..],
        &["agent", "--help"][..],
        &["secret", "--help"][..],
        &["mesh", "--help"][..],
        &["help", "config", "export"][..],
        &["help", "hosts", "add"][..],
    ] {
        let out = bin().args(args).output().unwrap();
        assert!(out.status.success(), "failed for args {args:?}");
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(
            stdout.contains("Usage:") || stdout.contains("Examples:"),
            "unexpected help output for {args:?}: {stdout}"
        );
    }
}

#[test]
fn init_help_does_not_create_help_directory() {
    let dir = tempdir().unwrap();
    let out = bin()
        .current_dir(dir.path())
        .args(["init", "help"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("Usage:"), "expected help output: {stdout}");
    assert!(!dir.path().join("help").exists());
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

    // Re-running without --force must not overwrite existing files.
    fs::write(target.join("starry"), "version: \"1.0\"\ncustom: true\n").unwrap();
    let out = bin().args(["init", "--init-dir", p]).output().unwrap();
    assert!(out.status.success());
    assert!(
        fs::read_to_string(target.join("starry"))
            .unwrap()
            .contains("custom: true")
    );

    // config validate succeeds right away.
    let out = bin()
        .args(["-c", p, "config", "validate"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );

    // --force overwrites with default template.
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

    // Positional path works too: `starry init <dir>`.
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

    // hosts add with explicit name and --non-interactive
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
    let stored = fs::read_to_string(dir.path().join("starry")).unwrap();
    assert!(!stored.contains("secret"));
    assert!(stored.contains("ENC[AES256_GCM:v1:"));

    // hosts add with auto-generated name (also check --notinteractive alias)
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

    // hosts add in --non-interactive without --address fails clearly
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
    assert!(String::from_utf8_lossy(&out.stdout).contains("hosts: 2"));

    // config export / import into a new directory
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
    assert!(String::from_utf8_lossy(&out.stdout).contains("hosts: 2"));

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
    assert!(String::from_utf8_lossy(&out.stdout).contains("No hosts configured."));
}
