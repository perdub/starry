use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::config::HostConfig;
use crate::error::StarryError;

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

const PROBE_SCRIPT: &str = "\
echo CPU=$(nproc 2>/dev/null || getconf _NPROCESSORS_ONLN 2>/dev/null || echo ?); \
awk '/MemTotal:/ {t=int($2/1024)} /MemAvailable:/ {a=int($2/1024)} END {if (t>0) print \"MEM=\" (t-a) \"/\" t \"MiB\"; else print \"MEM=?\"}' /proc/meminfo 2>/dev/null || echo MEM=?; \
df -hP / 2>/dev/null | awk 'NR==2 {print \"DISK=\" $4 \"/\" $2}' || echo DISK=?";

/// Короткая сводка ресурсов удалённого хоста.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostStats {
    pub cpus: String,
    pub mem: String,
    pub disk_free: String,
    pub disk_total: String,
}

impl std::fmt::Display for HostStats {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "cpu={} mem={} disk={}/{} free",
            self.cpus, self.mem, self.disk_free, self.disk_total
        )
    }
}

/// Парсит вывод `PROBE_SCRIPT` в структуру [`HostStats`].
pub fn parse_host_stats(output: &str) -> HostStats {
    let mut cpus = "?".to_string();
    let mut mem = "?".to_string();
    let mut disk_free = "?".to_string();
    let mut disk_total = "?".to_string();

    for line in output.lines() {
        let line = line.trim();
        if let Some(val) = line.strip_prefix("CPU=") {
            cpus = val.to_string();
        } else if let Some(val) = line.strip_prefix("MEM=") {
            mem = val.to_string();
        } else if let Some(val) = line.strip_prefix("DISK=") {
            if let Some((free, total)) = val.split_once('/') {
                disk_free = free.to_string();
                disk_total = total.to_string();
            } else {
                disk_free = val.to_string();
            }
        }
    }

    HostStats {
        cpus,
        mem,
        disk_free,
        disk_total,
    }
}

/// Генерирует безопасное уникальное имя хоста из его адреса.
pub fn generate_host_name(address: &str, existing: &BTreeMap<String, HostConfig>) -> String {
    let sanitized: String = address
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let base = sanitized.trim_matches('-');
    let base = if base.is_empty() {
        "node".to_string()
    } else {
        format!("node-{base}")
    };

    if !existing.contains_key(&base) {
        return base;
    }

    let mut idx = 2usize;
    loop {
        let candidate = format!("{base}-{idx}");
        if !existing.contains_key(&candidate) {
            return candidate;
        }
        idx += 1;
    }
}

/// Опрашивает ресурсы хоста (CPU, RAM, свободное место на `/`) по SSH.
pub fn probe_host(host: &HostConfig) -> Result<HostStats, StarryError> {
    let output = run_ssh(host, PROBE_SCRIPT)?;
    Ok(parse_host_stats(&output))
}

