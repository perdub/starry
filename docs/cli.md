# Справочник CLI

`starry --help` показывает группы команд установленной версии. Для точных флагов вызовите `starry help docker apply` или `starry docker apply --help`. Во всех примерах можно добавить `-c ./fleet` после `starry`.

| Глобальный флаг | Назначение |
|---|---|
| `-c, --config DIR` | Директория конфигурации. По умолчанию текущая. |
| `--non-interactive` | Запуск без интерактивных вопросов. Алиас `--notinteractive`. |
| `-h, --help` | Справка текущей команды. |
| `-V, --version` | Версия CLI. |

У команд `docker` и `network` с адресуемым хостом есть также необязательный позиционный путь к конфигурации. Например, `starry docker plan app ./fleet` и `starry -c ./fleet docker plan app` используют один каталог. У `backup` порядок аргументов особый: имя хоста стоит перед действием.

## Инициализация и конфигурация

| Команда | Что делает |
|---|---|
| `starry init ./fleet` | Создаёт `starry` и `hosts.yml`; альтернатива — `--init-dir ./fleet`. `--force` перезаписывает эти файлы. |
| `starry config show --format json` | Выводит собранное дерево. Форматы `yaml` и `json`; алиас `dump`. |
| `starry config validate` | Проверяет YAML, ссылки и схему Starry. |
| `starry config get services.web --format yaml` | Читает поддерево по точечному пути; `--format json` полезен для скриптов. |
| `starry config set services.web.image nginx:alpine` | Задаёт значение как YAML. `--raw` сохраняет значение строкой. |
| `starry config copy services.web services.web-copy` | Копирует поддерево. Проверьте конфликты портов и размещение копии перед применением. |
| `starry config rm services.web-copy` | Удаляет локальный ключ или файл; алиас `delete`. |
| `starry config export -o ../fleet.bundle` | Упаковывает конфигурацию. Без `-o` выводит бандл в stdout. |
| `starry config import ../fleet.bundle` | Распаковывает бандл из файла, Base64-строки или stdin (`-`). `--overwrite` разрешает перезапись. |

Подробности дерева и ссылок в [гайде по конфигурации](configuration.md).

## Хосты и секреты

| Команда | Что делает |
|---|---|
| `starry hosts ls --no-stats` | Показывает инвентарь. Без флага опрашивает по SSH. Алиас `list`; `hosts` тоже выводит список. |
| `starry hosts add app --non-interactive --address app.example.invalid --login deploy --key-file PATH` | Записывает хост. Требуется `STARRY_MASTER_KEY`. Альтернативы `--key-file` — `--key` и `--password`; `--port` меняет SSH-порт. |
| `starry hosts add` | Интерактивная запись хоста. `--bootstrap --user NAME` создаёт SSH-пользователя с passwordless sudo. `--new-password` используется для смены временного пароля при bootstrap. |
| `starry hosts rm app` | Удаляет запись из конфигурации; алиас `delete`. |
| `starry secret keygen` | Печатает новый мастер-ключ. Сохраните его вне Git. |
| `starry secret set DB_PASSWORD "$DB_PASSWORD"` | Сохраняет зашифрованное значение. Допускает `--master-key` вместо переменной окружения. |
| `starry secret get DB_PASSWORD` | Печатает открытый текст. Допускает `--master-key`. |
| `starry secret ls` | Перечисляет имена секретов; алиас `list`. |

См. [хосты и SSH](hosts-and-ssh.md) и [секреты](secrets.md).

## Docker

| Команда | Что делает |
|---|---|
| `starry docker discover app` | Показывает найденные на хосте контейнеры и их ID. |
| `starry docker import app --container legacy-web` | Печатает YAML выбранного контейнера. Без фильтра выводит всё найденное. Для сохранения используйте `--write` с явным выбором. |
| `starry docker adopt app legacy-web --project imported` | Записывает соответствие сервису без перезапуска. `--container NAME` задаёт отличающееся имя исходного контейнера. |
| `starry docker render app` | Печатает Compose для хоста. |
| `starry docker plan app --project demo` | Показывает действия и токен. |
| `starry docker apply app --project demo --expect-plan PLAN_TOKEN` | Проверяет токен и применяет конфигурацию. |
| `starry docker up app --project demo` | Запускает Compose напрямую. |
| `starry docker install-agent app --project demo --interval 60` | Устанавливает удалённую периодическую сверку. |
| `starry docker agent app --project demo --once` | Выполняет один проход сверки на текущей машине. Без `--once` работает циклом; интервал задаёт `--interval`. |

