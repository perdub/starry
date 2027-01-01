# Установка

Готовые одиночные бинарники публикуются на каждый коммит в ветке `dev` в GitHub Releases (`latest`) **только для Linux (`x86_64`, `aarch64`) и Windows (`x86_64.exe`)**.

Релизный CLI содержит агент для своей целевой платформы. Для развёртывания на Linux с Windows или при несовпадении архитектур скачайте отдельный Linux-бинарник агента для нужной архитектуры и передайте его через `agent deploy HOST --agent-bin PATH`.

## Linux (`x86_64` / `aarch64`)

```bash
curl -fsSL https://raw.githubusercontent.com/perdub/starry/dev/install.sh | sh
```

Скрипт:
1. Определяет архитектуру (`x86_64` или `aarch64`).
2. Скачивает `starry-linux-<arch>` и `.sha256` из `releases/latest/download`.
3. Сверяет контрольную сумму SHA256.
4. Ставит файл в `/usr/local/bin/starry` (если есть права записи) или в `~/.local/bin/starry`.

## Windows (PowerShell)

```powershell
irm https://raw.githubusercontent.com/perdub/starry/dev/install.ps1 | iex
```

Скрипт скачивает `starry-windows-x86_64.exe`, сверяет SHA256, кладёт в `%LOCALAPPDATA%\Programs\starry\starry.exe` и добавляет каталог в пользовательский `PATH`.

## NuGet (.NET Global Tool `starrycli`)

Если уже установлен .NET 10 SDK:

```bash
dotnet tool install -g starrycli
# обновление:
dotnet tool update -g starrycli
```

Флаг `-g` обязателен для глобальной установки.

> **Важно:** не ставьте одновременно `install.ps1` и `dotnet tool install -g starrycli` — оба создают команду `starry.exe` в разных папках (`%LOCALAPPDATA%\Programs\starry\` и `%USERPROFILE%\.dotnet\tools\`). Выберите один способ. Проверить, какой файл запускается, можно через `where.exe starry`.

## Проверка установки

```bash
starry --version
starry agent info
```

`starry agent info` покажет, встроен ли агент в текущий бинарник. После установки перейдите к [первому запуску контейнера](quickstart.md).

## Сборка из исходников (Linux, Rust)

```bash
# Run from a checkout of the Starry revision you want to use.
cd starry

# 1. Сначала собрать отдельный демон starry-agent
cargo build --release --locked -p starry-agent

# 2. Встроить его байты в starry-cli
STARRY_EMBEDDED_AGENT_PATH="$PWD/target/release/starry-agent" \
  cargo build --release --locked -p starry-cli

# Проверка
./target/release/starry agent info
```

Для максимально компактной сборки (вместо `opt-level = 3`) доступен профиль `--profile release-small` (`opt-level = "z"`).

Для сборки CLI без встраивания выполните `cargo build --release --locked -p starry-cli`. Для установки агента из такой сборки укажите отдельный Linux-бинарник через `--agent-bin`. Если установленный релиз и текущий checkout различаются, сверяйте доступные команды через `starry --help`.
