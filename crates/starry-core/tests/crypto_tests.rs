use starry_core::{
    StarryError, decode_master_key, decrypt_secret, encrypt_secret, generate_master_key,
    is_encrypted,
};

#[test]
fn encrypt_decrypt_roundtrip_and_aad_protection() {
    let mk_b64 = generate_master_key().unwrap();
    let mk = decode_master_key(&mk_b64).unwrap();

    let envelope = encrypt_secret(&mk, "enc.bocchi_wg_key", "super-secret-value").unwrap();
    assert!(is_encrypted(&envelope));

    // Корректный AAD-путь расшифровывается.
    let plain = decrypt_secret(&mk, "enc.bocchi_wg_key", &envelope).unwrap();
    assert_eq!(plain, "super-secret-value");

    // Перенос в другой путь ломается по AAD.
    assert!(matches!(
        decrypt_secret(&mk, "enc.other_key", &envelope).unwrap_err(),
        StarryError::Crypto(_)
    ));

    // Неверный мастер-ключ не расшифровывает.
    let other_mk = decode_master_key(&generate_master_key().unwrap()).unwrap();
    assert!(matches!(
        decrypt_secret(&other_mk, "enc.bocchi_wg_key", &envelope).unwrap_err(),
        StarryError::Crypto(_)
    ));
}
