# Starry

Перезапуск **Starry** с нуля на Rust: директория как YAML-дерево конфигурации и типизированное описание хостов с SSH.

## Как устроена папка конфигурации

- В корне должен лежать файл `starry` (или `starry.yml` / `starry.yaml`) с базовым YAML-словарём.
- Любая подпапка рекурсивно монтируется как вложенный YAML-словарь под своим именем.
- Файлы `*.yml` / `*.yaml` парсятся как YAML и монтируются под именем без расширения (словари глубоко объединяются).
- Остальные файлы (например `hosts`, `key`, `nginx.conf`) читаются как UTF-8 текст и монтируются как строковый блок под полным именем файла.
- Скрытые файлы и папки (начинающиеся с `.`) игнорируются.

### Пример `starry`

```yaml
hosts:
  bocchi:
    address: 198.51.100.10
    ssh:
      login: root
      port: 22
      password: secret
  nijika:
    address: 198.51.100.11
    ssh:
      login: admin
      port: 2222
      key: |
        -----BEGIN OPENSSH PRIVATE KEY-----
        ...
```

То же самое можно разложить по файлам, например `hosts/ryo.yml` + файл `hosts/ryo/ssh/key` (его содержимое автоматически попадёт в `hosts.ryo.ssh.key`).

## Команды

```bash
# Работа с деревом конфигурации
starry config show [path] [--format yaml|json]   # собрать и вывести дерево (алиас: dump)
starry config validate [path]                    # проверить YAML-дерево и схему хостов
starry config get <key> [path] [--format ...]    # получить значение по ключу
starry config set <key> <value> [path] [--raw]   # записать значение в конфигурацию
starry config rm <key> [path]                    # удалить ключ или смонтированный файл

# Работа с хостами
starry hosts ls [path] [--no-stats]              # список хостов с CPU/RAM/диском по SSH
starry hosts add [name] --address <addr> --login <user> [--port 22] (--password <p> | --key <k> | --key-file <f>) [-c <dir>]
starry hosts add --address <addr> --login root --password <p> --bootstrap [--user starry] [-c <dir>]
starry hosts rm <name> [path]                    # удалить хост

# Справка по любой группе или команде
starry --help
starry help config
starry help hosts add
```

## Пуш в GitHub

```bash
./scripts/push.sh          # пушит текущую ветку через GITHUB_TOKEN1 или GITHUB_TOKEN
./scripts/push.sh dev      # или указанную ветку
```

## Проверки

```bash
cargo fmt --all -- --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --locked
cargo build --release --locked
```

## Готовые бинарники

На каждый коммит в `dev` workflow [release.yml](.github/workflows/release.yml) собирает одиночные исполняемые файлы и обновляет релиз `latest` в GitHub Releases:

- `starry-linux-x86_64`
- `starry-linux-aarch64`
- `starry-windows-x86_64.exe`
- `starry-macos-aarch64`
- `starry-macos-x86_64`

К каждому файлу прикладывается контрольная сумма `.sha256`.
