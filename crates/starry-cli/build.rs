use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap_or_else(|_| ".".into()));
    let repo_root = manifest_dir
        .parent()
        .and_then(Path::parent)
        .unwrap_or(&manifest_dir);

    let git_dir = repo_root.join(".git");
    if git_dir.exists() {
        println!("cargo:rerun-if-changed={}", git_dir.join("HEAD").display());
        if let Ok(head) = fs::read_to_string(git_dir.join("HEAD"))
            && let Some(ref_path) = head.trim().strip_prefix("ref: ")
        {
            println!(
                "cargo:rerun-if-changed={}",
                git_dir.join(ref_path).display()
            );
        }
    }
    println!("cargo:rerun-if-env-changed=STARRY_GIT_COMMIT");
    println!("cargo:rerun-if-env-changed=STARRY_GIT_BRANCH");
    println!("cargo:rerun-if-env-changed=STARRY_VERSION");
    println!("cargo:rerun-if-env-changed=STARRY_EMBEDDED_AGENT_PATH");

    let commit = env::var("STARRY_GIT_COMMIT")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| run_git(repo_root, &["rev-parse", "--short", "HEAD"]))
        .unwrap_or_else(|| "unknown".to_string());

    let branch = env::var("STARRY_GIT_BRANCH")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| run_git(repo_root, &["rev-parse", "--abbrev-ref", "HEAD"]))
        .unwrap_or_else(|| "unknown".to_string());

    let dirty = run_git(repo_root, &["status", "--porcelain"])
        .map(|out| !out.is_empty())
        .unwrap_or(false);

    let commit_display = if dirty {
        format!("{commit}-dirty")
    } else {
        commit
    };

    let target = env::var("TARGET").unwrap_or_else(|_| "unknown".to_string());

    // Версия считается прямо при сборке: major.minor из Cargo.toml + количество коммитов в git.
    let base_version = env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.1.0".to_string());
    let version = env::var("STARRY_VERSION")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            let count = run_git(repo_root, &["rev-list", "--count", "HEAD"])?;
            let mut parts = base_version.split('.');
            let major = parts.next().unwrap_or("0");
            let minor = parts.next().unwrap_or("1");
            Some(format!("{major}.{minor}.{count}"))
        })
        .unwrap_or(base_version);

    println!("cargo:rustc-env=STARRY_BUILD_VERSION={version}");
    println!("cargo:rustc-env=STARRY_GIT_COMMIT={commit_display}");
    println!("cargo:rustc-env=STARRY_GIT_BRANCH={branch}");
    println!("cargo:rustc-env=STARRY_TARGET={target}");

    embed_agent_binary();
}

fn embed_agent_binary() {
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR must be set"));
    let dst = out_dir.join("starry-agent.bin");

    if let Ok(src_raw) = env::var("STARRY_EMBEDDED_AGENT_PATH")
        && !src_raw.trim().is_empty()
    {
        let src = PathBuf::from(src_raw);
        println!("cargo:rerun-if-changed={}", src.display());
        if !src.is_file() {
            panic!(
                "STARRY_EMBEDDED_AGENT_PATH points to missing file: {}",
                src.display()
            );
        }
        fs::copy(&src, &dst).expect("failed to copy embedded starry-agent binary");
        println!("cargo:rustc-env=STARRY_AGENT_EMBEDDED=1");
        return;
    }

    // При обычной разработке/тестах без STARRY_EMBEDDED_AGENT_PATH кладём пустой placeholder.
    fs::write(&dst, []).expect("failed to write empty starry-agent placeholder");
    println!("cargo:rustc-env=STARRY_AGENT_EMBEDDED=0");
}

fn run_git(repo_root: &Path, args: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .current_dir(repo_root)
        .args(args)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8(output.stdout).ok()?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}
