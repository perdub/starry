use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_yaml_ng::Value;

use crate::error::StarryError;
use crate::tree::{remove_value, set_value};

const DEFAULT_SSH_PORT: u16 = 22;

fn default_ssh_port() -> u16 {
    DEFAULT_SSH_PORT
}

/// Типизированная конфигурация Starry поверх загруженного YAML-дерева.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct StarryConfig {
    #[serde(default)]
    pub hosts: BTreeMap<String, HostConfig>,
    #[serde(default)]
    pub enc: BTreeMap<String, String>,
}

/// Описание одного хоста.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HostConfig {
    /// IP-адрес или доменное имя хоста.
    pub address: String,
    /// Настройки SSH-подключения.
    pub ssh: SshConfig,
    /// Параметры WireGuard-меша (`starry0`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wg: Option<crate::mesh::WgNodeConfig>,
}

/// Параметры SSH-подключения к хосту.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SshConfig {
    /// Имя пользователя SSH.
    pub login: String,
    /// Порт SSH (по умолчанию 22).
    #[serde(default = "default_ssh_port")]
    pub port: u16,
    /// Пароль для входа (взаимоисключающе с `key`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
    /// Приватный ключ (содержимое или путь к файлу; взаимоисключающе с `password`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

impl SshConfig {
    /// Возвращает человекочитаемое описание метода аутентификации (без раскрытия секрета).
    pub fn auth_kind(&self) -> &'static str {
        match (&self.password, &self.key) {
            (Some(_), None) => "password",
            (None, Some(_)) => "key",
            (Some(_), Some(_)) => "password+key (конфликт)",
            (None, None) => "none",
        }
    }
}

impl HostConfig {
    /// Проверяет корректность одного хоста.
    pub fn validate(&self, name: &str) -> Result<(), StarryError> {
        if name.trim().is_empty() {
            return Err(StarryError::Validation(
                "имя хоста не может быть пустым".to_string(),
            ));
        }
        if name.contains('.') {
            return Err(StarryError::Validation(format!(
                "имя хоста `{name}` не должно содержать точку"
            )));
        }
        if self.address.trim().is_empty() {
            return Err(StarryError::Validation(format!(
                "хост `{name}`: поле `address` не может быть пустым"
            )));
        }
        if self.ssh.login.trim().is_empty() {
            return Err(StarryError::Validation(format!(
                "хост `{name}`: поле `ssh.login` не может быть пустым"
            )));
        }
        if self.ssh.port == 0 {
            return Err(StarryError::Validation(format!(
                "хост `{name}`: поле `ssh.port` должно быть в диапазоне 1..=65535"
            )));
        }

        let has_password = self.ssh.password.as_deref().is_some();
        let has_key = self.ssh.key.as_deref().is_some();

        match (has_password, has_key) {
            (false, false) => Err(StarryError::Validation(format!(
                "хост `{name}`: нужно указать либо `ssh.password`, либо `ssh.key`"
            ))),
            (true, true) => Err(StarryError::Validation(format!(
                "хост `{name}`: укажите либо `ssh.password`, либо `ssh.key`, но не оба сразу"
            ))),
            (true, false) => {
                if self
                    .ssh
                    .password
                    .as_deref()
                    .is_some_and(|p| p.trim().is_empty())
                {
                    return Err(StarryError::Validation(format!(
                        "хост `{name}`: поле `ssh.password` не может быть пустым"
                    )));
                }
                Ok(())
            }
            (false, true) => {
                if self.ssh.key.as_deref().is_some_and(|k| k.trim().is_empty()) {
                    return Err(StarryError::Validation(format!(
                        "хост `{name}`: поле `ssh.key` не может быть пустым"
                    )));
                }
                Ok(())
            }
        }
    }
}

impl StarryConfig {
    /// Парсит и валидирует типизированную конфигурацию из YAML-дерева.
    pub fn from_value(value: &Value) -> Result<Self, StarryError> {
        let config: Self = serde_yaml_ng::from_value(value.clone())
            .map_err(|source| StarryError::Schema { source })?;
        config.validate()?;
        Ok(config)
    }

    /// Проверяет корректность всех хостов и их SSH-настроек.
    pub fn validate(&self) -> Result<(), StarryError> {
        for (name, host) in &self.hosts {
            host.validate(name)?;
        }
        Ok(())
    }
}

/// Валидирует и записывает хост в конфигурацию (`hosts.<name>`).
pub fn set_host(root: impl AsRef<Path>, name: &str, host: &HostConfig) -> Result<(), StarryError> {
    host.validate(name)?;
    let value = serde_yaml_ng::to_value(host).map_err(|source| StarryError::Schema { source })?;
    set_value(root, &format!("hosts.{name}"), value)
}

/// Удаляет хост из конфигурации (`hosts.<name>`).
pub fn remove_host(root: impl AsRef<Path>, name: &str) -> Result<(), StarryError> {
    if name.trim().is_empty() {
        return Err(StarryError::Validation(
            "имя хоста не может быть пустым".to_string(),
        ));
    }
    remove_value(root, &format!("hosts.{name}"))
}
