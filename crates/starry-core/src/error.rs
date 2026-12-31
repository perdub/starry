use std::path::PathBuf;
use thiserror::Error;

/// Errors from loading and validating Starry configuration.
#[derive(Debug, Error)]
pub enum StarryError {
    #[error("Not a directory: {0}")]
    NotADirectory(PathBuf),

    #[error("No root configuration in {0}. Expected `starry`, `starry.yml`, or `starry.yaml`")]
    MissingRootFile(PathBuf),

    #[error("Root file {0} must contain a YAML mapping")]
    RootMustBeMapping(PathBuf),

    #[error("Conflict at key `{key}` in {path}: {reason}")]
    Conflict {
        path: PathBuf,
        key: String,
        reason: String,
    },

    #[error("I/O error at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("Invalid YAML in {path}: {source}")]
    Yaml {
        path: PathBuf,
        #[source]
        source: serde_yaml_ng::Error,
    },

    #[error("Invalid file or directory name: {0}")]
    InvalidName(PathBuf),

    #[error("Key `{0}` not found in the configuration tree")]
    KeyNotFound(String),

    #[error("Invalid configuration schema: {source}")]
    Schema {
        #[source]
        source: serde_yaml_ng::Error,
    },

    #[error("Validation failed: {0}")]
    Validation(String),

    #[error("Ошибка SSH: {0}")]
    Ssh(String),

    #[error("Ошибка бандла: {0}")]
    Bundle(String),

    #[error("Ошибка криптографии: {0}")]
    Crypto(String),
}
