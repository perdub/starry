# Сервисы Docker, тома и импорт

Примеры используют каталог `./fleet` и хост `app` из [быстрого старта](quickstart.md). Перед применением проверяйте проект и хост. Указанный проект используется для поиска и запуска контейнеров Compose.

## Посмотреть и применить изменения

```bash
starry -c ./fleet docker render app
starry -c ./fleet docker plan app --project demo
starry -c ./fleet docker apply app --project demo --expect-plan PLAN_TOKEN
```

`render` строит Compose из YAML для одного хоста. `plan` читает состояние Docker и выводит действия `create`, `unchanged`, `reconcile`, `adopted` или `replace-adopted`. В токен входят целевая конфигурация и наблюдаемое состояние. При изменении любого из них получите свежий план.

`apply` ждёт готовности. Для обычного Compose-проекта при сбое Starry пытается вернуть последний успешный манифест, если он сохранён. Добавьте `healthcheck` в YAML, если готовность нужно определять отдельной проверкой. Для уже установленного Compose-агента передавайте `--sync-agent` в `plan` и `apply`, чтобы сверка получила тот же манифест.

```bash
starry -c ./fleet docker up app --project demo
```

`up` запускает Compose напрямую, без токена плана. Используйте `apply` для проектов с принятыми контейнерами и изменения конфигурации работающего сервиса. Удаление сервиса из YAML само по себе не очищает старый контейнер: проверьте список контейнеров проекта отдельно.

## Тома, папки и порты

Укажите эти поля у `services.web`, сохранив `image` и `x-starry.hosts`:

```yaml
volumes:
  - web-data:/var/cache/nginx
  - type: bind
    source: /srv/web/public
    target: /usr/share/nginx/html
    read_only: true
ports:
  - "127.0.0.1:8080:80"
```

Объявите `volumes: {web-data: {}}` в корне для тома проекта. Укажите `external: true`, если том `web-data` уже существует на Docker-хосте. Bind mount читает папку `/srv/web/public` на удалённом хосте. Для монтирования текста используйте Compose с поддержкой `configs.content` и пример из [YAML-схемы](../CONFIGURATION.md#порты-тома-и-файлы). Размещение приложения на одном хосте и слушателя на другом описано в [сетевом гайде](networking.md).

## Импортировать выбранные контейнеры

```bash
starry -c ./fleet docker discover app
starry -c ./fleet docker import app
starry -c ./fleet docker import app --container legacy-web
starry -c ./fleet docker import app --write --container legacy-web --container legacy-worker
starry -c ./fleet config validate
```

`discover` показывает инвентарь. `import` без фильтра печатает YAML по обнаруженным контейнерам. Для записи `--write` укажите каждый контейнер отдельным `--container`. Импорт добавляет YAML в локальную конфигурацию. Перед применением проверьте образ, команду, порты и тома. Значения переменных окружения пропускаются. Существующие поля с совпадающими значениями сохраняются, конфликтующие нужно согласовать вручную.

## Принять и затем при необходимости заменить

Сначала импортируйте сервис. Оставьте исходные порты и монтирования, а существующие именованные тома объявите внешними. Выберите отдельный проект, если на нём ещё не настроена периодическая сверка:

```bash
starry -c ./fleet docker adopt app legacy-web --project imported
starry -c ./fleet docker plan app --project imported
starry -c ./fleet docker apply app --project imported --expect-plan PLAN_TOKEN
```

При другом имени контейнера добавьте к `adopt` флаг `--container ORIGINAL_NAME`. Принятие записывает ID и сохраняет текущее состояние. Обычный `apply` оставит работающий контейнер на месте или запустит остановленный контейнер с тем же ID. Команды для принятого проекта требуют root или `sudo -n`.

Для переноса на Compose запланируйте явную замену. Процесс останавливает исходный контейнер, поэтому выберите подходящее окно. Состояние из записываемого слоя самого контейнера в новый экземпляр не переносится. Заранее проверьте, что важные данные лежат в подключённых томах.

```bash
starry -c ./fleet docker plan app --project imported --replace-adopted legacy-web
starry -c ./fleet docker apply app --project imported --replace-adopted legacy-web --expect-plan PLAN_TOKEN
```

При успешной замене исходный контейнер останется остановленным с отключённым автозапуском. При сбое Starry пытается вернуть исходную политику перезапуска и запустить ранее работающий контейнер. После замены всех принятых контейнеров проекта можно [включить периодическую сверку](agent.md#периодическая-сверка-docker). Если исходный контейнер удалён до замены, восстановление через его ID уже невозможно.
