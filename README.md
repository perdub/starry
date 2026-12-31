# Starry

Перезапуск **Starry** с нуля на Rust: директория как YAML-дерево конфигурации, ссылки `!путь.к.узлу`, шифрование секретов `AES-256-GCM + AAD`, управление хостами по SSH, WireGuard-меш (`starry0`) и встроенный серверный агент `starry-agent`.

## Документация (вики)

Подробные гайды по всем возможностям лежат в **[docs/README.md](docs/README.md)**:

- [Установка (Linux, Windows, NuGet `starrycli`, сборка)](docs/installation.md)
- [Конфигурация, `!`-ссылки, `export`/`import`](docs/configuration.md)
- [Актуальная YAML-схема](CONFIGURATION.md) и [пример](starry.example.yaml)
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

## Сервисы Docker

Добавьте в каталог конфигурации файл `starry.yaml`:

```yaml
hosts:
  bocchi:
    address: 198.51.100.10
    ssh:
      login: deploy
      key: /home/alice/.ssh/starry

services:
  web:
    image: nginx:alpine
    x-starry:
      hosts: [bocchi]
    restart: unless-stopped
    ports:
      - "8080:80"
    volumes:
      - /srv/web/html:/usr/share/nginx/html:ro
      - web-data:/var/cache/nginx

volumes:
  web-data: {}
```

Файл из репозитория можно передать как Compose config. Например, положите
текст конфигурации Nginx в `cfg/configs/nginx/content`. Starry смонтирует его
в дерево как `configs.nginx.content`. В сервис добавьте:

```yaml
configs:
  - source: nginx
    target: /etc/nginx/conf.d/default.conf
```

Compose на VPS должен поддерживать `configs.content` (2.23.1 или новее).

Для запуска укажите в `ssh.key` абсолютный путь к локальному файлу ключа
или путь относительно каталога конфигурации. Docker Engine и Docker Compose
должны уже работать на VPS, пользователь SSH должен иметь доступ к Docker,
а ключ сервера должен быть известен локальному OpenSSH.
Для `hosts add` задайте `STARRY_MASTER_KEY` в окружении. Команда шифрует
SSH-пароль или приватный ключ перед сохранением. Открытые секреты в старых
конфигах нужно перенести отдельно.

```bash
starry -c ./cfg config validate
starry docker render bocchi ./cfg
starry docker plan bocchi ./cfg
starry docker apply bocchi ./cfg --expect-plan <токен>
```

`render` выводит Compose YAML для выбранного хоста. `plan` показывает,
что требуется создать или сверить, и выдаёт токен. `apply` сверяет токен
с текущей конфигурацией и контейнерами, затем запускает Compose через SSH.
После успешной проверки готовности сохраняется копия применённого Compose.
При отказе следующего запуска Starry пытается применить последнюю рабочую
копию. Это не восстанавливает содержимое томов.
Для прямого применения остаётся команда `docker up`. Starry берёт сервисы из
общего раздела `services` по списку `x-starry.hosts` и передаёт их поля Compose.
При переносе старого конфига поднимите сервис на один уровень и внесите
прежнее имя хоста в `x-starry.hosts`. Именованные тома
локальны для VPS. Для файловых монтирований указывайте абсолютные пути на VPS.
Если на одном VPS несколько независимых конфигураций, задайте каждой своё
имя через `docker up --project <имя>`.

### Импорт с существующего VPS

`starry docker discover bocchi ./cfg` показывает имена и ID контейнеров.
`starry docker import bocchi ./cfg` читает контейнеры через SSH и показывает YAML.
С `--write --container legacy` он добавляет только выбранный контейнер в локальную конфигурацию и сообщает о конфликте
с существующими значениями. Импорт переносит образы, команды, параметры запуска,
опубликованные порты и обычные монтирования. Переменные окружения опускаются.
Проверьте параметры запуска на наличие секретов перед сохранением в Git. Сети и
специальные параметры Docker требуют ручной настройки.

