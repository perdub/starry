/// Байты бинарника демона `starry-agent`, встроенные на этапе сборки.
///
/// Заполняется через переменную окружения `STARRY_EMBEDDED_AGENT_PATH`.
/// В dev-сборках без этой переменной срез пуст.
pub const EMBEDDED_AGENT: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/starry-agent.bin"));

/// Возвращает `true`, если в этот CLI встроен бинарник `starry-agent`.
pub fn has_embedded_agent() -> bool {
    !EMBEDDED_AGENT.is_empty()
}
