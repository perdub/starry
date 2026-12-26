# Серверный агент (`starry-agent`)

## Архитектура workspace

Проект разделён на 3 крейта:

- **`crates/starry-core`** — общая библиотека (YAML-дерево, `!`-ссылки, схема хостов, SSH, `AES-256-GCM`, `gzip+base64` бандлы, WireGuard-меш, дискавери сети).
- **`crates/starry-agent`** — отдельный компактный бинарник демона для серверов.
- **`crates/starry-cli`** — CLI `starry`, в который на этапе релизной сборки **встраиваются байты `starry-agent`** через `include_bytes!` (`STARRY_EMBEDDED_AGENT_PATH`).

## Как CLI и демон общаются

Сейчас они общаются **по SSH через `stdout` в JSON** — без лишних открытых портов на сервере:

1. При `starry agent deploy` CLI стримит встроенные байты `starry-agent` по SSH `stdin` прямо в `/usr/local/bin/starry-agent` (без `scp`), выставляет права `755` и настраивает `systemd`-юнит `starry-agent.service`.
2. При `starry hosts ls` CLI запускает на удалённом сервере `starry-agent status --format json` поверх SSH и получает полный снимок ресурсов и сетевых интерфейсов.
3. Если агент на сервере ещё не установлен, `hosts ls` автоматически откатывается на лёгкий shell-зонд (CPU, RAM, диск).

## Дискавери сетевых интерфейсов

`starry-agent` объединяет три источника на Linux:
1. `/proc/net/dev` — счётчики трафика `rx_bytes` и `tx_bytes`.
2. `ip -brief addr` — состояние (`UP`/`DOWN`/`UNKNOWN`) и все IP-адреса (включая интерфейсы, которых нет в `/proc/net/dev`).
3. `/sys/class/net/<iface>/` — `mac`, `mtu`, `operstate`, определение Wi-Fi.

Для каждого интерфейса определяется тип `kind`: `loopback`, `wireguard` (`wg*`, `starry*`), `bridge` (`br*`, `docker*`, `podman*`, `virbr*`), `veth`, `wifi`, `ethernet`, `virtual`.

## Команды `starry agent`

```bash
# Проверить, встроен ли бинарник starry-agent в текущий CLI
starry agent info

# Развернуть встроенного агента на конкретный хост (+ systemd-юнит)
starry agent deploy bocchi

# Развернуть на все хосты из конфигурации
starry agent deploy --all

# Только скопировать бинарник без systemd-юнита
starry agent deploy bocchi --no-service

# Указать внешний бинарник (полезно при dev-сборке без встраивания)
starry agent deploy bocchi --agent-bin ./target/release/starry-agent

# Локальный снимок состояния и всех сетевых интерфейсов
starry agent status
starry agent status --format json

# Запустить цикл мониторинга (выводит JSON-строки каждые N секунд)
starry agent run --interval 15
```

Те же `status` и `run` доступны напрямую в отдельном бинарнике `starry-agent`:

```bash
starry-agent status --format json
starry-agent run --interval 15
```
