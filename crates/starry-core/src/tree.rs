use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde_yaml_ng::{Mapping, Value};

use crate::error::StarryError;

const ROOT_FILENAMES: &[&str] = &["starry", "starry.yml", "starry.yaml"];

/// Load a directory as one YAML configuration tree.
///
/// Directory merge rules:
/// - The root needs a base YAML mapping in `starry`, `starry.yml`, or `starry.yaml`.
/// - Subdirectories become nested mappings under their directory names.
/// - YAML files are mounted under their stems.
///   If a key already exists and both values are mappings, merge them recursively.
/// - Other files, such as `nginx.conf`, are read as UTF-8 text
///   and mounted under their full filenames.
/// - Hidden files and directories starting with a dot are ignored.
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

/// Validate a conflict-free overlay against the effective tree, then save it in the root file.
pub fn add_overlay(
    root: &Path,
    overlay: &Mapping,
    validate: impl FnOnce(&Value) -> Result<(), StarryError>,
) -> Result<(), StarryError> {
    let path = find_root_file(root)?;
    let mut effective = load_tree(root)?;
    let Some(incoming) = missing_overlay(&effective, &Value::Mapping(overlay.clone()), "")? else {
        return validate(&effective);
    };
    deep_merge(&mut effective, incoming.clone(), "", &path)?;
    validate(&effective)?;
    let mut document = Value::Mapping(parse_root_file(&path)?);
    deep_merge(&mut document, incoming, "", &path)?;
    write_yaml_mapping(&path, document.as_mapping().expect("root is a mapping"))
}

fn missing_overlay(
    current: &Value,
    incoming: &Value,
    path: &str,
) -> Result<Option<Value>, StarryError> {
    if current == incoming {
        return Ok(None);
    }
    if let (Some(left), Some(right)) = (current.as_mapping(), incoming.as_mapping()) {
        let mut missing = Mapping::new();
        for (key, value) in right {
            if let Some(existing) = left.get(key) {
                let name = key.as_str().unwrap_or("<non-string key>");
                let next = if path.is_empty() {
                    name.to_owned()
                } else {
                    format!("{path}.{name}")
                };
                if let Some(child) = missing_overlay(existing, value, &next)? {
                    missing.insert(key.clone(), child);
                }
            } else {
                missing.insert(key.clone(), value.clone());
            }
        }
        return Ok((!missing.is_empty()).then_some(Value::Mapping(missing)));
    }
    Err(StarryError::Validation(format!(
        "Import conflicts with existing key `{path}`"
    )))
}

/// Read a value by a dot-separated key such as `hosts.bocchi.address`.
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

/// Write a value at a dot-separated key.
///
/// The destination is chosen in this order:
/// - An exact match on a mounted text file, such as `hosts/ryo/ssh/key`,
///   overwrites that file.
/// - If the key passes through a YAML file, such as `hosts/ryo.yml`,
///   update the corresponding key inside that file.
/// - Search matching directories for a destination file.
///   If no file matches, update the root configuration.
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

    // Resolve the target against mounted files first.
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

    // Fall back to the root configuration file.
    let mut base_map = parse_root_file(&root_file)?;
    set_in_mapping(&mut base_map, &segments, value, &root_file)?;
    write_yaml_mapping(&root_file, &base_map)?;
    Ok(())
}

/// Remove a key or a mounted file from the configuration tree.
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

    // Remove the key from the root configuration as well.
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
        return Err(StarryError::Validation("Key cannot be empty".to_string()));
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

    // Look for an exact match on a plain text file.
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
            reason: "Cannot write a nested key into a text file".to_string(),
        });
    }

    // Search a matching subdirectory before YAML files.
    if exact_path.is_dir()
        && !rest.is_empty()
        && let Some(found) = resolve_file_target(&exact_path, rest, None)?
    {
        return Ok(Some(found));
    }

    // Check `<head>.yml` and `<head>.yaml`.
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
                "Expected a mapping for the nested key, found {}",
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
            reason: "YAML file must contain a mapping".to_string(),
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
                "Multiple root configuration files found: {}",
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

    // Traverse files in a stable order across filesystems.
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

        // Ignore hidden files and directories.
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
                "Cannot merge a mapping into an existing value of type {}",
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
