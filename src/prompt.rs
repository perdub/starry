use std::io::{self, BufRead, Write};

use crate::error::StarryError;

/// Декларативное описание параметра команды.
///
/// Одно и то же описание используется и для понятной ошибки в `--non-interactive`,
/// и для последовательного интерактивного опроса пользователя.
#[derive(Debug, Clone, Copy)]
pub struct FieldSpec<'a> {
    /// Имя CLI-флага (например `--address`).
    pub flag: &'a str,
    /// Вопрос, который показывается в интерактивном режиме.
    pub question: &'a str,
    /// Короткое описание назначения параметра.
    pub description: &'a str,
    /// Значение по умолчанию, если пользователь нажал Enter или не передал флаг.
    pub default: Option<&'a str>,
    /// Обязателен ли параметр.
    pub required: bool,
}

/// Разрешает значение параметра из CLI-аргумента или (в интерактивном режиме) из `stdin`.
pub fn resolve_field(
    spec: &FieldSpec<'_>,
    provided: Option<String>,
    non_interactive: bool,
) -> Result<Option<String>, StarryError> {
    let stdin = io::stdin();
    let mut reader = stdin.lock();
    let mut writer = io::stderr();
    resolve_field_with_io(spec, provided, non_interactive, &mut reader, &mut writer)
}

/// Тестируемая версия [`resolve_field`] с произвольными потоками ввода/вывода.
pub fn resolve_field_with_io<R: BufRead, W: Write>(
    spec: &FieldSpec<'_>,
    provided: Option<String>,
    non_interactive: bool,
    reader: &mut R,
    writer: &mut W,
) -> Result<Option<String>, StarryError> {
    if let Some(val) = provided {
        let trimmed = val.trim();
        if !trimmed.is_empty() {
            return Ok(Some(trimmed.to_string()));
        }
    }

    if non_interactive {
        if let Some(default) = spec.default {
            return Ok(Some(default.to_string()));
        }
        if spec.required {
            return Err(StarryError::Validation(format!(
                "в режиме --non-interactive требуется параметр `{}` ({})",
                spec.flag, spec.description
            )));
        }
        return Ok(None);
    }

    loop {
        match spec.default {
            Some(default) => {
                write!(writer, "{} [{}]: ", spec.question, default).map_err(|source| {
                    StarryError::Io {
                        path: "<stderr>".into(),
                        source,
                    }
                })?;
            }
            None => {
                write!(writer, "{}: ", spec.question).map_err(|source| StarryError::Io {
                    path: "<stderr>".into(),
                    source,
                })?;
            }
        }
        writer.flush().map_err(|source| StarryError::Io {
            path: "<stderr>".into(),
            source,
        })?;

        let mut line = String::new();
        let bytes = reader
            .read_line(&mut line)
            .map_err(|source| StarryError::Io {
                path: "<stdin>".into(),
                source,
            })?;

        if bytes == 0 {
            if let Some(default) = spec.default {
                return Ok(Some(default.to_string()));
            }
            if spec.required {
                return Err(StarryError::Validation(format!(
                    "не введён обязательный параметр `{}` ({})",
                    spec.flag, spec.description
                )));
            }
            return Ok(None);
        }

        let trimmed = line.trim();
        if !trimmed.is_empty() {
            return Ok(Some(trimmed.to_string()));
        }
        if let Some(default) = spec.default {
            return Ok(Some(default.to_string()));
        }
        if !spec.required {
            return Ok(None);
        }

        writeln!(
            writer,
            "  Поле обязательно ({}). Повторите ввод.",
            spec.description
        )
        .map_err(|source| StarryError::Io {
            path: "<stderr>".into(),
            source,
        })?;
    }
}
