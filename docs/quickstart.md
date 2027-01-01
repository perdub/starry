# Первый хост и контейнер

В этом примере Starry запускается на вашей машине, а Nginx — на тестовом Linux-хосте `app`. Начните с машины, на которой можно безопасно создать контейнер и открыть SSH-туннель.

## 1. Проверьте доступ

Установите [Starry](installation.md) и OpenSSH на свою машину. На `app` должны быть установлены Docker Engine и плагин Docker Compose v2. Пользователь `deploy` должен иметь доступ к Docker по SSH. Права на Docker дают высокий уровень доступа к хосту.

Если пока есть только пароль для входа, создайте или подключите SSH-ключ через панель хостинга либо воспользуйтесь разделом [Bootstrap и временный пароль](hosts-and-ssh.md#bootstrap-и-временный-пароль). Затем проверьте доступ к Docker от того же пользователя, под которым будет подключаться Starry.

В командах ниже замените `app.example.invalid`, пользователя, порт и путь к ключу на свои. При первом подключении сверьте отпечаток ключа хоста по доверенному каналу, затем сохраните его в `known_hosts`.

```bash
starry --version
ssh -i ~/.ssh/starry deploy@app.example.invalid 'docker version && docker compose version'
```

Для того же SSH-вызова в PowerShell используйте `ssh -i "$HOME/.ssh/starry" deploy@app.example.invalid 'docker version && docker compose version'`.

## 2. Создайте конфигурацию

Создайте отдельную папку `fleet` и сохраните в ней файл `starry.yaml`. Если уже запускали `starry init fleet`, используйте созданный файл `fleet/starry` для того же YAML. Загрузчик ожидает один корневой файл.

```yaml
hosts:
  app:
    address: app.example.invalid
    ssh:
      login: deploy
      port: 22
      key: /home/alice/.ssh/starry

services:
  web:
    image: nginx:alpine
    restart: unless-stopped
    x-starry:
      hosts: [app]
    ports:
      - "127.0.0.1:8080:80"
```

Поле `ssh.key` — путь на вашей машине. В Windows можно указать `C:/Users/Alice/.ssh/starry`. Этот способ оставляет ключ в отдельном файле. Для сохранения зашифрованных учётных данных через CLI есть [`hosts add`](hosts-and-ssh.md).

## 3. Проверьте и примените

```bash
starry -c ./fleet config validate
starry -c ./fleet hosts ls --no-stats
starry -c ./fleet docker render app
starry -c ./fleet docker plan app --project demo
```

Для первого запуска план покажет `create web` и строку `plan …`. Подставьте значение из этой строки вместо `PLAN_TOKEN`. Проект `demo` даёт отдельное пространство имён Compose для этого примера.

```bash
starry -c ./fleet docker apply app --project demo --expect-plan PLAN_TOKEN
starry -c ./fleet docker plan app --project demo
```

После успешного применения новый план обычно показывает `unchanged web`. Если CLI сообщает `Plan has changed`, получите свежий план и проверьте его перед применением.

В PowerShell токен можно скопировать из вывода или взять из уже просмотренного плана:

```powershell
$plan = starry -c ./fleet docker plan app --project demo
$plan
$token = ($plan | Select-String '^plan ([a-f0-9]{64})$').Matches.Groups[1].Value
starry -c ./fleet docker apply app --project demo --expect-plan "$token"
```

## 4. Откройте страницу

Nginx слушает порт `8080` на loopback удалённого хоста. Откройте туннель и оставьте терминал работать:

```bash
ssh -i ~/.ssh/starry -N -L 18080:127.0.0.1:8080 deploy@app.example.invalid
```

В другом терминале выполните `curl -fsS http://127.0.0.1:18080/` или откройте `http://127.0.0.1:18080/` в браузере. В PowerShell используйте `curl.exe`. Ожидается стандартная страница Nginx.

Дальше можно [подключить тома и принять существующий контейнер](docker.md), [включить автоматическое восстановление](agent.md) или [добавить второй хост и входной прокси](networking.md).
