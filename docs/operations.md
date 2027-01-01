# Резервные копии, GitOps и диагностика

## Сделать копию именованного тома

Резервная копия хранится на Docker-хосте в `/var/lib/starry/backups`. Для примера используется внешний том `web-data`, подключённый к контейнеру `demo-web-1` на хосте `app`. Для тома, созданного Compose, настоящее имя обычно содержит префикс проекта. Проверьте его на сервере через `docker volume ls`.

На время копирования приостановите автоматическую сверку проекта, если она включена, и дождитесь завершения активного прохода. На systemd проверьте, что служба уже `inactive` или `failed` после остановки таймера. На OpenRC приостановите `starry-docker-demo` через `rc-service`. Затем на `app` остановите все контейнеры, использующие том. Для примера на systemd:

```bash
sudo systemctl stop starry-docker-demo.timer
systemctl is-active starry-docker-demo.service
docker ps --filter volume=web-data
docker stop demo-web-1
```

Starry прервёт копирование, если том ещё используется работающим контейнером. На управляющей машине выполните:

```bash
starry -c ./fleet backup app run web-data
starry -c ./fleet backup app list
starry -c ./fleet backup app verify BACKUP_ID
starry -c ./fleet backup app restore BACKUP_ID web-data-restored
```

Подставьте ID из вывода `run` или `list`. Восстановление требует новое имя тома. Проверьте восстановленные файлы на `app`, затем запустите остановленный сервис и возобновите сверку, если она была включена.

```bash
docker run --rm --network none -v web-data-restored:/data:ro alpine:3 ls -la /data
docker start demo-web-1
sudo systemctl start starry-docker-demo.timer
```

Чтобы переключить сервис на восстановленные данные, укажите новый том в YAML как внешний и примените свежий план. Хранение вне хоста и согласованные онлайн-дампы БД организуются отдельно. Команда `config export` копирует файлы конфигурации, а `backup` — содержимое Docker-тома.

## Применить коммит из Git

Храните конфигурацию в корне отдельного Git-репозитория, где остальные файлы тоже допустимы для YAML-дерева Starry. Используйте абсолютные пути к файлам SSH-ключей или зашифрованные учётные данные. Для последних передайте `STARRY_MASTER_KEY` из секретов окружения. На управляющей машине нужны Bash, Git и `tar`. В Windows можно запустить этот сценарий из WSL с Linux-бинарником Starry.

```bash
git -C ./fleet log --oneline -5
bash scripts/apply-revision.sh "$(command -v starry)" ./fleet COMMIT_SHA app demo
```

Запускайте скрипт из репозитория Starry. Подставьте SHA доверенного коммита конфигурации. Скрипт извлечёт его во временную папку, проверит YAML, получит токен плана и выполнит применение. Незакоммиченные правки в `./fleet` в снимок не входят. Скрипт применяет один проект на одном хосте за запуск. Для первоначальной настройки WireGuard, Rama и firewall используются [сетевые команды](networking.md).

Если на хосте включён Compose-агент, передавайте `--sync-agent` при каждом применении. Флаг требует совместимой установки через `docker install-agent`. Ревизия сохраняется для фоновой сверки после проверки готовности. Если проверка не проходит, Starry пытается вернуть рабочую конфигурацию.

```bash
bash scripts/apply-revision.sh "$(command -v starry)" ./fleet NEW_SHA app demo --sync-agent
bash scripts/apply-revision.sh "$(command -v starry)" ./fleet LAST_GOOD_SHA app demo --sync-agent
```

Возврат к коммиту возвращает декларацию сервисов. Для возврата к конкретному образу храните его digest в конфигурации. Данные в томах восстанавливаются отдельной операцией.

## Найти причину сбоя

| Симптом | Что проверить |
|---|---|
| YAML не проходит валидацию | `starry -c ./fleet config validate`, единственный корневой файл и отсутствие конфликтующих полей в подключённых файлах. |
| SSH отказывает в доступе | Адрес, пользователя, порт, приватный ключ и подтверждённый ключ хоста в `known_hosts`. Повторите вход обычным `ssh` с тем же ключом. |
| Docker или Compose недоступен | `docker version` и `docker compose version` в той же SSH-сессии от того же пользователя. |
| План устарел | Повторите `docker plan` с тем же хостом, проектом и флагами. |
| Контейнер перезапускается или не готов | На Docker-хосте выполните `docker ps -a`, `docker logs demo-web-1` и `docker inspect demo-web-1`. |
| Периодическая сверка не работает | На systemd проверьте `systemctl status starry-docker-demo.timer` и `journalctl -u starry-docker-demo.service -n 50`. |
| Не отвечает удалённый агент | С управляющей машины вызовите `starry -c ./fleet agent remote-status app --capabilities`. На хосте посмотрите `journalctl -u starry-agent.service -n 50`. |
| Нет трафика по WireGuard | На обоих хостах проверьте `sudo wg show starry0`, доступность UDP endpoint и совпадение публичных ключей с YAML. |
| На входном порту нет ответа | Проверьте backend по mesh-адресу, `ss -lntup` на входном хосте и нужный юнит, например `journalctl -u starry-rama-tcp-8081.service -n 50`. |
| Бэкап отказывается запускаться | Найдите контейнеры, которые используют том, например `docker ps --filter volume=web-data`. Проверьте, не запустил ли их агент. |