/// Генерирует пару ключей Ed25519 через `ssh-keygen`.
///
/// Возвращает `(private_key_pem, public_key_openssh)`.
pub fn generate_ed25519_keypair(comment: &str) -> Result<(String, String), StarryError> {
    let tmp = TempDirGuard::new("starry-keygen")?;
    let priv_path = tmp.path().join("id_ed25519");
    let pub_path = tmp.path().join("id_ed25519.pub");

    let status = Command::new("ssh-keygen")
        .args([
            "-q",
            "-t",
            "ed25519",
            "-N",
            "",
            "-C",
            comment,
            "-f",
            priv_path.to_str().unwrap_or_default(),
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| StarryError::Ssh(format!("не удалось запустить `ssh-keygen`: {e}")))?;

    if !status.status.success() {
        let err = String::from_utf8_lossy(&status.stderr);
        return Err(StarryError::Ssh(format!(
            "ssh-keygen завершился с ошибкой: {}",
            err.trim()
        )));
    }

    let priv_key = fs::read_to_string(&priv_path).map_err(|source| StarryError::Io {
        path: priv_path,
        source,
    })?;
    let pub_key = fs::read_to_string(&pub_path).map_err(|source| StarryError::Io {
        path: pub_path,
        source,
    })?;

    Ok((priv_key, pub_key.trim().to_string()))
}

/// Проверяет, что имя Linux-пользователя безопасно для подстановки в shell-команды.
pub fn validate_unix_username(user: &str) -> Result<(), StarryError> {
    let mut chars = user.chars();
    let Some(first) = chars.next() else {
        return Err(StarryError::Validation(
            "имя пользователя не может быть пустым".to_string(),
        ));
    };
    let valid_first = first.is_ascii_lowercase() || first == '_';
    let valid_rest =
        chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-');
    if !valid_first || !valid_rest {
        return Err(StarryError::Validation(format!(
            "некорректное имя пользователя `{user}` (ожидается [a-z_][a-z0-9_-]*)"
        )));
    }
    Ok(())
}

/// Опрашивает запущенный/установленный `starry-agent` на удалённом хосте по SSH (JSON over stdout).
pub fn probe_host_agent(host: &HostConfig) -> Result<crate::agent::AgentStatus, StarryError> {
    let output = run_ssh(
        host,
        "if command -v starry-agent >/dev/null 2>&1; then \
           starry-agent status --format json; \
         elif [ -x /usr/local/bin/starry-agent ]; then \
           /usr/local/bin/starry-agent status --format json; \
         else \
           exit 127; \
         fi",
    )?;
    serde_json::from_str(&output)
        .map_err(|e| StarryError::Ssh(format!("некорректный JSON от starry-agent: {e}")))
}

/// Выбирает, какой пароль вернуть скрипту `SSH_ASKPASS` по тексту приглашения.
pub fn select_askpass_response<'a>(
    prompt: &str,
    current_password: &'a str,
    new_password: Option<&'a str>,
) -> &'a str {
    let lower = prompt.to_ascii_lowercase();
    let asks_new = lower.contains("new") || lower.contains("retype") || lower.contains("confirm");
    if asks_new && let Some(new_pw) = new_password {
        return new_pw;
    }
    current_password
}

/// Проверяет, требует ли SSH-сервер обязательную смену пароля при первом входе.
pub fn is_password_change_required(output: &str) -> bool {
    let lower = output.to_ascii_lowercase();
    lower.contains("password has expired")
        || lower.contains("required to change your password")
        || lower.contains("change your password immediately")
        || lower.contains("password change required")
}

/// Создаёт пользователя на удалённом сервере, выдаёт passwordless sudo и добавляет публичный ключ.
pub fn bootstrap_user(
    admin_host: &HostConfig,
    target_user: &str,
    public_key: &str,
) -> Result<(), StarryError> {
    bootstrap_user_with_password_change(admin_host, target_user, public_key, None)
}

/// То же, что [`bootstrap_user`], но поддерживает обязательную смену пароля при первом входе по SSH.
pub fn bootstrap_user_with_password_change(
    admin_host: &HostConfig,
    target_user: &str,
    public_key: &str,
    new_password: Option<&str>,
) -> Result<(), StarryError> {
    validate_unix_username(target_user)?;
    let pub_key_escaped = public_key.trim().replace('\'', "'\\''");
    let sudo = if admin_host.ssh.login == "root" {
        ""
    } else {
        "sudo -n "
    };

    let script = format!(
        "set -eu; \
         if ! id -u '{target_user}' >/dev/null 2>&1; then \
           {sudo}useradd -m -s /bin/bash '{target_user}' 2>/dev/null || {sudo}adduser -D -s /bin/sh '{target_user}'; \
         fi; \
         if command -v sudo >/dev/null 2>&1 || [ -d /etc/sudoers.d ]; then \
           {sudo}mkdir -p /etc/sudoers.d; \
           printf '%s ALL=(ALL) NOPASSWD:ALL\\n' '{target_user}' | {sudo}tee '/etc/sudoers.d/{target_user}' >/dev/null; \
           {sudo}chmod 440 '/etc/sudoers.d/{target_user}'; \
         fi; \
         home_dir=$(eval echo ~'{target_user}'); \
         {sudo}mkdir -p \"$home_dir/.ssh\"; \
         {sudo}chmod 700 \"$home_dir/.ssh\"; \
         {sudo}touch \"$home_dir/.ssh/authorized_keys\"; \
         if ! {sudo}grep -qxF '{pub_key_escaped}' \"$home_dir/.ssh/authorized_keys\"; then \
           printf '%s\\n' '{pub_key_escaped}' | {sudo}tee -a \"$home_dir/.ssh/authorized_keys\" >/dev/null; \
         fi; \
         {sudo}chmod 600 \"$home_dir/.ssh/authorized_keys\"; \
         {sudo}chown -R '{target_user}:{target_user}' \"$home_dir/.ssh\""
    );

    run_ssh_with_password_change(admin_host, &script, new_password)?;
    Ok(())
}

