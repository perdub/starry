# Хосты и SSH

## Формат хоста в конфигурации

```yaml
hosts:
  bocchi:
    address: 198.51.100.10
    ssh:
      login: root
      port: 22               # по умолчанию 22
      password: secret       # либо password, либо key (но не оба сразу)
  nijika:
    address: 198.51.100.11
    ssh:
      login: starry
      port: 2222
      key: |
        -----BEGIN OPENSSH PRIVATE KEY-----
        ...
```

Обязательные правила валидации:
- Имя хоста не пустое и не содержит точку `.`.
- `address` и `ssh.login` не пустые.
- `ssh.port` в диапазоне `1..=65535`.
- Указан ровно один способ входа: `ssh.password` **или** `ssh.key`.

## Просмотр хостов (`starry hosts ls`)

```bash
starry hosts ls              # опрашивает каждый хост по SSH
starry hosts ls --no-stats   # только из конфига, без подключения по сети
starry hosts --no-stats      # то же самое (подкоманда ls — по умолчанию)
```

При опросе по SSH:
1. Если на сервере установлен `starry-agent`, CLI вызывает `starry-agent status --format json` и выводит CPU, RAM и все обнаруженные сетевые интерфейсы (`ifaces=[lo(UNKNOWN)=127.0.0.1/8 eth0(UP)=...]`).
2. Если `starry-agent` ещё не установлен, автоматически используется shell-зонд (CPU, RAM, свободное место на `/`).
3. Если сервер недоступен — выводит `offline (<причина>)` и продолжает список.

Пароли и приватные ключи в выводе не раскрываются (показывается только `auth: password` или `auth: key`).

## Добавление хоста (`starry hosts add`)

### Интерактивный режим (по умолчанию)

Если просто запустить `starry hosts add`, `starry` последовательно задаст вопросы по описанию параметров (`FieldSpec`):
- `What server address (IP or domain)?`
- `What name do you want to use (Enter to auto-generate)?` (если нажать Enter — генерируется `node-<ip>`, например `node-198-51-100-10`, с суффиксом `-2`, `-3` при совпадении)
- `What SSH login? [root]`
- `What SSH port? [22]`
- `Auth method (password / key)? [password]` → пароль или путь к файлу ключа
- `User to create with sudo and Ed25519 key (optional, Enter to skip)?`

### Неинтерактивный режим (`--non-interactive`)

С глобальным флагом `--non-interactive` (алиас `--notinteractive`) вопросы не задаются — все обязательные параметры передаются флагами:

```bash
# Сохранить хост по паролю (имя bocchi)
starry hosts add bocchi --non-interactive \
  --address 198.51.100.10 --login root --port 22 --password secret

# Автогенерация имени + настройка по ключу из файла
starry hosts add --non-interactive \
  --address 198.51.100.11 --login admin --key-file ~/.ssh/id_ed25519
```

### Bootstrap нового пользователя (`--bootstrap`)

Подключается по SSH с временным логином/паролем, автоматически:
1. Создаёт пользователя (`--user`, по умолчанию `starry`).
2. Выдаёт ему passwordless `sudo` (`/etc/sudoers.d/<user>`, права `440`).
3. Генерирует пару Ed25519-ключей через `ssh-keygen`.
4. Кладёт публичный ключ в `~<user>/.ssh/authorized_keys` (права `700`/`600`, без дублирования).
5. Сохраняет в конфиг хост с `login: <user>` и приватным ключом (пароль в конфиг **не** сохраняется).

```bash
starry hosts add bocchi --non-interactive \
  --address 198.51.100.10 --login root --password temp_pass \
  --bootstrap --user starry
```

### Смена пароля при первом входе по SSH (`--new-password`)

На свежих VPS хостер иногда требует немедленно сменить временный пароль при первом подключении (`You are required to change your password immediately` / `password has expired`).

Встроенный `SSH_ASKPASS` отличает запросы `Current password:` от `New password:` / `Retype new password:` и подставляет нужный пароль автоматически:

```bash
starry hosts add bocchi --non-interactive \
  --address 198.51.100.10 --login root \
  --password temp_pass --new-password new_strong_pass \
  --bootstrap --user starry
```

## Удаление хоста

```bash
starry hosts rm bocchi
starry hosts delete bocchi   # алиас для rm
```
