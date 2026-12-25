use std::fs;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use serde::{Deserialize, Serialize};

use crate::error::StarryError;

const BUNDLE_VERSION: u32 = 1;

#[derive(Debug, Serialize, Deserialize)]
struct ConfigBundle {
    version: u32,
    files: Vec<BundleFile>,
}

#[derive(Debug, Serialize, Deserialize)]
struct BundleFile {
    /// Относительный POSIX-путь (`/`).
    path: String,
    /// Текстовое содержимое файла.
    content: String,
}

/// Упаковывает все нескрытые файлы директории конфигурации в gzip + base64 строку.
pub fn export_bundle(root: impl AsRef<Path>) -> Result<String, StarryError> {
    let root = root.as_ref();
    if !root.is_dir() {
        return Err(StarryError::NotADirectory(root.to_path_buf()));
    }

    let mut files = Vec::new();
    collect_files(root, root, &mut files)?;
    files.sort_by(|a, b| a.path.cmp(&b.path));

    let bundle = ConfigBundle {
        version: BUNDLE_VERSION,
        files,
    };

    let json = serde_json::to_vec(&bundle)
        .map_err(|e| StarryError::Bundle(format!("не удалось сериализовать бандл: {e}")))?;

    let mut encoder = GzEncoder::new(Vec::new(), Compression::best());
    encoder
        .write_all(&json)
        .map_err(|e| StarryError::Bundle(format!("ошибка сжатия gzip: {e}")))?;
    let compressed = encoder
        .finish()
        .map_err(|e| StarryError::Bundle(format!("ошибка финализации gzip: {e}")))?;

    Ok(STANDARD.encode(compressed))
}

/// Распаковывает gzip + base64 строку обратно в директорию конфигурации.
///
/// Возвращает количество записанных файлов.
pub fn import_bundle(
    root: impl AsRef<Path>,
    encoded: &str,
    overwrite: bool,
) -> Result<usize, StarryError> {
    let root = root.as_ref();
    let cleaned: String = encoded.chars().filter(|c| !c.is_whitespace()).collect();
    if cleaned.is_empty() {
        return Err(StarryError::Bundle("пустая строка бандла".to_string()));
    }

    let compressed = STANDARD
        .decode(cleaned)
        .map_err(|e| StarryError::Bundle(format!("некорректный base64: {e}")))?;

    let mut decoder = GzDecoder::new(compressed.as_slice());
    let mut json = Vec::new();
    decoder
        .read_to_end(&mut json)
        .map_err(|e| StarryError::Bundle(format!("некорректный gzip-архив: {e}")))?;

    let bundle: ConfigBundle = serde_json::from_slice(&json)
        .map_err(|e| StarryError::Bundle(format!("некорректная структура бандла: {e}")))?;

    if bundle.version != BUNDLE_VERSION {
        return Err(StarryError::Bundle(format!(
            "неподдерживаемая версия бандла: {} (ожидается {BUNDLE_VERSION})",
            bundle.version
        )));
    }

    fs::create_dir_all(root).map_err(|source| StarryError::Io {
        path: root.to_path_buf(),
        source,
    })?;

    // Сначала проверяем все пути, чтобы не оставить частично записанное дерево.
    let mut targets: Vec<(PathBuf, &str)> = Vec::with_capacity(bundle.files.len());
    for entry in &bundle.files {
        let rel = validate_relative_path(&entry.path)?;
        let full = root.join(rel);
        if full.exists() && !overwrite {
            return Err(StarryError::Conflict {
                path: full,
                key: entry.path.clone(),
                reason: "файл уже существует (укажите --overwrite для перезаписи)".to_string(),
            });
        }
        targets.push((full, entry.content.as_str()));
    }

    for (full, content) in &targets {
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).map_err(|source| StarryError::Io {
                path: parent.to_path_buf(),
                source,
            })?;
        }
        fs::write(full, content).map_err(|source| StarryError::Io {
            path: full.clone(),
            source,
        })?;
    }

    Ok(targets.len())
}

fn collect_files(root: &Path, dir: &Path, out: &mut Vec<BundleFile>) -> Result<(), StarryError> {
    let read_dir = fs::read_dir(dir).map_err(|source| StarryError::Io {
        path: dir.to_path_buf(),
        source,
    })?;

    let mut entries = Vec::new();
    for entry_res in read_dir {
        let entry = entry_res.map_err(|source| StarryError::Io {
            path: dir.to_path_buf(),
            source,
        })?;
        entries.push(entry.path());
    }
    entries.sort();

    for path in entries {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| StarryError::InvalidName(path.clone()))?;
        if name.starts_with('.') {
            continue;
        }

        let meta = fs::metadata(&path).map_err(|source| StarryError::Io {
            path: path.clone(),
            source,
        })?;

        if meta.is_dir() {
            collect_files(root, &path, out)?;
        } else if meta.is_file() {
            let rel = path
                .strip_prefix(root)
                .map_err(|_| StarryError::InvalidName(path.clone()))?;
            let rel_posix = rel
                .components()
                .map(|c| c.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/");
            let content = fs::read_to_string(&path).map_err(|source| StarryError::Io {
                path: path.clone(),
                source,
            })?;
            out.push(BundleFile {
                path: rel_posix,
                content,
            });
        }
    }

    Ok(())
}

fn validate_relative_path(raw: &str) -> Result<PathBuf, StarryError> {
    if raw.trim().is_empty() {
        return Err(StarryError::Bundle(
            "пустой путь файла в бандле".to_string(),
        ));
    }
    let path = Path::new(raw);
    if path.is_absolute() {
        return Err(StarryError::Bundle(format!(
            "абсолютный путь в бандле запрещён: {raw}"
        )));
    }
    let mut clean = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::Normal(part) => clean.push(part),
            _ => {
                return Err(StarryError::Bundle(format!(
                    "небезопасный путь в бандле: {raw}"
                )));
            }
        }
    }
    if clean.as_os_str().is_empty() {
        return Err(StarryError::Bundle(format!(
            "некорректный путь в бандле: {raw}"
        )));
    }
    Ok(clean)
}
