use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;

use crate::error::StarryError;

pub const ENC_PREFIX: &str = "ENC[AES256_GCM:v1:";
pub const MASTER_KEY_ENV: &str = "STARRY_MASTER_KEY";
const KEY_LEN: usize = 32;
const NONCE_LEN: usize = 12;

/// Генерирует новый случайный 32-байтовый мастер-ключ в формате base64.
pub fn generate_master_key() -> Result<String, StarryError> {
    let mut key = [0u8; KEY_LEN];
    getrandom::fill(&mut key)
        .map_err(|e| StarryError::Crypto(format!("ошибка генерации мастер-ключа: {e}")))?;
    Ok(STANDARD.encode(key))
}

/// Читает мастер-ключ из явного значения или переменной окружения `STARRY_MASTER_KEY`.
pub fn resolve_master_key(explicit: Option<&str>) -> Result<[u8; KEY_LEN], StarryError> {
    let raw = match explicit.map(str::trim).filter(|s| !s.is_empty()) {
        Some(v) => v.to_string(),
        None => std::env::var(MASTER_KEY_ENV).map_err(|_| {
            StarryError::Crypto(format!(
                "не задан мастер-ключ (передайте `--master-key` или переменную окружения `{MASTER_KEY_ENV}`)"
            ))
        })?,
    };
    decode_master_key(&raw)
}

/// Декодирует 32-байтовый мастер-ключ из base64.
pub fn decode_master_key(raw: &str) -> Result<[u8; KEY_LEN], StarryError> {
    let bytes = STANDARD
        .decode(raw.trim())
        .map_err(|e| StarryError::Crypto(format!("некорректный base64 мастер-ключа: {e}")))?;
    if bytes.len() != KEY_LEN {
        return Err(StarryError::Crypto(format!(
            "некорректная длина мастер-ключа: {} байт (ожидается {KEY_LEN})",
            bytes.len()
        )));
    }
    let mut out = [0u8; KEY_LEN];
    out.copy_from_slice(&bytes);
    Ok(out)
}

/// Проверяет, является ли строка зашифрованным конвертом `ENC[AES256_GCM:v1:...]`.
pub fn is_encrypted(value: &str) -> bool {
    value.starts_with(ENC_PREFIX) && value.ends_with(']')
}

/// Шифрует строку с привязкой к каноническому пути `aad_path` через AES-256-GCM.
pub fn encrypt_secret(
    master_key: &[u8; KEY_LEN],
    aad_path: &str,
    plaintext: &str,
) -> Result<String, StarryError> {
    let cipher = Aes256Gcm::new_from_slice(master_key)
        .map_err(|e| StarryError::Crypto(format!("ошибка инициализации AES-256-GCM: {e}")))?;

    let mut nonce_bytes = [0u8; NONCE_LEN];
    getrandom::fill(&mut nonce_bytes)
        .map_err(|e| StarryError::Crypto(format!("ошибка генерации nonce: {e}")))?;
    let nonce = Nonce::from(nonce_bytes);

    let ciphertext = cipher
        .encrypt(
            &nonce,
            Payload {
                msg: plaintext.as_bytes(),
                aad: aad_path.as_bytes(),
            },
        )
        .map_err(|e| StarryError::Crypto(format!("ошибка шифрования: {e}")))?;

    Ok(format!(
        "{ENC_PREFIX}{}:{}]",
        STANDARD.encode(nonce_bytes),
        STANDARD.encode(ciphertext)
    ))
}

/// Расшифровывает конверт `ENC[AES256_GCM:v1:...]` с проверкой AAD-пути `aad_path`.
pub fn decrypt_secret(
    master_key: &[u8; KEY_LEN],
    aad_path: &str,
    envelope: &str,
) -> Result<String, StarryError> {
    let inner = envelope
        .strip_prefix(ENC_PREFIX)
        .and_then(|s| s.strip_suffix(']'))
        .ok_or_else(|| {
            StarryError::Crypto(format!(
                "некорректный формат конверта секрета для `{aad_path}`"
            ))
        })?;

    let (nonce_b64, ct_b64) = inner.split_once(':').ok_or_else(|| {
        StarryError::Crypto(format!("повреждённый конверт секрета для `{aad_path}`"))
    })?;

    let nonce_bytes = STANDARD
        .decode(nonce_b64)
        .map_err(|e| StarryError::Crypto(format!("некорректный base64 nonce: {e}")))?;
    if nonce_bytes.len() != NONCE_LEN {
        return Err(StarryError::Crypto(format!(
            "некорректная длина nonce: {} байт (ожидается {NONCE_LEN})",
            nonce_bytes.len()
        )));
    }
    let ct_bytes = STANDARD
        .decode(ct_b64)
        .map_err(|e| StarryError::Crypto(format!("некорректный base64 шифротекста: {e}")))?;

    let cipher = Aes256Gcm::new_from_slice(master_key)
        .map_err(|e| StarryError::Crypto(format!("ошибка инициализации AES-256-GCM: {e}")))?;
    let nonce = Nonce::try_from(nonce_bytes.as_slice())
        .map_err(|_| StarryError::Crypto("некорректная длина nonce".to_string()))?;

    let plaintext = cipher
        .decrypt(
            &nonce,
            Payload {
                msg: &ct_bytes,
                aad: aad_path.as_bytes(),
            },
        )
        .map_err(|_| {
            StarryError::Crypto(format!(
                "не удалось расшифровать секрет `{aad_path}` (неверный мастер-ключ, повреждённые данные или перенос из другого пути)"
            ))
        })?;

    String::from_utf8(plaintext)
        .map_err(|e| StarryError::Crypto(format!("расшифрованный секрет не UTF-8: {e}")))
}
