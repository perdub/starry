# Дерево конфигурации и ссылки

Каталог конфигурации — отдельная папка. Команды читают её из `-c DIR` или текущей директории. Актуальные поля верхнего уровня и типы описаны в [YAML-схеме](../CONFIGURATION.md).

## Создать или разложить по файлам

```bash
starry init ./fleet
starry -c ./fleet config validate
```

`init` создаёт `starry` и шаблон `hosts.yml`. Можно передать `--init-dir ./fleet` вместо позиционного пути. `--force` перезаписывает эти два файла. Для конфигурации, созданной вручную, используйте ровно один из `starry`, `starry.yml` и `starry.yaml`.

```text
fleet/
├── starry.yaml
├── hosts.yaml
├── services.yaml
├── network.yaml
└── configs/
    └── nginx/
        └── content
```

YAML-файлы монтируются под именем без расширения. Например, `hosts.yaml` сразу начинается с `app:`, а `services.yaml` — с `web:`. Подпапки задают дополнительные уровни. Текстовый файл `configs/nginx/content` становится строкой `configs.nginx.content`. Скрытые пути игнорируются. При наложении словарей они сливаются по ключам. Несовместимые наложения дают ошибку; держите каждое поле в одном месте.

## Переиспользовать куски дерева

После загрузки строка `"!путь.к.ключу"` заменяется указанным значением. Это может быть строка, список или словарь. Например, несколько хостов могут ссылаться на один набор SSH-настроек:

```yaml
defaults:
  ssh:
    login: deploy
    port: 22
    key: /home/alice/.ssh/starry
hosts:
  app:
    address: app.example.invalid
    ssh: "!defaults.ssh"
  edge:
    address: edge.example.invalid
    ssh: "!defaults.ssh"
```

В YAML заключайте ссылки в кавычки. Чтобы сохранить буквальный `!` в начале, задайте строку `"!!literal"`. Ссылки на отсутствующие ключи и циклы отклоняются. Для шифрованных значений используется [`!enc.NAME`](secrets.md).

## Читать, менять и копировать

```bash
starry -c ./fleet config show
starry -c ./fleet config get services.web --format json
starry -c ./fleet config set services.web.image nginx:alpine
starry -c ./fleet config copy services.web services.web-copy
starry -c ./fleet config set services.web-copy.ports '["127.0.0.1:8081:80"]'
starry -c ./fleet config validate
starry -c ./fleet config rm services.web-copy
```

`show` и `get` выводят собранное дерево с подставленными ссылками. Учитывайте это перед сохранением или публикацией вывода. `set` и `rm` подбирают целевой файл по точечному пути; `set --raw` сохраняет значение строкой. `copy` записывает копию уже разрешённого поддерева в новый путь. Для зашифрованных SSH-данных с привязкой к исходному имени добавьте новый хост через `hosts add`.

## Перенести дерево в другую папку

```bash
starry -c ./fleet config export -o ./fleet.bundle
starry -c ./restored-fleet config import ./fleet.bundle
starry -c ./restored-fleet config validate
```

Бандл — архив файлов в формате gzip и Base64. Держите его снаружи каталога конфигурации. Импорт принимает файл, Base64-строку или `-` для stdin. Для перезаписи файлов существует `--overwrite`. Зашифрованные значения в восстановленной конфигурации требуют прежний мастер-ключ, а локальные пути к ключам могут потребовать замены. Контейнеры и данные томов копируются отдельно от дерева.
