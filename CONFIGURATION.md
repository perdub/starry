# Конфигурация Starry

Храните конфигурацию в отдельной директории и передавайте её через `starry -c DIR`. В корне должен быть ровно один файл `starry`, `starry.yml` или `starry.yaml` с YAML-словарём. Остальные YAML-файлы становятся поддеревьями по имени файла без расширения. Поддиректории задают вложенные пути. Обычные файлы читаются как текст, а скрытые пропускаются. Например, `hosts.yml` начинается с имени хоста, без дополнительного ключа `hosts`.

Скопируйте [starry.example.yaml](starry.example.yaml) как `starry.yaml` в отдельную директорию. Замените демонстрационные значения перед подключением к серверу. Проверьте конфигурацию через `starry -c DIR config validate`.

Для первого запуска используйте [пошаговый гайд](docs/quickstart.md). Команды для редактирования дерева и развёртывания описаны в [справочнике CLI](docs/cli.md).

## Корневые поля

| Поле | Тип | Назначение |
|---|---|---|
| `hosts` | Словарь хостов | SSH-адреса и учётные данные. |
| `services` | Словарь сервисов | Compose-поля и размещение на хостах. |
| `volumes` | Словарь Compose | Объявления именованных томов. Применяется только к хостам, где том используется. |
| `configs` | Словарь Compose | Текстовые конфиги сервисов, в том числе `content`. |
| `enc` | Словарь зашифрованных значений | Именованные секреты для ссылок `"!enc.NAME"`. |
| `network` | Словарь | Сетка `mesh`, входящие маршруты `ingress` и правила `firewall`. |
| `postgres` | Словарь | Именованные экземпляры PostgreSQL и переопределение образа локального экземпляра. |

## Хосты и размещение

`hosts.NAME.address` задаёт IP или DNS-имя для SSH. В `ssh` укажите `login`, необязательный `port` (22 по умолчанию) и ровно одно из `key` и `password`. Для Docker, сети и резервных копий используйте ключ. Путь к ключу может быть абсолютным или относительным к директории конфигурации. Часть операций требует root или `sudo -n`. Старое поле `hosts.NAME.wg` используется командами `starry mesh` для генерации WireGuard-конфигурации. Удалённое применение через `starry network` читает `network.mesh`.

Каждый `services.NAME` требует `image` и `x-starry.hosts` со списком существующих хостов. Описывайте сервис один раз, даже если он работает на нескольких машинах. Из формата `services.HOST.NAME` перенесите сервис на один уровень вверх и добавьте прежний хост в `x-starry.hosts`. Остальные поля, например `ports`, `volumes`, `configs`, `environment` и `healthcheck`, проверяются Docker Compose.

Необязательное `x-starry.mesh_port: {port: 8000, target: 80}` публикует TCP-порт только на адресе WireGuard хоста. Имя для других контейнеров в сетке имеет вид `SERVICE.HOST.starry`. Оно добавляется в настройки контейнера при применении соответствующей конфигурации.

## Порты, тома и файлы

```yaml
services:
  web:
    image: nginx:alpine
    x-starry:
      hosts: [app]
    ports:
      - "127.0.0.1:8080:80"
    volumes:
      - web-data:/var/cache/nginx
      - type: bind
        source: /srv/web/public
        target: /usr/share/nginx/html
        read_only: true
    configs:
      - source: nginx
        target: /etc/nginx/conf.d/default.conf
volumes:
  web-data:
    external: true
configs:
  nginx:
    content: |
      server {
        listen 80;
        root /usr/share/nginx/html;
      }
```

`ports` привязывает порт на хосте, где размещён контейнер. Для приёма соединений на другом хосте объявите `mesh_port` у приложения и правило `network.ingress` на входном хосте. Bind mount ссылается на путь в файловой системе удалённого Docker-хоста. Именованный том с `{}` создаётся Compose в рамках проекта. С `external: true` Compose использует существующий том хоста, в данном примере `web-data`.

Чтобы хранить конфиг отдельным файлом, перенесите содержимое `configs.nginx.content` в `configs/nginx/content` и уберите одноимённый ключ из корневого файла. Посмотреть сгенерированный Compose для конкретной машины можно через `starry -c DIR docker render app`.

## WireGuard и входящие маршруты

```yaml
network:
  mesh:
    app:
      address: fd77::2
      endpoint: "app.example.invalid:51820"
      listen_port: 51820
      public_key: <public-key>
    edge:
      address: fd77::1
      endpoint: "edge.example.invalid:51820"
      listen_port: 51820
      public_key: <public-key>
  ingress:
    edge:
      bind: 192.0.2.10
      internal_tls: false
      https:
        web.example.invalid: app.web
      tcp:
        8080: app.web
      rama_tcp:
        8081: app.web
      rama_udp:
        5353: app.dns
```

`mesh` и `ingress` индексируются по имени хоста. `address` принимает IPv4 или IPv6. Поле `ipv6` добавляет второй адрес и маршруты для IPv6. Публикация `mesh_port` и имена `SERVICE.HOST.starry` используют основной `address`. `endpoint` задаётся как `host:port`, а для IPv6-литерала как `[address]:port`. Оба хоста должны быть объявлены в `hosts`. Назначение ingress имеет формат `HOST.SERVICE`, а сервис должен размещаться на этом хосте и иметь `mesh_port`. Для публикации укажите `bind` явно. Текущие шлюзы используют Caddy для HTTPS и HAProxy для TCP. `internal_tls: true` включает локальную CA Caddy для стенда.

