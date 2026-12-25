use std::io::Cursor;

use starry_core::{FieldSpec, StarryError, resolve_field_with_io};

const REQ_ADDR: FieldSpec<'static> = FieldSpec {
    flag: "--address",
    question: "What server address?",
    description: "IP-адрес или домен",
    default: None,
    required: true,
};

const OPT_PORT: FieldSpec<'static> = FieldSpec {
    flag: "--port",
    question: "What SSH port?",
    description: "порт SSH",
    default: Some("22"),
    required: true,
};

#[test]
fn returns_provided_value_without_prompting() {
    let mut input = Cursor::new(b"");
    let mut output = Vec::new();
    let val = resolve_field_with_io(
        &REQ_ADDR,
        Some("10.0.0.1".into()),
        false,
        &mut input,
        &mut output,
    )
    .unwrap();
    assert_eq!(val.as_deref(), Some("10.0.0.1"));
    assert!(output.is_empty());
}

#[test]
fn non_interactive_uses_default_or_errors_when_required() {
    let mut input = Cursor::new(b"");
    let mut output = Vec::new();

    let port = resolve_field_with_io(&OPT_PORT, None, true, &mut input, &mut output).unwrap();
    assert_eq!(port.as_deref(), Some("22"));

    let err = resolve_field_with_io(&REQ_ADDR, None, true, &mut input, &mut output).unwrap_err();
    assert!(matches!(err, StarryError::Validation(_)));
    assert!(err.to_string().contains("--address"));
}

#[test]
fn interactive_reprompts_on_empty_required_field() {
    let mut input = Cursor::new(b"\n198.51.100.5\n");
    let mut output = Vec::new();

    let addr = resolve_field_with_io(&REQ_ADDR, None, false, &mut input, &mut output).unwrap();
    assert_eq!(addr.as_deref(), Some("198.51.100.5"));

    let printed = String::from_utf8(output).unwrap();
    assert!(printed.contains("What server address?"));
    assert!(printed.contains("Поле обязательно"));
}
