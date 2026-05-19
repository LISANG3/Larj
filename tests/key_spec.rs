use larj_rust::platform::key_spec::{parse_key_spec, KeyCode, KeyModifier};

#[test]
fn parses_mouse_trigger_key() {
    let spec = parse_key_spec("xbutton2").unwrap();

    assert_eq!(spec.modifiers, Vec::<KeyModifier>::new());
    assert_eq!(spec.key, KeyCode::MouseButton(2));
}

#[test]
fn parses_keyboard_combo_case_insensitively() {
    let spec = parse_key_spec("Ctrl+Space").unwrap();

    assert_eq!(spec.modifiers, vec![KeyModifier::Ctrl]);
    assert_eq!(spec.key, KeyCode::Space);
}

#[test]
fn parses_function_key_combo() {
    let spec = parse_key_spec("alt+f1").unwrap();

    assert_eq!(spec.modifiers, vec![KeyModifier::Alt]);
    assert_eq!(spec.key, KeyCode::Function(1));
}

#[test]
fn rejects_missing_base_key() {
    assert!(parse_key_spec("ctrl+alt").is_err());
}
