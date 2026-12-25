use std::env;
use std::path::Path;
use std::process::Command;

fn main() {
    // Пересобираем, если изменился HEAD или ссылка текущей ветки.
    let git_dir = Path::new(".git");
    if git_dir.exists() {
        println!("cargo:rerun-if-changed=.git/HEAD");
        if let Ok(head) = std::fs::read_to_string(git_dir.join("HEAD"))
            && let Some(ref_path) = head.trim().strip_prefix("ref: ")
        {
            println!("cargo:rerun-if-changed=.git/{ref_path}");
        }
    }
    println!("cargo:rerun-if-env-changed=STARRY_GIT_COMMIT");
    println!("cargo:rerun-if-env-changed=STARRY_GIT_BRANCH");
    println!("cargo:rerun-if-env-changed=STARRY_VERSION");

    let commit = env::var("STARRY_GIT_COMMIT")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| run_git(&["rev-parse", "--short", "HEAD"]))
        .unwrap_or_else(|| "unknown".to_string());

    let branch = env::var("STARRY_GIT_BRANCH")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| run_git(&["rev-parse", "--abbrev-ref", "HEAD"]))
        .unwrap_or_else(|| "unknown".to_string());

    let dirty = run_git(&["status", "--porcelain"])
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
            let count = run_git(&["rev-list", "--count", "HEAD"])?;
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
}

fn run_git(args: &[&str]) -> Option<String> {
    let output = Command::new("git").args(args).output().ok()?;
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
