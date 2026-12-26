use std::collections::BTreeMap;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Serialize};
use x25519_dalek::{PublicKey, StaticSecret};

use crate::config::HostConfig;
use crate::error::StarryError;

pub const MESH_INTERFACE: &str = "starry0";
pub const MESH_KEEPALIVE_SECS: u16 = 25;
pub const LISTEN_PORT_MIN: u16 = 20000;
pub const LISTEN_PORT_MAX: u16 = 60000;

/// Конфигурация WireGuard-ноды внутри блока `hosts.<name>.wg`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WgNodeConfig {
    /// Приватный ключ WireGuard (может быть задан ссылкой `!enc.<name>`).
    pub private_key: String,
    /// Публичный ключ WireGuard (используется пирами для идентификации ноды).
    pub public_key: String,
    /// Случайный UDP-порт прослушивания (актуален для `public: true`).
    pub listen_port: u16,
    /// Выделенный IPv6 ULA адрес ноды в меше (например `fd67:b00b:1::1`).
    pub address: String,
    /// Выделенная IPv6 ULA `/48` подсеть ноды (например `fd67:b00b:1::/48`).
    pub prefix: String,
    /// `true`, если у ноды есть белый IP и она принимает входящие WG-подключения.
    #[serde(default)]
    pub public: bool,
    /// `true`, если нода может работать как exit-узел для других пиров.
    #[serde(default)]
    pub exit: bool,
}

/// Генерирует постоянную пару WireGuard-ключей (Curve25519 / x25519) в base64.
///
/// Возвращает `(private_key_b64, public_key_b64)`.
pub fn generate_wg_keypair() -> Result<(String, String), StarryError> {
    let mut secret_bytes = [0u8; 32];
    getrandom::fill(&mut secret_bytes)
        .map_err(|e| StarryError::Crypto(format!("ошибка генерации ключа WireGuard: {e}")))?;

    let secret = StaticSecret::from(secret_bytes);
    let public = PublicKey::from(&secret);

    Ok((
        STANDARD.encode(secret.to_bytes()),
        STANDARD.encode(public.to_bytes()),
    ))
}

/// Выбирает случайный UDP-порт в диапазоне `20000..=60000`.
pub fn random_listen_port() -> Result<u16, StarryError> {
    let mut buf = [0u8; 2];
    getrandom::fill(&mut buf)
        .map_err(|e| StarryError::Crypto(format!("ошибка генерации случайного порта: {e}")))?;
    let span = u32::from(LISTEN_PORT_MAX - LISTEN_PORT_MIN + 1);
    let raw = u32::from(u16::from_le_bytes(buf));
    Ok(LISTEN_PORT_MIN + (raw % span) as u16)
}

/// Выделяет следующую свободную `/48` IPv6 ULA подсеть в `fd67:b00b::/32`.
///
/// Возвращает `(address, prefix)`, например `("fd67:b00b:1::1", "fd67:b00b:1::/48")`.
pub fn allocate_mesh_subnet(existing_hosts: &BTreeMap<String, HostConfig>) -> (String, String) {
    let used: std::collections::BTreeSet<String> = existing_hosts
        .values()
        .filter_map(|h| h.wg.as_ref().map(|wg| wg.prefix.clone()))
        .collect();

    for id in 1u16..=u16::MAX {
        let prefix = format!("fd67:b00b:{id:x}::/48");
        if !used.contains(&prefix) {
            let addr = format!("fd67:b00b:{id:x}::1");
            return (addr, prefix);
        }
    }

    (
        "fd67:b00b:ffff::1".to_string(),
        "fd67:b00b:ffff::/48".to_string(),
    )
}

/// Рендерит безопасный конфиг WireGuard (`starry0`) для выбранной ноды.
///
/// Важно: в `AllowedIPs` пиров никогда не добавляются `0.0.0.0/0` или `::/0`,
/// поэтому основной интернет и SSH-доступ к VPS не могут отвалиться.
pub fn render_wg_config(
    node_name: &str,
    hosts: &BTreeMap<String, HostConfig>,
    mask_private_key: bool,
) -> Result<String, StarryError> {
    let host = hosts
        .get(node_name)
        .ok_or_else(|| StarryError::KeyNotFound(format!("hosts.{node_name}")))?;
    let wg = host.wg.as_ref().ok_or_else(|| {
        StarryError::Validation(format!(
            "у хоста `{node_name}` не настроена секция `wg` (запустите `starry mesh init`)"
        ))
    })?;

    let mut out = String::new();
    out.push_str("[Interface]\n");
    if mask_private_key {
        out.push_str("PrivateKey = <masked>\n");
    } else {
        out.push_str(&format!("PrivateKey = {}\n", wg.private_key));
    }
    out.push_str(&format!("Address = {}/48\n", wg.address));
    if wg.public {
        out.push_str(&format!("ListenPort = {}\n", wg.listen_port));
    }

    for (peer_name, peer_host) in hosts {
        if peer_name == node_name {
            continue;
        }
        let Some(peer_wg) = &peer_host.wg else {
            continue;
        };

        out.push_str(&format!("\n# peer: {peer_name}\n"));
        out.push_str("[Peer]\n");
        out.push_str(&format!("PublicKey = {}\n", peer_wg.public_key));
        out.push_str(&format!("AllowedIPs = {}\n", peer_wg.prefix));

        if peer_wg.public {
            let endpoint_host = if peer_host.address.contains(':') {
                format!("[{}]", peer_host.address)
            } else {
                peer_host.address.clone()
            };
            out.push_str(&format!(
                "Endpoint = {endpoint_host}:{}\n",
                peer_wg.listen_port
            ));
            if !wg.public {
                out.push_str(&format!("PersistentKeepalive = {MESH_KEEPALIVE_SECS}\n"));
            }
        }
    }

    Ok(out)
}