Существующие именованные тома объявляются как `external`. Чтобы передать
контейнер `legacy` одноимённому сервису, выполните
`starry docker adopt bocchi legacy ./cfg`. Команда проверяет порты и тома
и сохраняет текущий ID контейнера в локальном реестре VPS. Контейнер продолжает
работать. Для такого проекта используйте `docker plan` и `docker apply`.
Чтобы заменить принятый контейнер, укажите `--replace-adopted SERVICE` при
планировании и применении. Прежний контейнер сохраняется после успешной замены.

### Локальные бэкапы томов

Остановите контейнеры, использующие том. Создайте копию, проверьте её и
восстановите в новый том:

```bash
starry -c ./cfg backup bocchi run web-data
starry -c ./cfg backup bocchi list
starry -c ./cfg backup bocchi verify <ID>
starry -c ./cfg backup bocchi restore <ID> web-data-restored
```

Архивы хранятся на VPS в `/var/lib/starry/backups`. Для базы данных
копия требует штатной остановки сервиса. Онлайн-дамп и удалённое
хранилище пока не реализованы.

### Агент Docker

Отдельный системный агент принимает запросы на локальном Unix socket.
`starry -c ./cfg agent deploy bocchi --agent-bin ./starry-agent` устанавливает
Linux-бинарник для платформы VPS. `starry -c ./cfg agent remote-status bocchi`
запрашивает состояние по SSH. Опция `--capabilities` показывает версию
протокола и доступные операции.

Запустите `starry docker install-agent bocchi ./cfg --interval 60` с машины,
где лежит конфигурация. Команда передаёт на VPS только его Compose-файл и
устанавливает службу через systemd или OpenRC. Для установки подключайтесь
как root или используйте пользователя с доступом к `sudo -n`.
Повторный запуск обновляет конфигурацию агента.

Используйте то же имя проекта, что и при первом `docker up`. Агент
периодически подтягивает образы и применяет Compose. Если реестр недоступен,
он пробует восстановить сервисы из локальных образов. На VPS с локальной
копией дерева агент можно запустить в foreground через `starry docker agent`,
либо выполнить один проход через `--once`.

Чтобы использовать существующее описание как основу, скопируйте поддерево
и измените нужные поля. Копия независима от исходного дерева:

```bash
starry -c ./cfg config copy services.web services.preview
starry -c ./cfg config set services.preview.ports '["8081:80"]'
starry -c ./cfg config set services.preview.volumes '[]'
```

### WireGuard и входящий трафик

Подготовьте WireGuard и `wg-quick` на каждом VPS, разрешите входящий UDP на
порту WireGuard и настройте `sudo -n`. Команда `starry network key <хост> ./cfg`
создаёт ключ на VPS и показывает публичную часть. Добавьте публичные ключи и
адреса в `cfg/network.yaml`:

```yaml
mesh:
  edge:
    address: 10.77.0.1
    endpoint: "198.51.100.10:51820"
    listen_port: 51820
    public_key: <публичный ключ edge>
  app:
    address: 10.77.0.2
    endpoint: "198.51.100.11:51820"
    listen_port: 51820
    public_key: <публичный ключ app>
ingress:
  edge:
    bind: 198.51.100.10
    https:
      a.example.com: app.web
    tcp:
      8080: app.web
```

В этом примере `services.web.x-starry` содержит `hosts: [app]` и
`mesh_port: {port: 8000, target: 80}`.
Compose публикует порт 8000 только на WireGuard-адресе. Контейнеры на узлах
сети получают имя `web.app.starry` через записи в `/etc/hosts`. Если меняются
имена или адреса, повторно примените Compose на узлах.

Сначала выполните `starry network up <хост> ./cfg` на каждом VPS, затем
`starry docker up` на `app` и `edge`. Starry запускает Caddy для HTTPS и
HAProxy для TCP. Для публичного HTTPS направьте DNS домена на `edge` и
откройте TCP 80 и 443. Для закрытого стенда можно задать
`network.ingress.edge.internal_tls: true` и доверить клиенту корневой
сертификат Caddy.
