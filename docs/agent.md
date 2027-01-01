# Серверный агент и сверка Docker

В Starry есть две команды установки с разными задачами. Выберите ту, которая нужна для данного хоста.

| Команда | Назначение |
|---|---|
| `agent deploy` | Устанавливает Linux-бинарник `starry-agent` для запросов о состоянии узла и для слушателей Rama. |
| `docker install-agent` | Загружает Compose-манифест проекта и устанавливает периодическую сверку контейнеров через systemd или OpenRC. |

## Состояние хоста и слушатели Rama

На управляющей машине проверьте доступность встроенного агента:

```bash
starry agent info
starry -c ./fleet agent deploy app
starry -c ./fleet agent remote-status app --capabilities
starry -c ./fleet agent remote-status app
```

Удалённый запрос идёт по SSH к локальному Unix socket `/run/starry/agent.sock`. Для установки системной службы нужен systemd, для установки и опроса службы — root или `sudo -n`. Если встроенного бинарника нет или его архитектура отличается, передайте Linux-бинарник для архитектуры хоста через `--agent-bin PATH`. Для нескольких хостов одной архитектуры можно использовать `--all`. При подготовке своего сервиса `--no-service` позволяет только скопировать бинарник. `remote-status` и `network proxy-up` используют стандартный путь `/usr/local/bin/starry-agent`.

```bash
starry -c ./fleet agent deploy app --agent-bin ./target/release/starry-agent
starry agent status --format json
starry agent run --interval 15
```

Последние две команды читают состояние машины, на которой запущен CLI. На самом Linux-хосте можно опросить уже запущенный сервис через `sudo starry-agent request status` или `sudo starry-agent request capabilities`.

## Периодическая сверка Docker

Примените проверенный план для проекта, затем установите сверку. Для принятого проекта сначала завершите [явную замену](docker.md#принять-и-затем-при-необходимости-заменить) всех принятых контейнеров.

```bash
starry -c ./fleet docker install-agent app --project demo --interval 60
```

Интервал задаётся в секундах. Сверка проверяет образы по указанным тегам, использует доступные локальные образы при проблемах с pull и запускает недостающие контейнеры проекта. В systemd установка включает `starry-docker-demo.timer` и запускает `starry-docker-demo.service`. На OpenRC устанавливается фоновая служба. При сверке используется манифест установки. Чтобы обновить его через обычный план или GitOps, передайте `--sync-agent` при планировании и применении.

```bash
starry -c ./fleet docker plan app --project demo --sync-agent
starry -c ./fleet docker apply app --project demo --sync-agent --expect-plan PLAN_TOKEN
```

На systemd состояние и журналы проверяются на удалённом хосте:

```bash
systemctl status starry-docker-demo.timer
sudo journalctl -u starry-docker-demo.service -n 50
sudo journalctl -u starry-agent.service -n 50
```

Для ручного прогона без установки службы выполните `starry -c ./fleet docker agent app --project demo --once` **на машине с целевым Docker Engine**, где есть копия конфигурации. Без `--once` эта команда запускает цикл в терминале.
