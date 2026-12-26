use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde_yaml_ng::{Mapping, Value};

use crate::error::StarryError;

const ROOT_FILENAMES: &[&str] = &["starry", "starry.yml", "starry.yaml"];

/// Загружает директорию как единое YAML-дерево конфигурации.
///
/// Правила монтирования:
/// - В корневой директории должен лежать файл `starry` (или `starry.yml` / `starry.yaml`) с базовым YAML-словарём.
/// - Поддиректории рекурсивно монтируются как вложенные YAML-словари под именем папки.
/// - Файлы `*.yml` и `*.yaml` парсятся как YAML и монтируются под именем файла без расширения
///   (если ключ уже существует и оба значения — словари, выполняется глубокое слияние).
/// - Остальные файлы (например `hosts`, `nginx.conf`) читаются как UTF-8 текст и монтируются
///   как строковый блок под полным именем файла.
/// - Скрытые файлы и директории (начинающиеся с `.`) игнорируются.
pub fn load_tree(root: impl AsRef<Path>) -> Result<Value, StarryError> {
    let raw = load_tree_raw(root)?;
    crate::refs::resolve_refs(&raw)
}

/// Загружает директорию как YAML-дерево без раскрытия ссылок `!путь.к.узлу`.
pub fn load_tree_raw(root: impl AsRef<Path>) -> Result<Value, StarryError> {
    let root = root.as_ref();
    if !root.is_dir() {
        return Err(StarryError::NotADirectory(root.to_path_buf()));
    }

    let root_file = find_root_file(root)?;
    let mut base_map = parse_root_file(&root_file)?;

    load_dir_into(&mut base_map, root, Some(&root_file))?;

    Ok(Value::Mapping(base_map))
}

/// Получает значение по составному ключу, разделённому точками (например `nodes.bocchi.host` или `hosts`).
pub fn get_path<'a>(root: &'a Value, dotted_path: &str) -> Option<&'a Value> {
    let mut current = root;
    for segment in dotted_path.split('.').filter(|s| !s.is_empty()) {
        match current {
            Value::Mapping(map) => {
                current = map.get(Value::String(segment.to_string()))?;
            }
            _ => return None,
        }
    }
    Some(current)
}

/// Записывает значение в конфигурационное дерево по ключу, разделённому точками.
///
/// Логика выбора целевого файла:
/// - Если путь точно соответствует отдельному текстовому файлу (например `hosts` или `hosts/ryo/ssh/key`),
///   перезаписывается этот файл.
/// - Если путь проходит через отдельный `*.yml` / `*.yaml` файл (например `hosts/ryo.yml`),
///   обновляется нужный ключ внутри него.
/// - Если для сегмента существует директория, спускаемся в неё; при отсутствии подходящего файла
///   запись идёт в родительский YAML-файл (по умолчанию — корневой `starry`).
pub fn set_value(
    root: impl AsRef<Path>,
    dotted_path: &str,
    value: Value,
) -> Result<(), StarryError> {
    let root = root.as_ref();
    if !root.is_dir() {
        return Err(StarryError::NotADirectory(root.to_path_buf()));
    }

    let segments = split_key(dotted_path)?;
    let root_file = find_root_file(root)?;

    // Сначала проверяем, соответствует ли путь отдельному файлу или папке внутри root.
    if let Some(target) = resolve_file_target(root, &segments, Some(&root_file))? {
        match target {
            FileTarget::TextFile(path) => {
                let text = match value {
                    Value::String(s) => s,
                    other => {
                        serde_yaml_ng::to_string(&other).map_err(|source| StarryError::Yaml {
                            path: path.clone(),
                            source,
                        })?
                    }
                };
                write_file_atomic(&path, text.as_bytes())?;
                return Ok(());
            }
            FileTarget::YamlFile { path, inner } => {
                let mut doc = read_yaml_mapping(&path)?;
                if inner.is_empty() {
                    match value {
                        Value::Mapping(m) => doc = m,
                        _ => {
                            let serialized =
                                serde_yaml_ng::to_string(&value).map_err(|source| {
                                    StarryError::Yaml {
                                        path: path.clone(),
                                        source,
                                    }
                                })?;
                            write_file_atomic(&path, serialized.as_bytes())?;
                            return Ok(());
                        }
                    }
                } else {
                    set_in_mapping(&mut doc, &inner, value, &path)?;
                }
                write_yaml_mapping(&path, &doc)?;
                return Ok(());
            }
        }
    }

    // Иначе обновляем корневой файл `starry`.
    let mut base_map = parse_root_file(&root_file)?;
    set_in_mapping(&mut base_map, &segments, value, &root_file)?;
    write_yaml_mapping(&root_file, &base_map)?;
    Ok(())
}

