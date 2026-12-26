# Секреты (`AES-256-GCM + AAD`)

Секреты (приватные ключи WireGuard, пароли, токены) можно хранить в git в зашифрованном виде внутри блока `enc:` (или файла `enc.yml`), а в других местах конфига подставлять через ссылки `!enc.<name>`.

## Как это устроено

- **Шифр:** `AES-256-GCM` (чистый Rust, без OpenSSL), случайный 12-байтовый nonce на каждое шифрование.
- **Формат конверта:** `ENC[AES256_GCM:v1:<nonce_b64>:<ct_and_tag_b64>]`.
- **Защита AAD:** канонический путь ключа (например `enc.bocchi_wg_private_key`) передаётся как Additional Authenticated Data. Если перенести зашифрованную строку в другое поле, расшифровка завершится ошибкой.

## Где хранить мастер-ключ

**Не храните мастер-ключ в той же git-папке, что и зашифрованные секреты.**

Правильная схема:
- **В git:** зашифрованные значения `ENC[...]` (в `enc:` / `enc.yml`) и ссылки `!enc.<name>`.
- **Вне git:** 32-байтовый `STARRY_MASTER_KEY` (base64):
  - в переменной окружения `STARRY_MASTER_KEY`;
  - в GitHub Actions Secrets (`STARRY_MASTER_KEY`);
  - либо в отдельном локальном файле (например `~/.config/starry/master.key`, или файл в `.gitignore`).

## Команды `starry secret`

```bash
# 1. Сгенерировать новый 32-байтовый мастер-ключ (base64)
starry secret keygen
export STARRY_MASTER_KEY="$(starry secret keygen)"

# 2. Зашифровать секрет в enc.<name> (ключ берётся из STARRY_MASTER_KEY или --master-key)
starry secret set bocchi_wg_key "my-secret-value"
# Вывод: OK: секрет `enc.bocchi_wg_key` зашифрован (ссылка: `!enc.bocchi_wg_key`)

# 3. Список всех ключей в enc: (без раскрытия значений)
starry secret ls

# 4. Расшифровать значение
starry secret get bocchi_wg_key
```

Флаг `--master-key <base64>` можно передать явно в `secret set`, `secret get`, `mesh init` и `mesh show --raw`.

## Использование со ссылками

```yaml
enc:
  bocchi_wg_key: "ENC[AES256_GCM:v1:...]"

hosts:
  bocchi:
    address: 198.51.100.10
    wg:
      private_key: "!enc.bocchi_wg_key"
```

Когда `starry mesh init` запускается с заданным `STARRY_MASTER_KEY`, он сам шифрует приватный WG-ключ каждого хоста в `enc.<host>_wg_private_key`, а в `hosts.<host>.wg.private_key` автоматически записывает ссылку `"!enc.<host>_wg_private_key"`.