Проект по умолчанию — `starry`, период сверки — 60 секунд. Флаги `--replace-adopted SERVICE` и `--sync-agent` доступны у `plan` и `apply` и используются отдельно друг от друга. Та же операция должна быть указана при планировании и применении. См. [гайд по Docker](docker.md).

## Серверный агент

| Команда | Что делает |
|---|---|
| `starry agent info` | Показывает, встроен ли бинарник агента. |
| `starry agent deploy app --agent-bin PATH` | Устанавливает Linux-агент. Если пропустить `--agent-bin`, берёт встроенный бинарник. `--all` выбирает все хосты, `--no-service` ограничивает операцию загрузкой, `--remote-path` меняет путь установки. |
| `starry agent remote-status app --capabilities` | Запрашивает возможности удалённого агента по SSH. Без флага запрашивает состояние. |
| `starry agent status --format json` | Показывает локальный снимок. Допускает формат `text`. |
| `starry agent run --interval 15` | Печатает локальные снимки в цикле. |

Отдельный Linux-бинарник `starry-agent` имеет собственную справку. Команды `status` и `run` читают локальное состояние. `serve [--socket PATH]` поднимает Unix socket, `request {status|capabilities} [--socket PATH]` опрашивает его. `proxy-tcp --bind ADDR:PORT --upstream ADDR:PORT` и `proxy-udp` с такими же флагами запускают один слушатель Rama. Для установки слушателей из YAML используйте `network proxy-up`. См. [гайд по агентам](agent.md).

## Сеть

| Команда | Что делает |
|---|---|
| `starry network key app` | Создаёт ключ на хосте при необходимости и печатает публичную часть. |
| `starry network render app` | Печатает конфигурацию WireGuard без приватного ключа. |
| `starry network up app` | Применяет конфигурацию WireGuard на хосте. |
| `starry network private-up app` | Создаёт маршрутизируемую Docker-сеть и обновляет приватные DNS-записи. |
| `starry network proxy-up edge` | Устанавливает службы Rama из `network.ingress`. |
| `starry network firewall edge --apply` | Применяет таблицу nftables с подтверждением. Без флага печатает правила. |
| `starry mesh init --public edge,app` | Заполняет прежнюю секцию `hosts.NAME.wg`. Допускает повторные `--public` и `--master-key`. |
| `starry mesh ls` | Перечисляет узлы старой схемы; алиас `list`. |
| `starry mesh show app` | Рендерит WireGuard из `hosts.NAME.wg`. `--raw` раскрывает приватный ключ; для расшифровки доступен `--master-key`. |

Для нового кластера используйте [`network`](networking.md). Команды [`mesh`](mesh.md) пригодятся для просмотра конфигурации старого формата.

## Бэкапы и GitOps

| Команда | Что делает |
|---|---|
| `starry backup app list` | Выводит ID архивов на хосте. |
| `starry backup app run web-data` | Копирует именованный том, если его не используют работающие контейнеры. |
| `starry backup app verify BACKUP_ID` | Проверяет контрольную сумму и архив. |
| `starry backup app restore BACKUP_ID web-data-restored` | Восстанавливает архив в новый том. |
| `bash scripts/apply-revision.sh STARRY CONFIG_REPO SHA app demo --sync-agent` | Применяет подтверждённую токеном Git-ревизию. Уберите необязательный `--sync-agent` для проекта без установленного Compose-агента. |

Примеры восстановления, возврата к предыдущему коммиту и диагностики в [руководстве по эксплуатации](operations.md).

## PostgreSQL

| Команда | Что делает |
|---|---|
| `starry db up app` | Готовит PostgreSQL app и объявленные для экземпляра базы, роли и расширения. |
| `starry db connect app orders` | Открывает читающий сеанс psql по SSH. `--command SQL` выполняет запрос и выходит. |
| `starry db export app orders ./orders.dump` | Создаёт новый локальный архив базы. |
| `starry db restore app orders ./orders.dump` | Восстанавливает архив в пустую управляемую базу. |
| `starry db migrate api --from app --project demo` | Показывает план переноса к экземпляру из YAML. `--expect-plan PLAN_TOKEN` подтверждает перенос. |

Больше примеров в [гайде по PostgreSQL](postgres.md).
