use std::collections::BTreeSet;

use serde_yaml_ng::{Mapping, Value};

use crate::error::StarryError;
use crate::tree::get_path;

/// Раскрывает все ссылки вида `!путь.к.узлу` внутри YAML-дерева.
///
/// Правила:
/// - Строка `!enc.my_secret` заменяется значением узла `enc.my_secret` (скаляр, список или целый словарь).
/// - Строка `!!literal` экранируется и превращается в `!literal`.
/// - Ссылки могут ссылаться на другие ссылки; циклы обнаруживаются и возвращают ошибку.
pub fn resolve_refs(root: &Value) -> Result<Value, StarryError> {
    let mut stack = BTreeSet::new();
    resolve_node(root, root, "<root>", &mut stack)
}

fn resolve_node(
    root: &Value,
    node: &Value,
    current_path: &str,
    stack: &mut BTreeSet<String>,
) -> Result<Value, StarryError> {
    match node {
        Value::String(s) => {
            if let Some(escaped) = s.strip_prefix("!!") {
                return Ok(Value::String(format!("!{escaped}")));
            }
            if let Some(target_path) = s.strip_prefix('!') {
                let target_path = target_path.trim();
                if target_path.is_empty() {
                    return Err(StarryError::Validation(format!(
                        "пустая ссылка `!` в узле `{current_path}`"
                    )));
                }
                if !stack.insert(target_path.to_string()) {
                    return Err(StarryError::Validation(format!(
                        "обнаружена циклическая ссылка `!{target_path}` (из `{current_path}`)"
                    )));
                }
                let target = get_path(root, target_path).ok_or_else(|| {
                    StarryError::Validation(format!(
                        "ссылка `!{target_path}` (из `{current_path}`) не найдена в дереве конфигурации"
                    ))
                })?;
                let resolved = resolve_node(root, target, target_path, stack)?;
                stack.remove(target_path);
                return Ok(resolved);
            }
            Ok(Value::String(s.clone()))
        }
        Value::Sequence(items) => {
            let mut out = Vec::with_capacity(items.len());
            for (idx, item) in items.iter().enumerate() {
                let child_path = format!("{current_path}[{idx}]");
                out.push(resolve_node(root, item, &child_path, stack)?);
            }
            Ok(Value::Sequence(out))
        }
        Value::Mapping(map) => {
            let mut out = Mapping::with_capacity(map.len());
            for (k, v) in map {
                let key_str = match k {
                    Value::String(s) => s.as_str(),
                    _ => "<key>",
                };
                let child_path = if current_path == "<root>" {
                    key_str.to_string()
                } else {
                    format!("{current_path}.{key_str}")
                };
                out.insert(k.clone(), resolve_node(root, v, &child_path, stack)?);
            }
            Ok(Value::Mapping(out))
        }
        other => Ok(other.clone()),
    }
}
