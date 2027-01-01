use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, SocketAddr};

use serde::{Deserialize, Serialize};
use serde_yaml_ng::{Mapping, Value};

use crate::{StarryConfig, StarryError};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Network {
    #[serde(default)]
    pub mesh: BTreeMap<String, MeshNode>,
    #[serde(default)]
    pub ingress: BTreeMap<String, Ingress>,
    #[serde(default)]
    pub firewall: BTreeMap<String, crate::firewall::HostFirewall>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeshNode {
    pub address: IpAddr,
    #[serde(default)]
    pub ipv6: Option<std::net::Ipv6Addr>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub container_prefix: Option<String>,
    pub endpoint: String,
    pub listen_port: u16,
    pub public_key: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeshPort {
    pub port: u16,
    pub target: u16,
    #[serde(default)]
    pub protocol: Transport,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Transport {
    #[default]
    Tcp,
    Udp,
}

impl Transport {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Tcp => "tcp",
            Self::Udp => "udp",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ingress {
    pub bind: Option<IpAddr>,
    #[serde(default)]
    pub https: BTreeMap<String, String>,
    #[serde(default)]
    pub tcp: BTreeMap<u16, String>,
    #[serde(default)]
    pub rama_tcp: BTreeMap<u16, String>,
    #[serde(default)]
    pub rama_udp: BTreeMap<u16, String>,
    #[serde(default)]
    pub internal_tls: bool,
}

impl Network {
    pub fn validate(&self, config: &StarryConfig) -> Result<(), StarryError> {
        for (host, firewall) in &self.firewall {
            if !config.hosts.contains_key(host) {
                return Err(invalid(format!("Unknown firewall host `{host}`")));
            }
            firewall.render()?;
        }
        let mut addresses = BTreeSet::new();
        let mut keys = BTreeSet::new();
        for (host, node) in &self.mesh {
            if !config.hosts.contains_key(host)
                || !valid_dns_label(host)
                || node.address.is_unspecified()
                || node.address.is_loopback()
                || node.address.is_multicast()
                || !addresses.insert(node.address)
                || node.listen_port == 0
                || !valid_endpoint(&node.endpoint)
                || !valid_key(&node.public_key)
                || !keys.insert(&node.public_key)
            {
                return Err(invalid(format!(
                    "Invalid or duplicate WireGuard settings for `{host}`"
                )));
            }
            if let Some(ipv6) = node.ipv6
                && (ipv6.is_unspecified()
                    || ipv6.is_loopback()
                    || ipv6.is_multicast()
                    || !addresses.insert(IpAddr::V6(ipv6)))
            {
                return Err(invalid(format!(
                    "Invalid or duplicate extra IPv6 address for `{host}`"
                )));
            }
        }
        for host in config.hosts.keys() {
            let mut ports = BTreeSet::new();
            for (name, service) in config.services_on(host) {
                if let Some(port) = &service.placement.mesh_port
                    && (!self.mesh.contains_key(host)
                        || !valid_dns_label(name)
                        || port.port == 0
                        || port.target == 0
                        || !ports.insert((port.port, port.protocol)))
                {
                    return Err(invalid(format!(
                        "Invalid or duplicate mesh port for `{host}.{name}`"
                    )));
                }
            }
        }
        for (host, ingress) in &self.ingress {
            if !self.mesh.contains_key(host) {
                return Err(invalid(format!("Ingress host `{host}` must join the mesh")));
            }
            if (!ingress.https.is_empty()
                || !ingress.tcp.is_empty()
                || !ingress.rama_tcp.is_empty()
                || !ingress.rama_udp.is_empty())
                && ingress.bind.is_none()
            {
                return Err(invalid(format!(
                    "Ingress on `{host}` requires an explicit bind address"
                )));
            }
            for (domain, target) in &ingress.https {
                if !domain.contains('.') || !domain.split('.').all(valid_dns_label) {
                    return Err(invalid(format!("Invalid HTTPS domain `{domain}`")));
                }
                self.backend(config, target)?;
            }
            for (port, target) in &ingress.tcp {
                if *port == 0 || (!ingress.https.is_empty() && [80, 443].contains(port)) {
                    return Err(invalid(format!(
                        "Invalid or conflicting TCP ingress port `{port}`"
                    )));
                }
                self.backend(config, target)?;
            }
            for (port, target) in &ingress.rama_tcp {
                if *port == 0
                    || ingress.tcp.contains_key(port)
                    || (!ingress.https.is_empty() && [80, 443].contains(port))
                {
                    return Err(invalid(format!(
                        "Invalid or conflicting Rama TCP ingress port `{port}`"
                    )));
                }
                self.backend(config, target)?;
            }
            for (port, target) in &ingress.rama_udp {
                if *port == 0 {
                    return Err(invalid("Invalid Rama UDP ingress port"));
                }
                self.backend_for(config, target, Transport::Udp)?;
            }
        }
        Ok(())
    }

    pub fn rama_routes(
        &self,
        config: &StarryConfig,
        host: &str,
    ) -> Result<Vec<(Transport, SocketAddr, SocketAddr)>, StarryError> {
        let ingress = self
            .ingress
            .get(host)
            .ok_or_else(|| invalid("Host has no ingress configuration"))?;
        let bind = ingress
            .bind
            .ok_or_else(|| invalid("Ingress requires an explicit bind address"))?;
        [
            (Transport::Tcp, &ingress.rama_tcp),
            (Transport::Udp, &ingress.rama_udp),
        ]
        .into_iter()
        .flat_map(|(protocol, routes)| {
            routes
                .iter()
                .map(move |(port, target)| (protocol, port, target))
        })
        .map(|(protocol, port, target)| {
            let upstream = self
                .backend_for(config, target, protocol)?
                .parse()
                .map_err(|_| invalid("Invalid Rama upstream socket address"))?;
            Ok((protocol, SocketAddr::new(bind, *port), upstream))
        })
        .collect()
    }

    pub fn wireguard(&self, host: &str) -> Result<String, StarryError> {
        use std::fmt::Write;
        let node = self
            .mesh
            .get(host)
            .ok_or_else(|| invalid(format!("Unknown mesh host `{host}`")))?;
        let mut output = format!(
            "[Interface]\nAddress = {}/{}\nListenPort = {}\n",
            node.address,
            host_prefix(node.address),
            node.listen_port
        );
        if let Some(ipv6) = node.ipv6 {
            writeln!(output, "Address = {ipv6}/128").expect("writing to a String cannot fail");
        }
        for (peer, remote) in self.mesh.iter().filter(|(peer, _)| peer.as_str() != host) {
            let mut extra = remote
                .ipv6
                .map(|ip| format!(", {ip}/128"))
                .unwrap_or_default();
            if let Some(prefix) = &remote.container_prefix {
                write!(
                    extra,
                    ", {}",
                    crate::private_network::prefix_address(prefix)?
                )
                .expect("writing to a String");
                extra.push_str("/48");
            }
            writeln!(
                output,
                "\n# {peer}\n[Peer]\nPublicKey = {}\nAllowedIPs = {}/{}{extra}\nEndpoint = {}\nPersistentKeepalive = 25",
                remote.public_key, remote.address, host_prefix(remote.address), remote.endpoint
            ).expect("writing to a String cannot fail");
        }
        Ok(output)
    }

    pub(crate) fn add_aliases(
        &self,
        config: &StarryConfig,
        host: &str,
        service: &mut Mapping,
    ) -> Result<(), StarryError> {
        if !self.mesh.contains_key(host) {
            return Ok(());
        }
        let aliases: Vec<_> = self
            .mesh
            .iter()
            .filter(|(_, peer)| {
                self.mesh[host].container_prefix.is_none() || peer.container_prefix.is_none()
            })
            .flat_map(|(node, peer)| {
                config
                    .services_on(node)
                    .filter(|(_, s)| s.placement.mesh_port.is_some())
                    .map(move |(name, _)| {
                        (format!("{name}.{node}.starry"), peer.address.to_string())
                    })
            })
            .collect();
        if aliases.is_empty() {
            return Ok(());
        }
        let extra = service
            .entry("extra_hosts".into())
            .or_insert_with(|| Value::Mapping(Mapping::new()));
        match extra {
            Value::Mapping(entries) => {
                for (name, address) in aliases {
                    entries.entry(name.into()).or_insert(address.into());
                }
            }
            Value::Sequence(entries) => {
                entries.extend(
                    aliases
                        .into_iter()
                        .map(|(name, address)| Value::String(format!("{name}={address}"))),
                );
            }
            _ => return Err(invalid("extra_hosts must be a mapping or list")),
        }
        Ok(())
    }

    pub(crate) fn add_ingress(
        &self,
        config: &StarryConfig,
        host: &str,
        services: &mut Mapping,
        files: &mut Mapping,
    ) -> Result<(), StarryError> {
        use std::fmt::Write;
        let Some(ingress) = self.ingress.get(host) else {
            return Ok(());
        };
        let Some(bind) = ingress.bind else {
            return Ok(());
        };
        if !ingress.https.is_empty() {
            let mut caddy = String::new();
            for (domain, target) in &ingress.https {
                let backend = self.backend(config, target)?;
                writeln!(caddy, "{domain} {{\n    reverse_proxy {backend}").unwrap();
                if ingress.internal_tls {
                    caddy.push_str("    tls internal\n");
                } else {
                    caddy.push_str("    tls {\n        issuer acme {\n            disable_tlsalpn_challenge\n        }\n    }\n");
                }
                caddy.push_str("}\n");
            }
            add_proxy(
                services,
                files,
                "starry-https",
                "caddy:2",
                "/etc/caddy/Caddyfile",
                caddy,
                [80, 443]
                    .iter()
                    .map(|port| format!("{}:{port}", SocketAddr::new(bind, *port)))
                    .collect(),
            )?;
        }
        if !ingress.tcp.is_empty() {
            let mut haproxy = String::from(
                "defaults\n    mode tcp\n    timeout connect 5s\n    timeout client 1m\n    timeout server 1m\n",
            );
            for (port, target) in &ingress.tcp {
                let backend = self.backend(config, target)?;
                writeln!(
                    haproxy,
                    "\nlisten port-{port}\n    bind :{port}\n    server target {backend}"
                )
                .unwrap();
            }
            add_proxy(
                services,
                files,
                "starry-tcp",
                "haproxy:3.2-alpine",
                "/usr/local/etc/haproxy/haproxy.cfg",
                haproxy,
                ingress
                    .tcp
                    .keys()
                    .map(|port| format!("{}:{port}", SocketAddr::new(bind, *port)))
                    .collect(),
            )?;
        }
        Ok(())
    }

    fn backend(&self, config: &StarryConfig, target: &str) -> Result<String, StarryError> {
        self.backend_for(config, target, Transport::Tcp)
    }

    fn backend_for(
        &self,
        config: &StarryConfig,
        target: &str,
        protocol: Transport,
    ) -> Result<String, StarryError> {
        let resolve = || {
            let (host, name) = target.split_once('.')?;
            let node = self.mesh.get(host)?;
            let (_, service) = config
                .services_on(host)
                .find(|(service, _)| service.as_str() == name)?;
            let port = service.placement.mesh_port.as_ref()?;
            if port.protocol != protocol {
                return None;
            }
            Some(SocketAddr::new(node.address, port.port).to_string())
        };
        resolve().ok_or_else(|| {
            invalid(format!(
                "Ingress target `{target}` must refer to a service with mesh_port"
            ))
        })
    }
}

fn host_prefix(address: IpAddr) -> u8 {
    if address.is_ipv4() { 32 } else { 128 }
}

fn add_proxy(
    services: &mut Mapping,
    files: &mut Mapping,
    name: &str,
    image: &str,
    target: &str,
    content: String,
    ports: Vec<String>,
) -> Result<(), StarryError> {
    if services.contains_key(name) || files.contains_key(name) {
        return Err(invalid(format!("`{name}` is reserved for Starry ingress")));
    }
    let mut service = serde_yaml_ng::to_value(serde_json::json!({
        "image": image,
        "ports": ports,
        "restart": "unless-stopped",
        "configs": [{"source":name,"target":target}]
    }))
    .map_err(|source| StarryError::Schema { source })?;
    if name == "starry-https" {
        service["volumes"] = Value::Sequence(vec!["starry-caddy-data:/data".into()]);
    }
    services.insert(name.into(), service);
    files.insert(
        name.into(),
        Value::Mapping(Mapping::from_iter([("content".into(), content.into())])),
    );
    Ok(())
}

fn valid_key(key: &str) -> bool {
    key.len() == 44
        && key.ends_with('=')
        && key[..43]
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"+/".contains(&b))
}

fn valid_endpoint(endpoint: &str) -> bool {
    endpoint
        .parse::<std::net::SocketAddr>()
        .is_ok_and(|addr| addr.port() != 0)
        || endpoint.rsplit_once(':').is_some_and(|(host, port)| {
            host.split('.').all(valid_dns_label) && port.parse::<u16>().is_ok_and(|p| p > 0)
        })
}

pub(crate) fn valid_dns_label(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 63
        && name
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
        && name
            .as_bytes()
            .last()
            .is_some_and(u8::is_ascii_alphanumeric)
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn invalid(message: impl Into<String>) -> StarryError {
    StarryError::Validation(message.into())
}
