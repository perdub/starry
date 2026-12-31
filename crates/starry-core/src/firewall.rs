use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::net::IpAddr;

use serde::{Deserialize, Serialize};

use crate::{StarryError, network::Transport};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HostFirewall {
    #[serde(default)]
    pub tcp: BTreeMap<u16, Vec<String>>,
    #[serde(default)]
    pub udp: BTreeMap<u16, Vec<String>>,
}

impl HostFirewall {
    pub fn render(&self) -> Result<String, StarryError> {
        let mut output = String::from(
            "table inet starry_guard {\n chain input {\n  type filter hook input priority 0; policy accept;\n",
        );
        for (protocol, ports) in [(Transport::Tcp, &self.tcp), (Transport::Udp, &self.udp)] {
            let protocol = protocol.as_str();
            for (port, sources) in ports {
                if *port == 0 || sources.is_empty() {
                    return Err(StarryError::Validation(
                        "A firewall rule requires a port and at least one source prefix".into(),
                    ));
                }
                let mut ipv4 = BTreeSet::new();
                let mut ipv6 = BTreeSet::new();
                for source in sources {
                    let (ip, bits) = parse_prefix(source)?;
                    if ip.is_ipv4() {
                        ipv4.insert(format!("{ip}/{bits}"));
                    } else {
                        ipv6.insert(format!("{ip}/{bits}"));
                    }
                }
                for (family, addresses) in [("ip", ipv4), ("ip6", ipv6)] {
                    if !addresses.is_empty() {
                        writeln!(
                            output,
                            "  {protocol} dport {port} {family} saddr {{ {} }} return",
                            addresses.into_iter().collect::<Vec<_>>().join(", ")
                        )
                        .expect("writing to a String cannot fail");
                    }
                }
                writeln!(output, "  {protocol} dport {port} drop")
                    .expect("writing to a String cannot fail");
            }
        }
        output.push_str(" }\n}\n");
        Ok(output)
    }
}

fn parse_prefix(value: &str) -> Result<(IpAddr, u8), StarryError> {
    let invalid = || StarryError::Validation(format!("Invalid firewall source prefix `{value}`"));
    let (address, prefix) = value.split_once('/').ok_or_else(invalid)?;
    let address: IpAddr = address.parse().map_err(|_| invalid())?;
    let prefix = prefix.parse::<u8>().map_err(|_| invalid())?;
    if prefix > if address.is_ipv4() { 32 } else { 128 } {
        return Err(invalid());
    }
    Ok((address, prefix))
}