/// Удаляет ключ (или отдельный смонтированный файл) из конфигурационного дерева.
pub fn remove_value(root: impl AsRef<Path>, dotted_path: &str) -> Result<(), StarryError> {
    let root = root.as_ref();
    if !root.is_dir() {
        return Err(StarryError::NotADirectory(root.to_path_buf()));
    }

    let segments = split_key(dotted_path)?;
    let root_file = find_root_file(root)?;

    let mut removed = false;

    if let Some(target) = resolve_file_target(root, &segments, Some(&root_file))? {
        match target {
            FileTarget::TextFile(path) => {
                fs::remove_file(&path).map_err(|source| StarryError::Io {
                    path: path.clone(),
                    source,
                })?;
                return Ok(());
            }
            FileTarget::YamlFile { path, inner } => {
                if inner.is_empty() {
                    fs::remove_file(&path).map_err(|source| StarryError::Io {
                        path: path.clone(),
                        source,
                    })?;
                    removed = true;
                } else {
                    let mut doc = read_yaml_mapping(&path)?;
                    if remove_from_mapping(&mut doc, &inner) {
                        write_yaml_mapping(&path, &doc)?;
                        removed = true;
                    }
                }
            }
        }
    }

    // Если ключ мог также присутствовать в корневом файле `starry` — удаляем его и оттуда.
    let mut base_map = parse_root_file(&root_file)?;
    if remove_from_mapping(&mut base_map, &segments) {
        write_yaml_mapping(&root_file, &base_map)?;
        removed = true;
    }

    if removed {
        Ok(())
    } else {
        Err(StarryError::KeyNotFound(dotted_path.to_string()))
    }
}

enum FileTarget {
    TextFile(PathBuf),
    YamlFile { path: PathBuf, inner: Vec<String> },
}

fn split_key(dotted_path: &str) -> Result<Vec<String>, StarryError> {
    let segments: Vec<String> = dotted_path
        .split('.')
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .collect();
    if segments.is_empty() {
        return Err(StarryError::Validation(
            "ключ не может быть пустым".to_string(),
        ));
    }
    Ok(segments)
}

fn resolve_file_target(
    dir: &Path,
    segments: &[String],
    skip_root_file: Option<&Path>,
) -> Result<Option<FileTarget>, StarryError> {
    if segments.is_empty() {
        return Ok(None);
    }

    let head = &segments[0];
    let rest = &segments[1..];

    // 1. Точное совпадение с обычным файлом (например `hosts` или `hosts/ryo/ssh/key`).
    let exact_path = dir.join(head);
    if exact_path.is_file()
        && skip_root_file != Some(exact_path.as_path())
        && !is_yaml_file(&exact_path)
    {
        if rest.is_empty() {
            return Ok(Some(FileTarget::TextFile(exact_path)));
        }
        return Err(StarryError::Conflict {
            path: exact_path,
            key: head.clone(),
            reason: "это текстовый файл, внутрь него нельзя записать вложенный ключ".to_string(),
        });
    }

    // 2. Если есть поддиректория с именем `head` — сначала ищем глубже в ней.
    if exact_path.is_dir()
        && !rest.is_empty()
        && let Some(found) = resolve_file_target(&exact_path, rest, None)?
    {
        return Ok(Some(found));
    }

    // 3. Проверяем `<head>.yml` и `<head>.yaml`.
    for ext in ["yml", "yaml"] {
        let yaml_path = dir.join(format!("{head}.{ext}"));
        if yaml_path.is_file() && skip_root_file != Some(yaml_path.as_path()) {
            return Ok(Some(FileTarget::YamlFile {
                path: yaml_path,
                inner: rest.to_vec(),
            }));
        }
    }

    Ok(None)
}

