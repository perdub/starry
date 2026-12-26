# Конфигурация и `!`-ссылки

В **Starry** конфигурация — это **обычная папка**, которая рекурсивно собирается в одно YAML-дерево. По умолчанию используется текущая директория (`.`), либо путь из `-c / --config <dir>`.

## Инициализация папки

Поддерживаются все три варианта:

```bash
starry init                          # в текущей папке (или -c)
starry init ./my-cluster             # позиционный аргумент
starry init --init-dir ./my-cluster  # именованный флаг
starry init --init-dir ./my-cluster --force  # перезаписать существующие файлы
```

Команда создаёт:
- `starry` — базовый корневой YAML-словарь (`version: "1.0"`).
- `hosts.yml` — шаблон с закомментированным примером (сразу проходит `starry config validate`).

## Правила сборки дерева из папки

1. **Корневой файл** — в корне должен лежать ровно один из: `starry`, `starry.yml` или `starry.yaml`. Он парсится как базовый YAML-словарь (пустой файл трактуется как `{}`).
2. **Подпапки** рекурсивно монтируются как вложенные YAML-словари под именем папки (`hosts/ryo/...` → `hosts.ryo`).
3. **Файлы `*.yml` / `*.yaml`** парсятся как YAML и монтируются под именем **без расширения** (`hosts/ryo.yml` → `hosts.ryo`). Если ключ уже существует и оба значения — словари, выполняется **глубокое слияние**.
4. **Все остальные файлы** (например `hosts`, `key`, `nginx.conf`) читаются как UTF-8 текст и монтируются как строковый блок под **полным именем файла**.
5. **Скрытые файлы и папки** (`.git`, `.env`, `.DS_Store`) игнорируются.
6. Несовместимые пересечения (например, скаляр в `starry` и файл с тем же именем) возвращают ошибку `Conflict`.

### Пример раскладки по файлам

```text
my-cluster/
├── starry                # version: "1.0"
├── enc.yml               # зашифрованные значения ENC[AES256_GCM:v1:...]
└── hosts/
    ├── bocchi.yml        # address, ssh, wg
    └── ryo/
        └── ssh/
            └── key       # содержимое приватного ключа → hosts.ryo.ssh.key
```

## Ссылки `!путь.к.узлу`

Любая строка, начинающаяся с `!`, при загрузке дерева (`load_tree`) подставляет значение по этому пути из **этого же дерева** — как скаляр, так и целое поддерево (словарь или список):

```yaml
defaults:
  ssh:
    login: starry
    port: 2222
    key: "!enc.default_ssh_key"

enc:
  default_ssh_key: "ENC[AES256_GCM:v1:...]"
  bocchi_wg_private_key: "ENC[AES256_GCM:v1:...]"

hosts:
  bocchi:
    address: 198.51.100.10
    ssh: "!defaults.ssh"
    wg:
      private_key: "!enc.bocchi_wg_private_key"
```

- Ссылки могут ссылаться на другие ссылки (рекурсивно).
- Циклические ссылки (`a: "!b"`, `b: "!a"`) и ссылки на несуществующие ключи дают ошибку валидации.
- Для буквальной строки, начинающейся с `!`, используйте экранирование `!!` (`"!!text"` → `"!text"`).

## Команды `starry config`

```bash
# Вывести итоговое собранное дерево (с раскрытыми !-ссылками)
starry config show
starry config show --format json
starry config dump                   # алиас для show

# Проверить синтаксис YAML, ссылки и схему хостов
starry config validate

# Получить значение по ключу (разделяется точками)
starry config get hosts.bocchi.address
starry config get hosts --format json

# Записать значение (умно обновляет нужный файл: starry, *.yml или текстовый файл)
starry config set cluster.name kessoku
starry config set hosts.ryo.ssh.port 2222
starry config set hosts "127.0.0.1 localhost" --raw

# Удалить ключ или отдельный смонтированный файл
starry config rm cluster.name
starry config delete hosts.ryo       # алиас для rm
```

### Атомарная запись

`config set` (и `hosts add` / `secret set` / `mesh init`) пишут во временный файл в той же директории и делают `rename`, чтобы при сбое не повредить существующий конфиг. Если ключ живёт внутри `hosts/ryo.yml`, обновится именно он, а не корневой `starry`. Если ключ указывает на текстовый файл (например `hosts/ryo/ssh/key`), перезапишется прямо этот файл.

## Экспорт и импорт (`gzip + base64`)

Всю папку конфигурации (кроме скрытых файлов вроде `.git`) можно сжать в одну строку base64 и развернуть в другом месте:

```bash
# Вывести бандл в stdout или сохранить в файл
starry config export
starry config export -o starry.bundle

# Импортировать из файла, из самой строки base64 или из stdin (`-`)
starry config import starry.bundle
starry config import "<base64>" -c ./restored
cat starry.bundle | starry config import - -c ./restored --overwrite
```

Без флага `--overwrite` существующие файлы не перезаписываются. При распаковке действует защита от path traversal (`../` и абсолютные пути отклоняются).
