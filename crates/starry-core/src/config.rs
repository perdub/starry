use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_yaml_ng::{Mapping, Value};

use crate::error::StarryError;
use crate::network::{MeshPort, Network};
use crate::tree::{remove_value, set_value};

const DEFAULT_SSH_PORT: u16 = 22;

fn default_ssh_port() -> u16 {
    DEFAULT_SSH_PORT
}

/// Typed Starry configuration loaded from a YAML tree.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct StarryConfig {
    #[serde(default)]
    pub hosts: BTreeMap<String, HostConfig>,
    #[serde(default)]
    pub enc: BTreeMap<String, String>,
    #[serde(default)]
    pub services: BTreeMap<String, ServiceConfig>,
    #[serde(default)]
    pub volumes: Mapping,
    #[serde(default)]
    pub configs: Mapping,
    #[serde(default)]
    pub network: Network,
    #[serde(default)]
    pub postgres: crate::postgres::Postgres,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ServiceConfig {
    pub image: String,
    #[serde(rename = "x-starry")]
    pub placement: Placement,
    #[serde(flatten)]
    pub options: Mapping,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Placement {
    pub hosts: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mesh_port: Option<MeshPort>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub database: Option<crate::postgres::DatabaseBinding>,
}

/// Configuration for one host.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HostConfig {
    /// Host IP address or DNS name.
    pub address: String,
    /// SSH connection settings.
    pub ssh: SshConfig,
    /// Параметры WireGuard-меша (`starry0`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wg: Option<crate::mesh::WgNodeConfig>,
}

/// SSH settings for a host.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SshConfig {
    /// SSH username.
    pub login: String,
    /// SSH port (defaults to 22).
    #[serde(default = "default_ssh_port")]
    pub port: u16,
    /// Login password, mutually exclusive with `key`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
    /// Private key contents or path, mutually exclusive with `password`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

impl SshConfig {
    /// Describe the authentication method without exposing credentials.
    pub fn auth_kind(&self) -> &'static str {
        match (&self.password, &self.key) {
            (Some(_), None) => "password",
            (None, Some(_)) => "key",
            (Some(_), Some(_)) => "password+key (conflict)",
            (None, None) => "none",
        }
    }
}

impl HostConfig {
    /// Validate a host.
    pub fn validate(&self, name: &str) -> Result<(), StarryError> {
        if name.trim().is_empty() {
            return Err(StarryError::Validation(
                "Host name cannot be empty".to_string(),
            ));
        }
        if name.contains('.') {
            return Err(StarryError::Validation(format!(
                "Host name `{name}` cannot contain a dot"
            )));
        }
        if self.address.trim().is_empty() {
            return Err(StarryError::Validation(format!(
                "Host `{name}`: `address` cannot be empty"
            )));
        }
        if self.ssh.login.trim().is_empty() {
            return Err(StarryError::Validation(format!(
                "Host `{name}`: `ssh.login` cannot be empty"
            )));
        }
        if self.ssh.port == 0 {
            return Err(StarryError::Validation(format!(
                "Host `{name}`: `ssh.port` must be between 1 and 65535"
            )));
        }

        let has_password = self.ssh.password.as_deref().is_some();
        let has_key = self.ssh.key.as_deref().is_some();

        match (has_password, has_key) {
            (false, false) => Err(StarryError::Validation(format!(
                "Host `{name}`: specify `ssh.password` or `ssh.key`"
            ))),
            (true, true) => Err(StarryError::Validation(format!(
                "Host `{name}`: specify only one of `ssh.password` and `ssh.key`"
            ))),
            (true, false) => {
                if self
                    .ssh
                    .password
                    .as_deref()
                    .is_some_and(|p| p.trim().is_empty())
                {
                    return Err(StarryError::Validation(format!(
                        "Host `{name}`: `ssh.password` cannot be empty"
                    )));
                }
                Ok(())
            }
            (false, true) => {
                if self.ssh.key.as_deref().is_some_and(|k| k.trim().is_empty()) {
                    return Err(StarryError::Validation(format!(
                        "Host `{name}`: `ssh.key` cannot be empty"
                    )));
                }
                Ok(())
            }
        }
    }
}

impl StarryConfig {
    /// Resolve encrypted Compose values only for execution.
    pub fn compose_for_runtime(&self, host: &str) -> Result<Value, StarryError> {
        let mut compose = self.compose_with_databases(host, true)?;
        resolve_compose_secrets(&mut compose, &self.enc, &mut None)?;
        Ok(compose)
    }