/// Выполняет команду на удалённом хосте через системный `ssh`.
pub fn run_ssh(host: &HostConfig, remote_cmd: &str) -> Result<String, StarryError> {
    run_ssh_with_password_change(host, remote_cmd, None)
}

/// Выполняет команду на удалённом хосте, поддерживая обязательную смену пароля при первом входе.
pub fn run_ssh_with_password_change(
    host: &HostConfig,
    remote_cmd: &str,
    new_password: Option<&str>,
) -> Result<String, StarryError> {
    let tmp = TempDirGuard::new("starry-ssh")?;
    let mut cmd = Command::new("ssh");
    cmd.args([
        "-o",
        "StrictHostKeyChecking=accept-new",
        "-o",
        "ConnectTimeout=5",
        "-o",
        "NumberOfPasswordPrompts=4",
        "-p",
        &host.ssh.port.to_string(),
    ]);

    if let Some(key) = &host.ssh.key {
        let key_path = tmp.path().join("id_key");
        fs::write(&key_path, key).map_err(|source| StarryError::Io {
            path: key_path.clone(),
            source,
        })?;
        set_mode(&key_path, 0o600)?;
        cmd.args([
            "-o",
            "BatchMode=yes",
            "-i",
            key_path.to_str().unwrap_or_default(),
        ]);
    } else if let Some(password) = &host.ssh.password {
        let askpass_path = write_askpass_script(tmp.path())?;
        cmd.args(["-o", "PubkeyAuthentication=no"]);
        cmd.env("SSH_ASKPASS", &askpass_path);
        cmd.env("SSH_ASKPASS_REQUIRE", "force");
        cmd.env("DISPLAY", ":0");
        cmd.env("STARRY_SSH_PASSWORD", password);
        if let Some(new_pw) = new_password {
            cmd.env("STARRY_SSH_NEW_PASSWORD", new_pw);
        }
        cmd.stdin(Stdio::null());
    } else {
        return Err(StarryError::Validation(
            "у хоста не указан ни `ssh.password`, ни `ssh.key`".to_string(),
        ));
    }

    let target = format!("{}@{}", host.ssh.login, host.address);
    cmd.arg(&target).arg(remote_cmd);

    let output = cmd
        .output()
        .map_err(|e| StarryError::Ssh(format!("не удалось запустить `ssh` для {target}: {e}")))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let msg = stderr.trim();
        if new_password.is_none() && is_password_change_required(msg) {
            return Err(StarryError::Ssh(format!(
                "{target}: сервер требует сменить пароль при первом входе — укажите `--new-password <новый_пароль>`"
            )));
        }
        return Err(StarryError::Ssh(if msg.is_empty() {
            format!(
                "команда ssh к {target} завершилась с кодом {}",
                output.status
            )
        } else {
            format!("{target}: {msg}")
        }));
    }

    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Атомарно загружает произвольные байты в `remote_path` по SSH через `stdin` (без `scp`).
