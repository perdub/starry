use std::collections::BTreeSet;
use std::fmt::Write;
use std::net::Ipv6Addr;

use serde_yaml_ng::{Mapping, Value};

use crate::{StarryConfig, StarryError};

pub const PRIVATE_NETWORK: &str = "starry-private";

fn invalid(message: impl Into<String>) -> StarryError {
    StarryError::Validation(message.into())
}

pub(crate) fn prefix_address(prefix: &str) -> Result<Ipv6Addr, StarryError> {
    let address = prefix
        .strip_suffix("/48")
        .and_then(|value| value.parse::<Ipv6Addr>().ok())
        .filter(|address| address.octets()[0] == 0xfd && address.segments()[3..] == [0; 5])
        .ok_or_else(|| {
            invalid(format!(
                "Container prefix `{prefix}` must be an aligned ULA /48"
            ))
        })?;
    Ok(address)
}

pub(crate) fn service_address(prefix: Ipv6Addr, name: &str) -> Ipv6Addr {
    // Keep service addresses stable across layouts, and above gateway/DNS addresses.
    let suffix = name.bytes().fold(0xcbf29ce484222325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
    }) | (1 << 63);
    Ipv6Addr::from(u128::from(prefix) | u128::from(suffix))
}

pub(crate) fn validate(config: &StarryConfig) -> Result<(), StarryError> {
    let mut prefixes = BTreeSet::new();
    for (host, node) in &config.network.mesh {
        let Some(value) = &node.container_prefix else {
            continue;
        };
        let prefix = prefix_address(value)?;
        if !prefixes.insert(prefix) {
            return Err(invalid(format!("Duplicate container prefix for `{host}`")));
        }
        for node in config.network.mesh.values() {
            let overlaps = |address: Ipv6Addr| address.segments()[..3] == prefix.segments()[..3];
            if matches!(node.address, std::net::IpAddr::V6(address) if overlaps(address))
                || node.ipv6.is_some_and(overlaps)
            {
                return Err(invalid(format!(
                    "Container prefix for `{host}` overlaps a mesh address"
                )));
            }
        }
        let mut endpoints = BTreeSet::new();
        for (service, spec) in config.services_on(host) {
            if !crate::network::valid_dns_label(service)
                || !endpoints.insert(service_address(prefix, service))
                || spec.options.contains_key("network_mode")
            {
                return Err(invalid(format!(
                    "Invalid private network endpoint `{service}.{host}`"
                )));
            }
        }
    }
    Ok(())
}

impl StarryConfig {
    pub fn private_prefix(&self, host: &str) -> Result<Option<Ipv6Addr>, StarryError> {
        self.network
            .mesh
            .get(host)
            .and_then(|node| node.container_prefix.as_deref())
            .map(prefix_address)
            .transpose()
    }

    pub fn private_dns_hosts(&self) -> Result<String, StarryError> {
        let mut records = String::new();
        for host in self.network.mesh.keys() {
            if let Some(prefix) = self.private_prefix(host)? {
                for (service, _) in self.services_on(host) {
                    let address = service_address(prefix, service);
                    writeln!(records, "{address} {service}.{host}.starry")
                        .expect("writing to a String");
                }
            }
        }
        let mut seen = BTreeSet::new();
        for (service, host, _, instance) in self.postgres_bindings()? {
            let address = instance.address;
            if seen.insert(instance.dns_name()) {
                writeln!(records, "{address} {}", instance.dns_name())
                    .expect("writing to a String");
            }
            let suffix = crate::postgres::dns_suffix(service, host);
            writeln!(records, "{address} db.{suffix} database.{suffix}")
                .expect("writing to a String");
        }
        Ok(records)
    }
}

pub(crate) fn attach(
    service: &mut Mapping,
    prefix: Ipv6Addr,
    name: &str,
) -> Result<(), StarryError> {
    let networks = service
        .entry("networks".into())
        .or_insert_with(|| Value::Sequence(vec!["default".into()]));
    if let Value::Sequence(list) = networks {
        let mut entries = Mapping::new();
        for name in list {
            if !name.is_string() {
                return Err(invalid("Service network names must be strings"));
            }
            entries.insert(name.clone(), Value::Null);
        }
        *networks = Value::Mapping(entries);
    }
    let entries = networks
        .as_mapping_mut()
        .ok_or_else(|| invalid("networks must be a mapping or list"))?;
    if entries.contains_key(PRIVATE_NETWORK) {
        return Err(invalid(format!(
            "Network `{PRIVATE_NETWORK}` is managed by Starry"
        )));
    }
    let address = service_address(prefix, name);
    let properties = Mapping::from_iter([("ipv6_address".into(), address.to_string().into())]);
    entries.insert(PRIVATE_NETWORK.into(), Value::Mapping(properties));

    let dns = Ipv6Addr::from(u128::from(prefix) + 0x53).to_string();
    let entry = service
        .entry("dns".into())
        .or_insert_with(|| Value::Sequence(Vec::new()));
    if let Value::String(server) = entry {
        *entry = Value::Sequence(vec![server.clone().into()]);
    }
    entry
        .as_sequence_mut()
        .ok_or_else(|| invalid("dns must be an address or list"))?
        .insert(0, dns.into());
    Ok(())
}
