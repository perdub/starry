# Документация Starry

Подробная вики по использованию **Starry** (переписанного на Rust): управление VPS через директорию-дерево YAML, SSH-доступ, шифрованные секреты, серверный агент и WireGuard-меш.

## Содержание

1. **[Установка](installation.md)** — однострочники для Linux и Windows, NuGet `starrycli`, сборка из исходников.
2. **[Конфигурация и `!`-ссылки](configuration.md)** — как папка превращается в YAML-дерево, чтение/запись, `export`/`import`.
3. **[Хосты и SSH](hosts-and-ssh.md)** — добавление серверов, интерактивный режим и `--non-interactive`, `--bootstrap`, смена пароля при первом входе.
4. **[Секреты (`AES-256-GCM + AAD`)](secrets.md)** — блок `enc:`, ссылки `!enc.<name>`, хранение `STARRY_MASTER_KEY`.
5. **[WireGuard-меш (`starry0`)](mesh.md)** — P2P без главной ноды, `public` / `nat`, IPv6 ULA `/48`, безопасные маршруты.
6. **[Серверный агент (`starry-agent`)](agent.md)** — как встроен в CLI, как общается по SSH, деплой и мониторинг сети.

## Быстрый старт (2 минуты)

```bash
# 1. Инициализировать папку конфигурации (или `starry init ./my-cluster` / `--init-dir`)
starry init

# 2. Сгенерировать мастер-ключ и сохранить в переменную окружения (НЕ в git!)
export STARRY_MASTER_KEY="$(starry secret keygen)"

# 3. Добавить первый сервер (интерактивно задаст вопросы по очереди)
starry hosts add

# Или полностью через флаги (без вопросов):
starry hosts add bocchi --non-interactive \
  --address 198.51.100.10 --login root --password temp_pass \
  --bootstrap --user starry

# 4. Развернуть встроенного агента на сервер
starry agent deploy bocchi

# 5. Посмотреть хосты, CPU/RAM и сетевые интерфейсы
starry hosts ls

# 6. Инициализировать WireGuard-меш (приватные ключи зашифруются в `enc:` со ссылкой `!enc.*`)
starry mesh init --public bocchi
starry mesh ls
starry mesh show bocchi
```

## Глобальные флаги

Работают с любой командой и в любом месте строки:

| Флаг | По умолчанию | Назначение |
|---|---|---|
| `-c, --config <dir>` | `.` | Директория с конфигурацией Starry |
| `--non-interactive` *(алиас: `--notinteractive`)* | `false` | Не задавать вопросы интерактивно — требовать параметры через флаги |
| `-h, --help` | — | Справка по текущей команде или группе |
| `-V, --version` | — | Версия сборки (`major.minor.<commit_count>`), коммит, ветка и target |

При каждом запуске `starry` выводит баннер версии в `stderr` (как `ffmpeg`), чтобы `stdout` оставался чистым для пайпов (`| jq`, перенаправление в файл и т. д.).
