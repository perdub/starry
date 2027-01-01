use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::net::Ipv6Addr;

use serde::{Deserialize, Serialize};
use serde_yaml_ng::{Mapping, Value};

use crate::{StarryConfig, StarryError};

const DEFAULT_IMAGE: &str = "postgres:17-bookworm";
pub const CA_PATH: &str = "/run/starry/postgres-ca.crt";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Postgres {
    #[serde(default)]
    pub instances: BTreeMap<String, PostgresInstance>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PostgresInstance {
    pub host: String,
    #[serde(default = "default_image")]
    pub image: String,
}

fn default_image() -> String {
    DEFAULT_IMAGE.into()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DatabaseBinding {
    pub instance: Option<String>,
    pub name: String,
    pub user: String,
    pub password: String,
    pub extensions: Option<Vec<String>>,
    #[serde(default)]
    pub connection: Connection,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Connection {
    #[serde(default)]
    pub format: ConnectionFormat,
    pub variable: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ConnectionFormat {
    #[default]
    Uri,
    Npgsql,
    SpringBoot,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instance {
    pub id: String,
    pub host: String,
    pub image: String,
    pub address: Ipv6Addr,
}

impl Instance {
    pub fn container(&self) -> String {
        format!("starry-postgres-{}", self.id)
    }

    pub fn dns_name(&self) -> String {
        format!("postgres-{}.{}.starry", self.id, self.host)
    }
}

impl DatabaseBinding {
    pub fn extensions(&self) -> Vec<&str> {
        self.extensions.as_ref().map_or_else(
            || vec!["pg_trgm", "citext", "pgcrypto"],
            |extensions| extensions.iter().map(String::as_str).collect(),
        )
    }

    pub fn password(&self, config: &StarryConfig) -> Result<String, StarryError> {
        let name = secret_name(config, &self.password)?;
        let key = crate::crypto::resolve_master_key(None)?;
        let password = crate::crypto::decrypt_secret(&key, &format!("enc.{name}"), &self.password)?;
        if password.is_empty()
            || password
                .bytes()
                .any(|byte| matches!(byte, 0 | b'\r' | b'\n'))
        {
            return Err(invalid(
                "PostgreSQL password must be a non-empty single line",
            ));
        }
        Ok(password)
    }
}

fn invalid(message: impl Into<String>) -> StarryError {
    StarryError::Validation(message.into())
}

fn secret_name<'a>(config: &'a StarryConfig, secret: &str) -> Result<&'a str, StarryError> {
    config
        .enc
        .iter()
        .find(|(_, value)| *value == secret)
        .filter(|_| crate::crypto::is_encrypted(secret))
        .map(|(name, _)| name.as_str())
        .ok_or_else(|| invalid("Database passwords must reference an encrypted enc entry"))
}

fn identifier(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 63
        && value.as_bytes()[0].is_ascii_lowercase()
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

pub(crate) fn dns_suffix(service: &str, host: &str) -> String {
    format!("{service}.{host}.apps.starry")
}

impl StarryConfig {
    pub fn postgres_instance(
        &self,
        host: &str,
        binding: &DatabaseBinding,
    ) -> Result<Instance, StarryError> {
        let id = binding
            .instance
            .as_deref()
            .filter(|id| *id != "local")
            .unwrap_or(host);
        let (host, image) = match self.postgres.instances.get(id) {
            Some(instance) => (instance.host.as_str(), instance.image.as_str()),
            None if self.hosts.contains_key(id) => (id, DEFAULT_IMAGE),
            None => return Err(invalid(format!("Unknown PostgreSQL instance `{id}`"))),
        };
        let prefix = self.private_prefix(host)?.ok_or_else(|| {
            invalid(format!(
                "PostgreSQL host `{host}` requires a container prefix"
            ))
        })?;
        Ok(Instance {
            id: id.into(),
            host: host.into(),
            image: image.into(),
            address: crate::private_network::service_address(prefix, &format!("postgres-{id}")),
        })
    }

    pub fn postgres_bindings(
        &self,
    ) -> Result<Vec<(&str, &str, &DatabaseBinding, Instance)>, StarryError> {
        let mut bindings = Vec::new();
        for (service, spec) in &self.services {
            if let Some(binding) = &spec.placement.database {
                for host in &spec.placement.hosts {
                    bindings.push((
                        service.as_str(),
                        host.as_str(),
                        binding,
                        self.postgres_instance(host, binding)?,
                    ));
                }
            }
        }
        Ok(bindings)
    }

    pub(crate) fn validate_postgres(&self) -> Result<(), StarryError> {
        for (id, instance) in &self.postgres.instances {
            if !crate::network::valid_dns_label(id)
                || id.len() > 54
                || id == "local"
                || (self.hosts.contains_key(id) && &instance.host != id)
                || instance.image.is_empty()
                || instance.image.starts_with('-')
                || !instance
                    .image
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.:/@".contains(&b))
                || self.private_prefix(&instance.host)?.is_none()
            {
                return Err(invalid(format!("Invalid PostgreSQL instance `{id}`")));
            }
        }
        let mut databases = BTreeMap::new();
        let mut roles = BTreeMap::new();
        for (service, host, binding, instance) in self.postgres_bindings()? {
            if self.private_prefix(host)?.is_none()
                || instance.id.len() > 54
                || !identifier(&binding.name)
                || !identifier(&binding.user)
                || matches!(
                    binding.name.as_str(),
                    "postgres" | "template0" | "template1"
                )
                || binding.user == "postgres"
                || binding.user.starts_with("pg_")
                || binding.user.starts_with("starry_")
                || self
                    .services
                    .contains_key(&format!("postgres-{}", instance.id))
            {
                return Err(invalid(format!(
                    "Invalid database binding for `{service}.{host}`"
                )));
            }
            let mut seen = BTreeSet::new();
            if binding
                .extensions()
                .into_iter()
                .any(|name| !identifier(name) || !seen.insert(name))
            {
                return Err(invalid(format!(
                    "Invalid or duplicate PostgreSQL extension for `{service}`"
                )));
            }
            if let Some(variable) = &binding.connection.variable
                && (variable.is_empty()
                    || !variable.as_bytes()[0].is_ascii_alphabetic()
                    || !variable
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'_')
                    || binding.connection.format == ConnectionFormat::SpringBoot)
            {
                return Err(invalid(format!(
                    "Invalid database environment variable for `{service}`"
                )));
            }
            secret_name(self, &binding.password)?;
            if databases
                .insert((instance.id.clone(), &binding.name), service)
                .is_some_and(|s| s != service)
                || roles
                    .insert((instance.id, &binding.user), service)
                    .is_some_and(|s| s != service)
            {
                return Err(invalid(format!(
                    "Database and role must be unique to service `{service}`"
                )));
            }
        }
        Ok(())
    }
}

pub fn connection_environment(binding: &DatabaseBinding, password: &str) -> Vec<(String, String)> {
    let database = &binding.name;
    let user = &binding.user;
    let variable = &binding.connection.variable;
    match binding.connection.format {
        ConnectionFormat::Uri => vec![(
            variable.as_deref().unwrap_or("DatabaseConnection").into(),
            format!(
                "postgresql://{user}:{}@db/{database}?sslmode=verify-full&sslrootcert={}",
                uri_component(password),
                uri_component(CA_PATH)
            ),
        )],
        ConnectionFormat::Npgsql => vec![(
            variable
                .as_deref()
                .unwrap_or("ConnectionStrings__DefaultConnection")
                .into(),
            format!(
                "Host=db;Database={database};Username={user};Password=\"{}\";SSL Mode=VerifyFull;Root Certificate={CA_PATH}",
                password.replace('"', "\"\"")
            ),
        )],
        ConnectionFormat::SpringBoot => vec![
            (
                "SPRING_DATASOURCE_URL".into(),
                format!(
                    "jdbc:postgresql://db/{database}?sslmode=verify-full&sslrootcert={}",
                    uri_component(CA_PATH)
                ),
            ),
            ("SPRING_DATASOURCE_USERNAME".into(), user.clone()),
            ("SPRING_DATASOURCE_PASSWORD".into(), password.into()),
        ],
    }
}

fn uri_component(value: &str) -> String {
    value.bytes().fold(String::new(), |mut output, byte| {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            output.push(char::from(byte));
        } else {
            write!(output, "%{byte:02X}").expect("writing to a String");
        }
        output
    })
}

pub(crate) fn add_environment(
    service: &mut Mapping,
    binding: &DatabaseBinding,
    password: &str,
) -> Result<(), StarryError> {
    let environment = service
        .entry("environment".into())
        .or_insert_with(|| Value::Mapping(Mapping::new()));
    for (name, value) in connection_environment(binding, password) {
        let value = value.replace('$', "$$");
        match environment {
            Value::Mapping(entries) => {
                if entries.contains_key(&name) {
                    return Err(invalid(format!(
                        "Database environment variable `{name}` is already defined"
                    )));
                }
                entries.insert(name.into(), value.into());
            }
            Value::Sequence(entries) => {
                if entries
                    .iter()
                    .filter_map(Value::as_str)
                    .any(|entry| entry.split('=').next() == Some(name.as_str()))
                {
                    return Err(invalid(format!(
                        "Database environment variable `{name}` is already defined"
                    )));
                }
                entries.push(format!("{name}={value}").into());
            }
            _ => return Err(invalid("environment must be a mapping or list")),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn binding() -> DatabaseBinding {
        DatabaseBinding {
            instance: None,
            name: "orders".into(),
            user: "orders_app".into(),
            password: String::new(),
            extensions: None,
            connection: Connection::default(),
        }
    }

    #[test]
    fn connection_profiles_escape_secrets_and_require_verified_tls() {
        let mut binding = binding();
        let password = "a%\";$'班";
        assert_eq!(
            connection_environment(&binding, password)[0],
            (
                "DatabaseConnection".into(),
                "postgresql://orders_app:a%25%22%3B%24%27%E7%8F%AD@db/orders?sslmode=verify-full&sslrootcert=%2Frun%2Fstarry%2Fpostgres-ca.crt".into(),
            )
        );
        binding.connection.format = ConnectionFormat::Npgsql;
        binding.connection.variable = Some("CUSTOM_DATABASE".into());
        let environment = connection_environment(&binding, password);
        assert_eq!(environment[0].0, "CUSTOM_DATABASE");
        assert!(
            environment[0]
                .1
                .contains("Password=\"a%\"\";$'班\";SSL Mode=VerifyFull")
        );
        binding.connection = Connection {
            format: ConnectionFormat::SpringBoot,
            variable: None,
        };
        let environment = connection_environment(&binding, password);
        assert!(
            environment[0]
                .1
                .starts_with("jdbc:postgresql://db/orders?sslmode=verify-full")
        );
        assert_eq!(
            environment[2],
            ("SPRING_DATASOURCE_PASSWORD".into(), password.into())
        );
    }

    #[test]
    fn renders_local_and_remote_aliases_without_publishing_postgres() {
        let mut config = StarryConfig::default();
        for (host, prefix) in [("app", "fd80:1:1::/48"), ("edge", "fd80:1:2::/48")] {
            config.network.mesh.insert(host.into(), serde_yaml_ng::from_str(&format!(
                "address: 198.18.0.1\nendpoint: host.example.invalid:51820\nlisten_port: 51820\npublic_key: fake\ncontainer_prefix: '{prefix}'"
            )).unwrap());
            config.hosts.insert(
                host.into(),
                serde_yaml_ng::from_str(
                    "address: host.example.invalid\nssh: {login: starry, key: /tmp/key}",
                )
                .unwrap(),
            );
        }
        let cipher = crate::crypto::encrypt_secret(&[7; 32], "enc.orders", "secret").unwrap();
        config.enc.insert("orders".into(), cipher.clone());
        let mut binding = binding();
        binding.password = cipher;
        binding.instance = Some("app".into());
        config.services.insert(
            "api".into(),
            crate::config::ServiceConfig {
                image: "alpine:3".into(),
                placement: crate::config::Placement {
                    hosts: vec!["edge".into()],
                    mesh_port: None,
                    database: Some(binding),
                },
                options: Mapping::new(),
            },
        );
        config.validate_postgres().unwrap();
        let address = config.postgres_bindings().unwrap()[0].3.address;
        let records = config.private_dns_hosts().unwrap();
        assert!(records.contains(&format!(
            "{address} db.api.edge.apps.starry database.api.edge.apps.starry"
        )));
        assert!(records.contains(&format!("{address} postgres-app.app.starry")));
        let composed = config.compose_for("edge").unwrap();
        assert!(composed["services"]["api"]["ports"].is_null());
        assert_eq!(
            composed["services"]["api"]["dns_search"][0].as_str(),
            Some("api.edge.apps.starry")
        );
        let uri = composed["services"]["api"]["environment"]["DatabaseConnection"]
            .as_str()
            .unwrap();
        assert!(uri.contains("%3Credacted%3E"));
    }
}