pub fn upload_bytes(
    host: &HostConfig,
    remote_path: &str,
    data: &[u8],
    mode: &str,
) -> Result<(), StarryError> {
    use std::io::Write;

    let tmp = TempDirGuard::new("starry-upload")?;
    let mut cmd = Command::new("ssh");
    cmd.args([
        "-o",
        "StrictHostKeyChecking=accept-new",
        "-o",
        "ConnectTimeout=5",
        "-o",
        "NumberOfPasswordPrompts=1",
        "-p",
        &host.ssh.port.to_string(),
    ]);

    if let Some(key) = &host.ssh.key {
        let key_path = tmp.path().join("id_key");
        fs::write(&key_path, key).map_err(|source| StarryError::Io {
            path: key_path.clone(),
            source,
        })?;
        set_mode(&key_path, 0o600)?;
        cmd.args([
            "-o",
            "BatchMode=yes",
            "-i",
            key_path.to_str().unwrap_or_default(),
        ]);
    } else if let Some(password) = &host.ssh.password {
        let askpass_path = write_askpass_script(tmp.path())?;
        cmd.args(["-o", "PubkeyAuthentication=no"]);
        cmd.env("SSH_ASKPASS", &askpass_path);
        cmd.env("SSH_ASKPASS_REQUIRE", "force");
        cmd.env("DISPLAY", ":0");
        cmd.env("STARRY_SSH_PASSWORD", password);
    } else {
        return Err(StarryError::Validation(
            "у хоста не указан ни `ssh.password`, ни `ssh.key`".to_string(),
        ));
    }

    let sudo = if host.ssh.login == "root" {
        ""
    } else {
        "sudo -n "
    };
    let escaped_path = remote_path.replace('\'', "'\\''");
    let remote_cmd = format!(
        "set -eu; tmp=$(mktemp); trap 'rm -f \"$tmp\"' EXIT; cat > \"$tmp\"; {sudo}chmod {mode} \"$tmp\"; {sudo}mv \"$tmp\" '{escaped_path}'"
    );

    let target = format!("{}@{}", host.ssh.login, host.address);
    cmd.arg(&target)
        .arg(&remote_cmd)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());

    let mut child = cmd
        .spawn()
        .map_err(|e| StarryError::Ssh(format!("не удалось запустить `ssh` для {target}: {e}")))?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(data)
            .map_err(|e| StarryError::Ssh(format!("ошибка передачи данных на {target}: {e}")))?;
    }

    let output = child
        .wait_with_output()
        .map_err(|e| StarryError::Ssh(format!("ошибка ожидания `ssh` для {target}: {e}")))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let msg = stderr.trim();
        return Err(StarryError::Ssh(if msg.is_empty() {
            format!("загрузка на {target} завершилась с кодом {}", output.status)
        } else {
            format!("{target}: {msg}")
        }));
    }

    Ok(())
}

#[cfg(unix)]
fn write_askpass_script(dir: &Path) -> Result<PathBuf, StarryError> {
    let path = dir.join("askpass.sh");
    let script = "\
#!/bin/sh
prompt=$(printf '%s' \"${1:-}\" | tr '[:upper:]' '[:lower:]')
case \"$prompt\" in
  *new*|*retype*|*confirm*)
    if [ -n \"${STARRY_SSH_NEW_PASSWORD:-}\" ]; then
      printf '%s\\n' \"$STARRY_SSH_NEW_PASSWORD\"
      exit 0
    fi
    ;;
esac
printf '%s\\n' \"$STARRY_SSH_PASSWORD\"
";
    fs::write(&path, script).map_err(|source| StarryError::Io {
        path: path.clone(),
        source,
    })?;
    set_mode(&path, 0o700)?;
    Ok(path)
}

#[cfg(not(unix))]
fn write_askpass_script(dir: &Path) -> Result<PathBuf, StarryError> {
    let path = dir.join("askpass.cmd");
    let script = "\
@echo off
setlocal enabledelayedexpansion
set \"PROMPT=%~1\"
if defined STARRY_SSH_NEW_PASSWORD (
  echo(!PROMPT!| findstr /I \"new retype confirm\" >nul
  if !errorlevel! equ 0 (
    echo %STARRY_SSH_NEW_PASSWORD%
    exit /b 0
  )
)
echo %STARRY_SSH_PASSWORD%
";
    fs::write(&path, script).map_err(|source| StarryError::Io {
        path: path.clone(),
        source,
    })?;
    Ok(path)
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) -> Result<(), StarryError> {
    use std::os::unix::fs::PermissionsExt;
    let perms = fs::Permissions::from_mode(mode);
    fs::set_permissions(path, perms).map_err(|source| StarryError::Io {
        path: path.to_path_buf(),
        source,
    })
}

#[cfg(not(unix))]
fn set_mode(_path: &Path, _mode: u32) -> Result<(), StarryError> {
    Ok(())
}

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn new(prefix: &str) -> Result<Self, StarryError> {
        let id = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("{prefix}-{}-{id}", std::process::id()));
        fs::create_dir_all(&path).map_err(|source| StarryError::Io {
            path: path.clone(),
            source,
        })?;
        set_mode(&path, 0o700)?;
        Ok(Self { path })
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}