fn set_in_mapping(
    map: &mut Mapping,
    segments: &[String],
    value: Value,
    source_path: &Path,
) -> Result<(), StarryError> {
    let key = Value::String(segments[0].clone());
    if segments.len() == 1 {
        map.insert(key, value);
        return Ok(());
    }

    let entry = map
        .entry(key)
        .or_insert_with(|| Value::Mapping(Mapping::new()));

    match entry {
        Value::Mapping(child_map) => set_in_mapping(child_map, &segments[1..], value, source_path),
        other => Err(StarryError::Conflict {
            path: source_path.to_path_buf(),
            key: segments[0].clone(),
            reason: format!(
                "ожидался словарь для вложенного ключа, но найдено значение типа {}",
                value_type_name(other)
            ),
        }),
    }
}

fn remove_from_mapping(map: &mut Mapping, segments: &[String]) -> bool {
    let key = Value::String(segments[0].clone());
    if segments.len() == 1 {
        return map.remove(&key).is_some();
    }

    match map.get_mut(&key) {
        Some(Value::Mapping(child_map)) => remove_from_mapping(child_map, &segments[1..]),
        _ => false,
    }
}

fn read_yaml_mapping(path: &Path) -> Result<Mapping, StarryError> {
    let content = fs::read_to_string(path).map_err(|source| StarryError::Io {
        path: path.to_path_buf(),
        source,
    })?;

    if content.trim().is_empty() {
        return Ok(Mapping::new());
    }

    let value: Value = serde_yaml_ng::from_str(&content).map_err(|source| StarryError::Yaml {
        path: path.to_path_buf(),
        source,
    })?;

    match value {
        Value::Null => Ok(Mapping::new()),
        Value::Mapping(map) => Ok(map),
        _ => Err(StarryError::Conflict {
            path: path.to_path_buf(),
            key: path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or_default()
                .to_string(),
            reason: "YAML-файл должен содержать словарь (mapping)".to_string(),
        }),
    }
}

fn write_yaml_mapping(path: &Path, map: &Mapping) -> Result<(), StarryError> {
    let yaml = serde_yaml_ng::to_string(&Value::Mapping(map.clone())).map_err(|source| {
        StarryError::Yaml {
            path: path.to_path_buf(),
            source,
        }
    })?;
    write_file_atomic(path, yaml.as_bytes())
}

fn write_file_atomic(path: &Path, data: &[u8]) -> Result<(), StarryError> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("starry");
    let tmp_path = parent.join(format!(".{file_name}.tmp.{}", std::process::id()));

    {
        let mut tmp = fs::File::create(&tmp_path).map_err(|source| StarryError::Io {
            path: tmp_path.clone(),
            source,
        })?;
        tmp.write_all(data).map_err(|source| StarryError::Io {
            path: tmp_path.clone(),
            source,
        })?;
        tmp.sync_all().map_err(|source| StarryError::Io {
            path: tmp_path.clone(),
            source,
        })?;
    }

    fs::rename(&tmp_path, path).map_err(|source| {
        let _ = fs::remove_file(&tmp_path);
        StarryError::Io {
            path: path.to_path_buf(),
            source,
        }
    })?;

    Ok(())
}

