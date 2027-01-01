# Два хоста, WireGuard и входящий трафик

В этом сценарии `app` запускает Nginx и UDP-эхо, а `edge` принимает трафик и пересылает его через WireGuard. Команды выполняются из Bash на управляющей машине. Сначала добавьте оба хоста в [конфигурацию](hosts-and-ssh.md) и проверьте SSH. На обоих хостах нужны Docker Compose v2, `wg`, `wg-quick` и root либо `sudo -n`. Rama и firewall в этом сценарии требуют systemd. Убедитесь, что каждый WireGuard endpoint доступен со второго хоста по UDP.

## 1. Создайте ключи и опишите сеть

Запускайте команды до создания нового `network.yaml`. Для уже существующей сети команда `network key` выводит публичный ключ хоста. Приватный ключ хранится на самом хосте.

```bash
set -e
app_key=$(starry -c ./fleet network key app)
edge_key=$(starry -c ./fleet network key edge)
printf '%s\n' "$app_key" "$edge_key"
```

Создайте `fleet/network.yaml` со следующим содержимым. Имя файла уже задаёт корневой ключ `network`. Подставьте публичные ключи и реальные сетевые адреса пиров. Если в основном YAML уже есть эти поля, отредактируйте их на месте.

```yaml
mesh:
  app:
    address: 10.77.0.2
    ipv6: "fd77::2"
    endpoint: "app.example.invalid:51820"
    listen_port: 51820
    public_key: "APP_PUBLIC_KEY"
  edge:
    address: 10.77.0.1
    ipv6: "fd77::1"
    endpoint: "edge.example.invalid:51820"
    listen_port: 51820
    public_key: "EDGE_PUBLIC_KEY"
ingress:
  edge:
    bind: 0.0.0.0
    internal_tls: true
    https: {web.starry.test: app.web}
    tcp: {8080: app.web}
    rama_tcp: {8081: app.web}
    rama_udp: {8082: app.echo}
```

В тестовом примере слушатели привязаны ко всем IPv4-интерфейсам. Для закрытого стенда используйте конкретный адрес входного интерфейса и ограничьте доступ к портам. Если порт `8080` уже занят предыдущим примером на `edge`, выберите свободный.

## 2. Опишите сервисы

Добавьте этот блок в корневой YAML вместо тестового `services` из быстрого старта или объедините его со своим деревом. Если продолжаете на том же `app`, выберите проект `demo` либо освободите ресурсы предыдущего проекта перед запуском. Измените также `--project` и имена контейнеров в командах ниже при использовании другого проекта.

```yaml
services:
  web:
    image: nginx:alpine
    restart: unless-stopped
    x-starry:
      hosts: [app]
      mesh_port: {port: 8000, target: 80}
  echo:
    image: python:3-alpine
    x-starry:
      hosts: [app]
      mesh_port: {port: 8001, target: 9000, protocol: udp}
    command:
      - python
      - -u
      - -c
      - |
        import socket
        with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as listener:
            listener.bind(("0.0.0.0", 9000))
            while True:
                packet, peer = listener.recvfrom(1024)
                listener.sendto(packet, peer)
  client:
    image: alpine:3
    command: [sleep, infinity]
    x-starry:
      hosts: [edge]
```

Обычные публикации, WireGuard и маршруты — три разных места настройки. `mesh_port: {port: 8000, target: 80}` ведёт с основного адреса WireGuard хоста на порт приложения в контейнере. `rama_tcp: {8081: app.web}` открывает порт `8081` на `edge` и ведёт на этот же backend. `https` выбирает backend по доменному имени. Caddy и HAProxy запускаются через Compose на `edge`. Исходящее имя сервиса имеет вид `web.app.starry` и добавляется в контейнеры при рендере Compose. В конфигурации выше оно использует основной IPv4-адрес. Дополнительный `ipv6` даёт маршрут между узлами.

## 3. Примените и проверьте

```bash
starry -c ./fleet config validate
starry -c ./fleet network render app
starry -c ./fleet network render edge
starry -c ./fleet network up app
starry -c ./fleet network up edge
starry -c ./fleet docker plan app --project demo
starry -c ./fleet docker apply app --project demo --expect-plan APP_PLAN_TOKEN
starry -c ./fleet docker plan edge --project demo
starry -c ./fleet docker apply edge --project demo --expect-plan EDGE_PLAN_TOKEN
```

В `APP_PLAN_TOKEN` и `EDGE_PLAN_TOKEN` подставьте значения из соответствующих планов. На systemd Starry ставит таймер восстановления WireGuard и снимает его после отдельного SSH-подтверждения. Проверьте с узла `edge`:

```bash
sudo wg show starry0
ping -6 -c 2 fd77::2
docker exec demo-client-1 wget -qO- http://web.app.starry:8000/
curl -fsS http://127.0.0.1:8080/
```

Установите Linux-бинарник [агента](agent.md) на `edge`, затем запустите Rama с управляющей машины. Путь бинарника для этого сценария — `/usr/local/bin/starry-agent`.

```bash
starry -c ./fleet agent deploy edge --agent-bin ./target/release/starry-agent
starry -c ./fleet network proxy-up edge
```

На `edge` проверьте TCP, UDP и HTTPS. Для UDP требуется Python 3, а для HTTPS возьмите локальный корневой сертификат Caddy из её контейнера:

```bash
curl -fsS http://127.0.0.1:8081/
python3 - <<'PY'
import socket
with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as client:
    client.settimeout(8)
    client.sendto(b"starry-udp", ("127.0.0.1", 8082))
    assert client.recv(32) == b"starry-udp"
PY
docker exec demo-starry-https-1 cat /data/caddy/pki/authorities/local/root.crt > caddy-ca.pem
curl --cacert caddy-ca.pem --resolve web.starry.test:443:127.0.0.1 https://web.starry.test/
```

Для публичного HTTPS укажите свой домен вместо `web.starry.test`, настройте DNS на входной хост и переключите `internal_tls` на `false`. Caddy использует ACME HTTP-01. Откройте TCP 80 и 443 до нужного адреса. Публичный выпуск зависит от доступности домена и портов снаружи.

## 4. Ограничьте вход на порты Rama

Добавьте в `fleet/network.yaml` правила `firewall` на одном уровне с `mesh`. В этом примере разрешены вызовы с самого `edge`, включая проверки выше. Перед применением дополните списки нужными CIDR.

```yaml
firewall:
  edge:
    tcp:
      8081: ["127.0.0.0/8"]
    udp:
      8082: ["127.0.0.0/8"]
```

```bash
starry -c ./fleet network firewall edge
starry -c ./fleet network firewall edge --apply
```

Команда без `--apply` печатает таблицу `inet starry_guard`. Подтверждение после применения идёт отдельным SSH-соединением. Если оно не проходит, восстанавливаются прежние правила. Политика относится к указанным входным портам хоста. Правила пересылки Docker и автоматическая загрузка правил после перезагрузки находятся за рамками этой команды.