`rama_tcp` и `rama_udp` задают маршруты для отдельных служб Rama. Сервис назначения UDP, например `app.dns`, объявите с `x-starry.mesh_port.protocol: udp`. По умолчанию протокол `mesh_port` — `tcp`. После установки Linux-агента и применения WireGuard выполните `starry -c DIR network proxy-up edge`. На хосте требуется systemd. Один TCP-порт нельзя выделить двум провайдерам. HTTPS и сертификаты остаются в Caddy.

При применении WireGuard на хосте с systemd Starry ставит таймер восстановления предыдущей конфигурации. Второй SSH-запрос подтверждает изменение и отменяет таймер. При потере SSH таймер остаётся активным.

Для публичного HTTPS Caddy использует ACME HTTP-01. DNS домена должен указывать на выбранный адрес, а TCP 80 и 443 должны быть доступны и свободны там.

### Фильтрация входящих портов хоста

```yaml
network:
  firewall:
    edge:
      tcp:
        8081: ["127.0.0.0/8", "2001:db8:20::/64"]
      udp:
        8082: ["192.0.2.0/24"]
```

`starry -c DIR network firewall edge` показывает сгенерированные правила nftables. Флаг `--apply` применяет их на Linux с systemd и запускает таймер отката до подтверждения по SSH. Правила ограничивают источник только для перечисленных входных портов хоста и хранятся в таблице `inet starry_guard`. Они не управляют цепочкой пересылки Docker и пока не восстанавливаются автоматически после перезагрузки.

## Секреты и файлы

Используйте `starry secret keygen`, задайте `STARRY_MASTER_KEY` вне Git и записывайте секреты через `starry secret set`. Ссылка `"!enc.DB_PASSWORD"` указывает на `enc.DB_PASSWORD`. Значения для Compose расшифровываются при исполнении. `hosts add` шифрует сохраняемые SSH-данные.

## Импорт и применение

Просмотрите контейнеры через `docker discover`, затем выберите имена через `docker import HOST --write --container NAME`. Импорт сохраняет существующие поля с совпадающими значениями и отклоняет несовместимые объявления. Проверьте пропущенные переменные окружения и имена томов. `docker adopt HOST SERVICE` сохраняет ID без перезапуска.

Сначала запустите `docker plan HOST`, затем `docker apply HOST --expect-plan TOKEN`. Для замены принятого контейнера добавьте `--replace-adopted SERVICE` к обеим командам. В этот момент возможна остановка сервиса. После успешной замены старый контейнер сохраняется с отключённым автоматическим запуском. Если создание или проверка готовности нового контейнера завершатся ошибкой, Starry пытается восстановить прежнюю политику перезапуска и состояние исходного контейнера. Для проекта с принятыми контейнерами команды планирования и применения используют root или `sudo -n`.

После явной замены всех принятых контейнеров проекта подключите периодическую сверку через `docker install-agent HOST --project PROJECT`. Агент будет сверять Compose-сервисы, обновлять образы и восстанавливать удалённые контейнеры проекта. До замены применение поднимает остановленный исходный контейнер с тем же ID.

Для применения зафиксированной конфигурации используйте `bash scripts/apply-revision.sh PATH_TO_STARRY CONFIG_REPO REVISION HOST PROJECT`. Скрипт извлекает выбранный коммит, валидирует его, получает план и применяет соответствующий токен. Для проекта с установленным Compose-агентом добавьте `--sync-agent`. Применение и периодическая сверка используют одну блокировку. Агент получает новый манифест после проверки готовности, а при сбое Starry пытается восстановить прежний. Если агент установлен старой версией Starry, сначала обновите его через `docker install-agent`. Используйте абсолютные пути к SSH-ключам за пределами Git. Возврат к предыдущему коммиту выполняется тем же скриптом с его SHA.

## IPv6 контейнеров и PostgreSQL

| Поле | Тип и назначение |
|---|---|
| `network.mesh.HOST.container_prefix` | Необязательный, уникальный выровненный ULA-префикс `fd…/48`. Включает сеть Starry для сервисов этого хоста. |
| `postgres.instances.INSTANCE.host` | Хост экземпляра, у которого задан `container_prefix`. Имя записи, равное хосту, задаёт его экземпляр по умолчанию. |
| `postgres.instances.INSTANCE.image` | Образ PostgreSQL. По умолчанию `postgres:17-bookworm`. |
| `services.SERVICE.x-starry.database.instance` | `local` или имя экземпляра. По умолчанию `local`. |
| `services.SERVICE.x-starry.database.name` | Имя базы, отдельное для сервиса в пределах экземпляра. |
| `services.SERVICE.x-starry.database.user` | Роль приложения, отдельная для сервиса в пределах экземпляра. |
| `services.SERVICE.x-starry.database.password` | Ссылка на зашифрованный секрет в `enc`. |
| `services.SERVICE.x-starry.database.extensions` | Список расширений. Без поля Starry включает `pg_trgm`, `citext`, `pgcrypto`. |
| `services.SERVICE.x-starry.database.connection.format` | `uri`, `npgsql` или `spring-boot`. По умолчанию `uri`. |
| `services.SERVICE.x-starry.database.connection.variable` | Необязательное имя переменной для `uri` и `npgsql`. |

После `network up` примените `network private-up HOST`, затем подготовьте PostgreSQL через `db up INSTANCE`. Имена `db` и `database` внутри контейнера относятся к выбранному экземпляру. Подробный пример, экспорт и миграция есть в [гайде по PostgreSQL](docs/postgres.md).
