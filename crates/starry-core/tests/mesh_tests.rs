use std::collections::BTreeMap;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use starry_core::{
    HostConfig, LISTEN_PORT_MAX, LISTEN_PORT_MIN, SshConfig, WgNodeConfig, allocate_mesh_subnet,
    generate_wg_keypair, random_listen_port, render_wg_config,
};

#[test]
fn generates_valid_wg_keypair_and_port_range() {
    let (priv_b64, pub_b64) = generate_wg_keypair().unwrap();
    assert_eq!(STANDARD.decode(priv_b64).unwrap().len(), 32);
    assert_eq!(STANDARD.decode(pub_b64).unwrap().len(), 32);

    let port = random_listen_port().unwrap();
    assert!((LISTEN_PORT_MIN..=LISTEN_PORT_MAX).contains(&port));
}

#[test]
fn allocates_unique_subnets_and_renders_safe_config() {
    let mut hosts = BTreeMap::new();

    let (addr1, prefix1) = allocate_mesh_subnet(&hosts);
    let (priv1, pub1) = generate_wg_keypair().unwrap();
    hosts.insert(
        "bocchi".to_string(),
        HostConfig {
            address: "198.51.100.10".to_string(),
            ssh: SshConfig {
                login: "root".to_string(),
                port: 22,
                password: Some("p".to_string()),
                key: None,
            },
            wg: Some(WgNodeConfig {
                private_key: priv1,
                public_key: pub1,
                listen_port: 41234,
                address: addr1,
                prefix: prefix1,
                public: true,
                exit: false,
            }),
        },
    );

    let (addr2, prefix2) = allocate_mesh_subnet(&hosts);
    let (priv2, pub2) = generate_wg_keypair().unwrap();
    hosts.insert(
        "nijika".to_string(),
        HostConfig {
            address: "10.0.0.5".to_string(),
            ssh: SshConfig {
                login: "root".to_string(),
                port: 22,
                password: Some("p".to_string()),
                key: None,
            },
            wg: Some(WgNodeConfig {
                private_key: priv2,
                public_key: pub2,
                listen_port: 45678,
                address: addr2,
                prefix: prefix2,
                public: false,
                exit: false,
            }),
        },
    );

    assert_eq!(
        hosts["bocchi"].wg.as_ref().unwrap().prefix,
        "fd67:b00b:1::/48"
    );
    assert_eq!(
        hosts["nijika"].wg.as_ref().unwrap().prefix,
        "fd67:b00b:2::/48"
    );

    let nat_cfg = render_wg_config("nijika", &hosts, true).unwrap();
    assert!(nat_cfg.contains("PrivateKey = <masked>"));
    assert!(nat_cfg.contains("AllowedIPs = fd67:b00b:1::/48"));
    assert!(nat_cfg.contains("Endpoint = 198.51.100.10:41234"));
    assert!(nat_cfg.contains("PersistentKeepalive = 25"));
    assert!(!nat_cfg.contains("0.0.0.0/0"));
    assert!(!nat_cfg.contains("::/0"));

    let pub_cfg = render_wg_config("bocchi", &hosts, true).unwrap();
    assert!(pub_cfg.contains("ListenPort = 41234"));
    assert!(pub_cfg.contains("AllowedIPs = fd67:b00b:2::/48"));
    assert!(!pub_cfg.contains("Endpoint = 10.0.0.5"));
}
