# PostgreSQL для сервисов Starry

Starry готовит отдельную базу и роль для каждого привязанного сервиса. По умолчанию приложение пользуется PostgreSQL своего хоста. Несколько приложений на одном хосте могут делить экземпляр и используют отдельные базы. Чтобы оставить данные на прежнем хосте при переносе приложения, укажите именованный экземпляр в YAML.

## 1. Подготовьте приватную сеть

На обоих Docker-хостах нужен Docker Engine с поддержкой IPv6-only bridge и gateway modes, WireGuard, nftables и включённая маршрутизация IPv6. Для автоматической загрузки правил фильтрации при перезапуске используйте systemd. Для PostgreSQL также нужен OpenSSL на сервере. Сначала настройте хосты и [WireGuard](networking.md). В каждой записи `network.mesh` добавьте свой непересекающийся ULA-префикс:

```yaml
network:
  mesh:
    app:
      address: 10.77.0.2
      endpoint: app.example.invalid:51820
      listen_port: 51820
      public_key: "APP_PUBLIC_KEY"
      container_prefix: "fd80:1:2::/48"
```

Для второго хоста укажите другие endpoint, ключ и префикс, например `fd80:1:1::/48`. Starry выделяет из префикса Docker-сеть `/64` и стабильные IPv6-адреса контейнеров. PostgreSQL использует эту сеть без публикации порта на хосте.

```bash
starry -c ./fleet network up app
starry -c ./fleet network private-up app
```

Повторите для всех участвующих хостов. После изменения размещения сервисов или привязки базы обновите записи через `network private-up HOST`. Для `db migrate` обновление выполняет сама команда при переключении приложения.

## 2. Объявите базу

В уже инициализированном каталоге [создайте мастер-ключ](secrets.md) и сохраните пароль отдельным секретом.

```bash
starry -c ./fleet secret set ORDERS_PASSWORD "$ORDERS_PASSWORD"
```

Пример локального PostgreSQL для приложения `api`:

```yaml
services:
  api:
    image: registry.example.invalid/orders-api:1.0
    x-starry:
      hosts: [app]
      database:
        name: orders
        user: orders_app
        password: "!enc.ORDERS_PASSWORD"
```

В YAML можно переопределить образ для экземпляра по умолчанию. Запись в `postgres.instances` с именем хоста настраивает его локальный экземпляр. Для отдельного именованного экземпляра используйте имя, отличное от имён хостов. Образ должен быть совместим с точкой входа официального PostgreSQL и содержать необходимые расширения. Существующий экземпляр на другом образе требует отдельной процедуры обновления.

```yaml
postgres:
  instances:
    app:
      host: app
      image: postgres:17-bookworm
    orders-pg:
      host: app
      image: postgres:17-bookworm
```

Чтобы использовать экземпляр `orders-pg` с другого хоста, задайте `instance: orders-pg` в YAML приложения и обновите приватный DNS на этом хосте. Без `instance` или с `instance: local` выбирается экземпляр хоста приложения. `db` и `database` разрешаются через домен поиска, добавленный в этот контейнер.

Starry по умолчанию включает `pg_trgm`, `citext` и `pgcrypto`. Поле `extensions` заменяет этот список, `extensions: []` оставляет базу без дополнительных расширений. Удаление расширения из YAML сохраняет уже установленное расширение и его данные.

## 3. Примените и подключитесь

```bash
starry -c ./fleet config validate
starry -c ./fleet network private-up app
starry -c ./fleet db up app
starry -c ./fleet docker plan app --project demo
starry -c ./fleet docker apply app --project demo --expect-plan PLAN_TOKEN
```

Подставьте токен плана. `db up` принимает имя экземпляра. Для примера выше с `instance: orders-pg` используйте `db up orders-pg`. При повторном запуске существующие данные сохраняются. Starry передаёт публичный сертификат CA с SSH-хоста базы и монтирует его в приложение для проверки TLS.

| `connection.format` | Переменные |
|---|---|
| `uri` | `DatabaseConnection` с URI PostgreSQL. |
| `npgsql` | `ConnectionStrings__DefaultConnection` со строкой Npgsql для .NET. |
| `spring-boot` | `SPRING_DATASOURCE_URL`, `SPRING_DATASOURCE_USERNAME`, `SPRING_DATASOURCE_PASSWORD`. |

У форматов `uri` и `npgsql` имя можно задать через `connection.variable`. Строка подключения строится с проверкой доверенного сертификата и имени сервера.

Ручной доступ на чтение выполняется по SSH:

```bash
starry -c ./fleet db connect app orders
starry -c ./fleet db connect app orders --command 'SELECT current_database()'
```

## 4. Экспорт и миграция

```bash
starry -c ./fleet db export app orders ./orders.dump
starry -c ./fleet db restore orders-pg orders ./orders.dump
```

Для команды `restore` нужна пустая управляемая база с уже подготовленной ролью и расширениями. Храните архив вне каталога конфигурации. Он содержит данные приложения.

Для миграции подготовьте в YAML новую привязку приложения, разместив целевой экземпляр на нужном хосте. Само приложение пока оставьте на прежнем месте:

```bash
starry -c ./fleet db migrate api --from app --project demo
starry -c ./fleet db migrate api --from app --project demo --expect-plan PLAN_TOKEN
```

План показывает источник, цель и сервис, запись которого будет остановлена. Перед подтверждением остановите внешних писателей. Starry приостанавливает сверку совместимого systemd-агента, останавливает выбранный сервис, завершает соединения с источником, переносит БД и запускает приложение с новой привязкой. При сбое до переключения исходное приложение восстанавливается. Если сбой произошёл после возможной записи на цели, оба набора данных сохраняются, исходная роль остаётся заблокированной. Устраните сбой по новой конфигурации, сохраняя актуальные записи на цели.

Том базы и исходный контейнер хранятся независимо от YAML приложения. Для перемещения только контейнера оставьте привязку к прежней БД и сделайте обычный `docker plan/apply` на новом хосте.
