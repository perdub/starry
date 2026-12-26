# Starry

Перезапуск **Starry** с нуля на Rust: директория как YAML-дерево конфигурации, ссылки `!путь.к.узлу`, шифрование секретов `AES-256-GCM + AAD`, управление хостами по SSH, WireGuard-меш (`starry0`) и встроенный серверный агент `starry-agent`.

## Документация (вики)

Подробные гайды по всем возможностям лежат в **[docs/README.md](docs/README.md)**:

- [Установка (Linux, Windows, NuGet `starrycli`, сборка)](docs/installation.md)
- [Конфигурация, `!`-ссылки, `export`/`import`](docs/configuration.md)
- [Хосты и SSH (`hosts ls`, интерактивный `add`, `--bootstrap`, `--new-password`)](docs/hosts-and-ssh.md)
- [Секреты (`AES-256-GCM + AAD`, блок `enc:`, `STARRY_MASTER_KEY`)](docs/secrets.md)
- [WireGuard-меш (`starry0`, `public`/`nat`, IPv6 ULA `/48`)](docs/mesh.md)
- [Серверный агент (`starry-agent`, встраивание в CLI, деплой по SSH)](docs/agent.md)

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

```bash
starry init                              # создать `starry` и `hosts.yml` (или `starry init <dir>` / `--init-dir <dir>`)
export STARRY_MASTER_KEY="$(starry secret keygen)"
starry hosts add                         # интерактивно (или с `--non-interactive` и флагами)
starry agent deploy <host>               # скопировать встроенного `starry-agent` по SSH
starry hosts ls                          # CPU, RAM, диск и все сетевые интерфейсы
starry mesh init --public <host>         # WG-ключи, случайный порт, IPv6 ULA /48 (ключи в `enc:` + `!enc.*`)
starry mesh show <host>                  # безопасный конфиг `starry0` (без 0.0.0.0/0 и ::/0)
```

## Проверки (локально и в CI)

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --locked --all-targets
```