    /// Parse and validate a typed configuration from the YAML tree.
    pub fn from_value(value: &Value) -> Result<Self, StarryError> {
        let mut config: Self = serde_yaml_ng::from_value(value.clone())
            .map_err(|source| StarryError::Schema { source })?;
        for (name, host) in &mut config.hosts {
            for (field, value) in [
                ("password", &mut host.ssh.password),
                ("key", &mut host.ssh.key),
            ] {
                if let Some(secret) = value
                    && crate::crypto::is_encrypted(secret)
                {
                    let master = crate::crypto::resolve_master_key(None)?;
                    let aad = config
                        .enc
                        .iter()
                        .find(|(_, envelope)| *envelope == secret)
                        .map_or_else(
                            || format!("hosts.{name}.ssh.{field}"),
                            |(key, _)| format!("enc.{key}"),
                        );
                    *secret = crate::crypto::decrypt_secret(&master, &aad, secret)?;
                }
            }
        }
        config.validate()?;
        Ok(config)
    }

    /// Validate hosts, services, and network settings.
    pub fn validate(&self) -> Result<(), StarryError> {
        for (name, host) in &self.hosts {
            host.validate(name)?;
        }
        for (name, spec) in &self.services {
            if spec.image.trim().is_empty() || spec.placement.hosts.is_empty() {
                return Err(StarryError::Validation(format!(
                    "Service `{name}` requires an image and at least one x-starry.hosts entry"
                )));
            }
            let mut seen = std::collections::BTreeSet::new();
            for host in &spec.placement.hosts {
                if !self.hosts.contains_key(host) || !seen.insert(host) {
                    return Err(StarryError::Validation(format!(
                        "Service `{name}` has an unknown or duplicate host `{host}`"
                    )));
                }
            }
        }
        self.network.validate(self)?;
        crate::private_network::validate(self)?;
        self.validate_postgres()
    }

    pub(crate) fn services_on<'a>(
        &'a self,
        host: &'a str,
    ) -> impl Iterator<Item = (&'a String, &'a ServiceConfig)> {
        self.services
            .iter()
            .filter(move |(_, spec)| spec.placement.hosts.iter().any(|entry| entry == host))
    }

    pub fn compose_for(&self, host: &str) -> Result<Value, StarryError> {
        self.compose_with_databases(host, false)
    }

    fn compose_with_databases(&self, host: &str, runtime: bool) -> Result<Value, StarryError> {
        if !self.hosts.contains_key(host) {
            return Err(StarryError::Validation(format!("Unknown host `{host}`")));
        }
        let mut services = Mapping::new();
        let mut volumes = self.volumes.clone();
        let mut configs = self.configs.clone();
        let private_prefix = self.private_prefix(host)?;
        for (name, spec) in self.services_on(host) {
            let mut service = spec.options.clone();
            service.insert("image".into(), spec.image.clone().into());
            if let Some(port) = &spec.placement.mesh_port {
                let address = self
                    .network
                    .mesh
                    .get(host)
                    .ok_or_else(|| {
                        StarryError::Validation(format!("Host `{host}` does not join the mesh"))
                    })?
                    .address;
                let ports = service
                    .entry("ports".into())
                    .or_insert_with(|| Value::Sequence(Vec::new()));
                ports
                    .as_sequence_mut()
                    .ok_or_else(|| StarryError::Validation("ports must be a list".into()))?
                    .push(
                        format!(
                            "{}:{}{}",
                            std::net::SocketAddr::new(address, port.port),
                            port.target,
                            if port.protocol == crate::network::Transport::Udp {
                                "/udp"
                            } else {
                                ""
                            },
                        )
                        .into(),
                    );
            }
            self.network.add_aliases(self, host, &mut service)?;
            if let Some(prefix) = private_prefix {
                crate::private_network::attach(&mut service, prefix, name)?;
            }
            if let Some(binding) = &spec.placement.database {
                let password = if runtime {
                    binding.password(self)?
                } else {
                    "<redacted>".into()
                };
                crate::postgres::add_environment(&mut service, binding, &password)?;
                let search = service
                    .entry("dns_search".into())
                    .or_insert_with(|| Value::Sequence(Vec::new()));
                if let Value::String(domain) = search {
                    *search = Value::Sequence(vec![domain.clone().into()]);
                }
                search
                    .as_sequence_mut()
                    .ok_or_else(|| {
                        StarryError::Validation("dns_search must be a name or list".into())
                    })?
                    .insert(0, crate::postgres::dns_suffix(name, host).into());
            }
            services.insert(name.clone().into(), Value::Mapping(service));
        }
        self.network
            .add_ingress(self, host, &mut services, &mut configs)?;
        if services.is_empty() {
            return Err(StarryError::Validation(format!(
                "No services configured for host `{host}`"
            )));
        }
        if services.contains_key("starry-https") {
            volumes
                .entry("starry-caddy-data".into())
                .or_insert(Value::Null);
        }
        retain_service_resources(&services, "volumes", &mut volumes);
        retain_service_resources(&services, "configs", &mut configs);
        let mut compose = Mapping::new();
        compose.insert("services".into(), Value::Mapping(services));
        if private_prefix.is_some() {
            let entry = Value::Mapping(Mapping::from_iter([("external".into(), true.into())]));
            compose.insert(
                "networks".into(),
                Value::Mapping(Mapping::from_iter([(
                    crate::private_network::PRIVATE_NETWORK.into(),
                    entry,
                )])),
            );
        }
        if !volumes.is_empty() {
            compose.insert("volumes".into(), Value::Mapping(volumes));
        }
        if !configs.is_empty() {
            for config in configs.values_mut() {
                if let Some(content) = config.get_mut("content")
                    && let Some(text) = content.as_str()
                {
                    // Compose interpolates dollars even inside inline config files.
                    *content = Value::String(text.replace('$', "$$"));
                }
            }
            compose.insert("configs".into(), Value::Mapping(configs));
        }
        Ok(Value::Mapping(compose))
    }
}

