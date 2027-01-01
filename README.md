# Starry

Перезапуск **Starry** с нуля на Rust: директория как YAML-дерево конфигурации, ссылки `!путь.к.узлу`, шифрование секретов `AES-256-GCM + AAD`, управление хостами по SSH, WireGuard-меш (`starry0`) и встроенный серверный агент `starry-agent`.

## Документация

Начните с [первого хоста и контейнера](docs/quickstart.md) или откройте [оглавление документации](docs/README.md).

- [Установка (Linux, Windows, NuGet `starrycli`, сборка)](docs/installation.md)
- [Конфигурация, `!`-ссылки, `export`/`import`](docs/configuration.md)
- [Актуальная YAML-схема](CONFIGURATION.md) и [пример](starry.example.yaml)
- [Хосты и SSH (`hosts ls`, интерактивный `add`, `--bootstrap`, `--new-password`)](docs/hosts-and-ssh.md)
- [Секреты (`AES-256-GCM + AAD`, блок `enc:`, `STARRY_MASTER_KEY`)](docs/secrets.md)
- [Docker, тома, импорт и принятие контейнеров](docs/docker.md)
- [WireGuard, Rama, HTTPS и firewall](docs/networking.md)
- [Серверный агент и сверка Docker](docs/agent.md)
- [Бэкапы, GitOps и диагностика](docs/operations.md)
- [PostgreSQL, подключение и миграция](docs/postgres.md)
- [Справочник CLI](docs/cli.md)

## Установка (одна строка)

**Linux (`x86_64` / `aarch64`):**
```bash
curl -fsSL https://raw.githubusercontent.com/perdub/starry/dev/install.sh | sh
```

**Windows (PowerShell):**
```powershell
irm https://raw.githubusercontent.com/perdub/starry/dev/install.ps1 | iex
```

**NuGet (.NET Global Tool `starrycli`):**
```bash
dotnet tool install -g starrycli
```

*(Ставь на Windows что-то одно: `install.ps1` или NuGet, чтобы не пересекались в `PATH`.)*

## Быстрый старт

Сохраните [пример](starry.example.yaml) как `fleet/starry.yaml` и задайте адрес хоста, SSH-логин и путь к ключу. Затем проверьте дерево, посмотрите план и подставьте его токен.

```bash
starry -c ./fleet config validate
starry -c ./fleet docker plan app --project demo
starry -c ./fleet docker apply app --project demo --expect-plan PLAN_TOKEN
```

Для проверки SSH, подготовки Docker-хоста и открытия контейнера через туннель используйте [пошаговый гайд](docs/quickstart.md).

## Проверки (локально и в CI)

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --locked --all-targets
```
