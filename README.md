# Starry

**Starry** управляет Docker-сервисами на нескольких Linux-хостах из одной
директории с YAML-конфигурацией. Он применяет Compose через SSH, подхватывает
существующие контейнеры, поддерживает сервисы агентом и связывает хосты
через WireGuard. TCP и HTTPS можно принимать на выделенном входном узле.

## Как устроена папка конфигурации

- В корне должен лежать файл `starry` (или `starry.yml` / `starry.yaml`) с базовым YAML-словарём.
- Любая подпапка рекурсивно монтируется как вложенный YAML-словарь под своим именем.
- Файлы `*.yml` / `*.yaml` парсятся как YAML и монтируются под именем без расширения (словари глубоко объединяются).
- Остальные файлы (например `hosts`, `key`, `nginx.conf`) читаются как UTF-8 текст и монтируются как строковый блок под полным именем файла.
- Скрытые файлы и папки (начинающиеся с `.`) игнорируются.

### Пример `starry`

```yaml
hosts:
  bocchi:
    address: 198.51.100.10
    ssh:
      login: root
      port: 22
      password: secret
  nijika:
    address: 198.51.100.11
    ssh:
      login: admin
      port: 2222
      key: |
        -----BEGIN OPENSSH PRIVATE KEY-----
        ...
```

То же самое можно разложить по файлам, например `hosts/ryo.yml` + файл `hosts/ryo/ssh/key` (его содержимое автоматически попадёт в `hosts.ryo.ssh.key`).

## Команды

```bash
# Работа с деревом конфигурации
starry config show [path] [--format yaml|json]   # собрать и вывести дерево (алиас: dump)
starry config validate [path]                    # проверить YAML-дерево и схему хостов
starry config get <key> [path] [--format ...]    # получить значение по ключу
starry config set <key> <value> [path] [--raw]   # записать значение в конфигурацию
starry config rm <key> [path]                    # удалить ключ или смонтированный файл

# Работа с хостами
starry hosts [ls] [path]                         # список хостов (без раскрытия секретов)
starry hosts add <name> --address <addr> --login <user> [--port 22] (--password <p> | --key <k> | --key-file <f>) [path]
starry hosts rm <name> [path]                    # удалить хост

# Справка по любой группе или команде
starry --help
starry help config
starry help hosts add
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
  bocchi:
    web:
      image: nginx:alpine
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

```bash
starry config validate ./cfg
starry docker render bocchi ./cfg
starry docker up bocchi ./cfg
```

`render` выводит Compose YAML для выбранного хоста. `up` передаёт этот YAML
по SSH в удалённый `docker compose up -d`. Starry берёт сервисы из
`services.<хост>.<сервис>` и передаёт их поля Compose. Именованные тома
локальны для VPS. Для файловых монтирований указывайте абсолютные пути на VPS.
Если на одном VPS несколько независимых конфигураций, задайте каждой своё
имя через `docker up --project <имя>`.

### Импорт с существующего VPS

`starry docker import bocchi ./cfg` читает контейнеры через SSH и показывает YAML.
С `--write` он добавляет YAML в локальную конфигурацию и сообщает о конфликте
с существующими значениями. Импорт переносит образы, команды, параметры запуска,
окружение, опубликованные порты и обычные монтирования. Проверьте конфиг перед
сохранением в Git: значения окружения могут содержать секреты. Сети и
специальные параметры Docker требуют ручной настройки.

Существующие именованные тома объявляются как `external`. Чтобы передать
контейнер `legacy` одноимённому сервису, выполните
`starry docker adopt bocchi legacy ./cfg`. Команда проверяет порты и тома,
заранее загружает образ и на время передачи останавливает исходный контейнер.
При ошибке запуска нового исходный контейнер запускается снова. Docker
сохраняет исходный контейнер и после успешной передачи.

### Агент Docker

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
starry config copy services.bocchi.web services.bocchi.preview ./cfg
starry config set services.bocchi.preview.ports '["8081:80"]' ./cfg
starry config set services.bocchi.preview.volumes '[]' ./cfg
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
    https:
      a.example.com: app.web
    tcp:
      8080: app.web
```

В этом примере `services.app.web` содержит `mesh_port: {port: 8000, target: 80}`.
Compose публикует порт 8000 только на WireGuard-адресе. Контейнеры на узлах
сети получают имя `web.app.starry` через записи в `/etc/hosts`. Если меняются
имена или адреса, повторно примените Compose на узлах.

Сначала выполните `starry network up <хост> ./cfg` на каждом VPS, затем
`starry docker up` на `app` и `edge`. Starry запускает Caddy для HTTPS и
HAProxy для TCP. Для публичного HTTPS направьте DNS домена на `edge` и
откройте TCP 80 и 443. Для закрытого стенда можно задать
`network.ingress.edge.internal_tls: true` и доверить клиенту корневой
сертификат Caddy.

## Пуш в GitHub

```bash
./scripts/push.sh          # пушит текущую ветку через GITHUB_TOKEN1 или GITHUB_TOKEN
./scripts/push.sh main     # или указанную ветку
```

## Проверки

```bash
cargo fmt --all -- --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --locked
cargo build --release --locked
```

[Ручной QEMU workflow](.github/workflows/qemu.yml) проверяет Ubuntu и Debian через SSH
на двух отдельных виртуальных машинах. На Linux с установленными QEMU и
`cloud-image-utils` тот же прогон запускается командой
`bash scripts/test-qemu.sh target/debug/starry`. Образы и диагностические
логи хранятся в `target/qemu-fleet`.

## Готовые бинарники

На каждый коммит в `main` workflow [release.yml](.github/workflows/release.yml) собирает одиночные исполняемые файлы и обновляет релиз `latest` в GitHub Releases:

- `starry-linux-x86_64`
- `starry-linux-aarch64`
- `starry-windows-x86_64.exe`
- `starry-macos-aarch64`
- `starry-macos-x86_64`

К каждому файлу прикладывается контрольная сумма `.sha256`.