fn resolve_compose_secrets(
    node: &mut Value,
    secrets: &BTreeMap<String, String>,
    master: &mut Option<[u8; 32]>,
) -> Result<(), StarryError> {
    match node {
        Value::String(value) if crate::crypto::is_encrypted(value) => {
            let (name, envelope) = secrets
                .iter()
                .find(|(_, envelope)| *envelope == value)
                .ok_or_else(|| {
                    StarryError::Validation(
                        "Encrypted Compose values must reference an enc entry".into(),
                    )
                })?;
            if master.is_none() {
                *master = Some(crate::crypto::resolve_master_key(None)?);
            }
            *value = crate::crypto::decrypt_secret(
                master.as_ref().expect("master key loaded"),
                &format!("enc.{name}"),
                envelope,
            )?
            .replace('$', "$$");
        }
        Value::Sequence(items) => {
            for item in items {
                resolve_compose_secrets(item, secrets, master)?;
            }
        }
        Value::Mapping(entries) => {
            for item in entries.values_mut() {
                resolve_compose_secrets(item, secrets, master)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn retain_service_resources(services: &Mapping, field: &str, resources: &mut Mapping) {
    let names = services
        .values()
        .filter_map(|service| service.get(field).and_then(Value::as_sequence))
        .flatten()
        .filter_map(|entry| {
            if let Some(short) = entry.as_str() {
                return if field == "volumes" {
                    short.split_once(':').map(|(name, _)| name)
                } else {
                    Some(short)
                };
            }
            if field == "volumes" && entry.get("type").and_then(Value::as_str) != Some("volume") {
                return None;
            }
            entry.get("source").and_then(Value::as_str)
        })
        .collect::<std::collections::BTreeSet<_>>();
    resources.retain(|name, _| name.as_str().is_some_and(|name| names.contains(name)));
}

/// Validate and write a host at `hosts.<name>`.
pub fn set_host(root: impl AsRef<Path>, name: &str, host: &HostConfig) -> Result<(), StarryError> {
    host.validate(name)?;
    let value = serde_yaml_ng::to_value(host).map_err(|source| StarryError::Schema { source })?;
    set_value(root, &format!("hosts.{name}"), value)
}

/// Remove a host from `hosts.<name>`.
pub fn remove_host(root: impl AsRef<Path>, name: &str) -> Result<(), StarryError> {
    if name.trim().is_empty() {
        return Err(StarryError::Validation(
            "Host name cannot be empty".to_string(),
        ));
    }
    remove_value(root, &format!("hosts.{name}"))
}