fn find_root_file(root: &Path) -> Result<PathBuf, StarryError> {
    let mut found = Vec::new();
    for candidate in ROOT_FILENAMES {
        let path = root.join(candidate);
        if path.is_file() {
            found.push(path);
        }
    }

    match found.len() {
        0 => Err(StarryError::MissingRootFile(root.to_path_buf())),
        1 => Ok(found.remove(0)),
        _ => Err(StarryError::Conflict {
            path: root.to_path_buf(),
            key: "starry".to_string(),
            reason: format!(
                "найдено несколько корневых файлов: {}",
                found
                    .iter()
                    .filter_map(|p| p.file_name().and_then(|n| n.to_str()))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        }),
    }
}

fn parse_root_file(path: &Path) -> Result<Mapping, StarryError> {
    let content = fs::read_to_string(path).map_err(|source| StarryError::Io {
        path: path.to_path_buf(),
        source,
    })?;

    if content.trim().is_empty() {
        return Ok(Mapping::new());
    }

    let value: Value = serde_yaml_ng::from_str(&content).map_err(|source| StarryError::Yaml {
        path: path.to_path_buf(),
        source,
    })?;

    match value {
        Value::Null => Ok(Mapping::new()),
        Value::Mapping(map) => Ok(map),
        _ => Err(StarryError::RootMustBeMapping(path.to_path_buf())),
    }
}

fn load_dir_into(
    target: &mut Mapping,
    dir: &Path,
    skip_root_file: Option<&Path>,
) -> Result<(), StarryError> {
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

    // Детерминированный порядок обхода независимо от ФС.
    entries.sort();

    for path in entries {
        if let Some(root_file) = skip_root_file
            && path == root_file
        {
            continue;
        }

        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| StarryError::InvalidName(path.clone()))?;

        // Игнорируем скрытые файлы и папки (.git, .starry и т. п.).
        if file_name.starts_with('.') {
            continue;
        }

        let meta = fs::metadata(&path).map_err(|source| StarryError::Io {
            path: path.clone(),
            source,
        })?;

        if meta.is_dir() {
            let mut sub_map = Mapping::new();
            load_dir_into(&mut sub_map, &path, None)?;
            merge_entry(target, file_name, Value::Mapping(sub_map), &path)?;
        } else if meta.is_file() {
            if is_yaml_file(&path) {
                let stem = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .ok_or_else(|| StarryError::InvalidName(path.clone()))?;
                let content = fs::read_to_string(&path).map_err(|source| StarryError::Io {
                    path: path.clone(),
                    source,
                })?;
                let value: Value = if content.trim().is_empty() {
                    Value::Mapping(Mapping::new())
                } else {
                    serde_yaml_ng::from_str(&content).map_err(|source| StarryError::Yaml {
                        path: path.clone(),
                        source,
                    })?
                };
                merge_entry(target, stem, value, &path)?;
            } else {
                let content = fs::read_to_string(&path).map_err(|source| StarryError::Io {
                    path: path.clone(),
                    source,
                })?;
                merge_entry(target, file_name, Value::String(content), &path)?;
            }
        }
    }

    Ok(())
}

fn is_yaml_file(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|e| e.to_str()),
        Some(ext) if ext.eq_ignore_ascii_case("yml") || ext.eq_ignore_ascii_case("yaml")
    )
}

fn merge_entry(
    target: &mut Mapping,
    key: &str,
    incoming: Value,
    source_path: &Path,
) -> Result<(), StarryError> {
    let key_val = Value::String(key.to_string());
    match target.get_mut(&key_val) {
        None => {
            target.insert(key_val, incoming);
            Ok(())
        }
        Some(existing) => deep_merge(existing, incoming, key, source_path),
    }
}

fn deep_merge(
    existing: &mut Value,
    incoming: Value,
    key_path: &str,
    source_path: &Path,
) -> Result<(), StarryError> {
    match (existing, incoming) {
        (Value::Mapping(existing_map), Value::Mapping(incoming_map)) => {
            for (k, v) in incoming_map {
                let child_key = match &k {
                    Value::String(s) => format!("{key_path}.{s}"),
                    other => format!("{key_path}.{other:?}"),
                };
                match existing_map.get_mut(&k) {
                    None => {
                        existing_map.insert(k, v);
                    }
                    Some(existing_child) => deep_merge(existing_child, v, &child_key, source_path)?,
                }
            }
            Ok(())
        }
        (existing_val, _) => Err(StarryError::Conflict {
            path: source_path.to_path_buf(),
            key: key_path.to_string(),
            reason: format!(
                "несовместимое пересечение узлов (существующий тип: {}, новый файл нельзя объединить как словарь)",
                value_type_name(existing_val)
            ),
        }),
    }
}

fn value_type_name(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "bool",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Sequence(_) => "sequence",
        Value::Mapping(_) => "mapping",
        Value::Tagged(_) => "tagged",
    }
}
