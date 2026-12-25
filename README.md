# Starry

Перезапуск **Starry** с нуля на Rust: директория как YAML-дерево конфигурации, управление хостами по SSH, сжатый экспорт/импорт и лёгкий серверный агент.

## Установка (одна строка)

**Linux / macOS:**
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

Скрипты скачивают актуальный бинарник из GitHub Releases (`latest`) и проверяют `.sha256`. В релизные бинарники `starry` уже встроен демон `starry-agent`.

## Как устроена папка конфигурации

По умолчанию `starry` работает в **текущей директории** (`.`). Для другой папки используйте глобальный флаг `-c / --config <dir>`.

- В корне должен лежать файл `starry` (или `starry.yml` / `starry.yaml`) с базовым YAML-словарём.
- Любая подпапка рекурсивно монтируется как вложенный YAML-словарь под своим именем.
- Файлы `*.yml` / `*.yaml` парсятся как YAML и монтируются под именем без расширения (словари глубоко объединяются).
- Остальные файлы (например `hosts`, `key`, `nginx.conf`) читаются как UTF-8 текст и монтируются как строковый блок под полным именем файла.
- Скрытые файлы и папки (начинающиеся с `.`) игнорируются.

## Команды

Глобальные флаги:
- `-c, --config <dir>` — директория с конфигурацией (по умолчанию `.`).
- `--non-interactive` (алиас `--notinteractive`) — не задавать вопросы, требовать параметры через флаги.

```bash
# Инициализация новой или существующей папки
starry init [dir | --init-dir <dir>] [--force]   # создать `starry` и `hosts.yml`

# Работа с деревом конфигурации
starry config show [--format yaml|json]          # собрать и вывести дерево (алиас: dump)
starry config validate                           # проверить YAML-дерево и схему хостов
starry config get <key> [--format yaml|json]     # получить значение по ключу
starry config set <key> <value> [--raw]          # записать значение в конфигурацию
starry config rm <key>                           # удалить ключ или смонтированный файл
starry config export [-o starry.bundle]          # сжать всю папку в gzip + base64
starry config import <bundle|file|-> [--overwrite] # разжать обратно в папку

# Работа с хостами
starry hosts ls [--no-stats]                     # список хостов с CPU/RAM/диском по SSH
starry hosts add                                 # интерактивный опрос параметров по очереди
starry hosts add bocchi --non-interactive --address 198.51.100.10 --login root --password secret
starry hosts add --non-interactive --address 198.51.100.10 --login root --password secret --bootstrap --user starry
starry hosts rm <name>                           # удалить хост

# Серверный агент (отдельный бинарник starry-agent, встроенный в релизный CLI)
starry agent info                                # проверить, встроен ли starry-agent
starry agent deploy <host> [--no-service]        # скопировать по SSH и запустить systemd-юнит
starry agent deploy --all                        # развернуть на все хосты
starry agent status [--format text|json]         # снимок CPU/RAM/сетевых интерфейсов
starry agent run [--interval 15]                 # цикл мониторинга (JSON-строки)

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
cargo test --locked --all-targets
cargo build --release --locked
```
