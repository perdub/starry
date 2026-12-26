use std::path::PathBuf;
use thiserror::Error;

/// Ошибки загрузки и проверки дерева конфигурации Starry.
#[derive(Debug, Error)]
pub enum StarryError {
    #[error("Путь не является директорией: {0}")]
    NotADirectory(PathBuf),

    #[error(
        "В директории {0} не найден корневой файл конфигурации (ожидается `starry`, `starry.yml` или `starry.yaml`)"
    )]
    MissingRootFile(PathBuf),

    #[error("Корневой файл {0} должен содержать YAML-словарь (mapping)")]
    RootMustBeMapping(PathBuf),

    #[error("Конфликт по ключу `{key}` в {path}: {reason}")]
    Conflict {
        path: PathBuf,
        key: String,
        reason: String,
    },

    #[error("Ошибка ввода-вывода при чтении {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("Ошибка разбора YAML в {path}: {source}")]
    Yaml {
        path: PathBuf,
        #[source]
        source: serde_yaml_ng::Error,
    },

    #[error("Некорректное имя файла или директории: {0}")]
    InvalidName(PathBuf),

    #[error("Ключ `{0}` не найден в дереве конфигурации")]
    KeyNotFound(String),

    #[error("Ошибка схемы конфигурации: {source}")]
    Schema {
        #[source]
        source: serde_yaml_ng::Error,
    },

    #[error("Ошибка валидации: {0}")]
    Validation(String),

    #[error("Ошибка SSH: {0}")]
    Ssh(String),

    #[error("Ошибка бандла: {0}")]
    Bundle(String),

    #[error("Ошибка криптографии: {0}")]
    Crypto(String),
}
