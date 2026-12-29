use super::*;

#[test]
fn what_an_app_sends_is_read() {
    let read = |input: Value| serde_json::from_value::<Input>(input);
    let press = read(json!({"type": "pointer", "phase": "down", "x": 0.5, "y": 1})).unwrap();
    assert!(matches!(press, Input::Pointer { phase: Phase::Down, button: Button::Left, count: 1, .. }));
    assert!(matches!(read(json!({"type": "selectAll"})).unwrap(), Input::SelectAll));
    assert!(matches!(
        read(json!({"type": "key", "key": "Tab", "shift": true})).unwrap(),
        Input::Key { shift: true, .. }
    ));
    assert!(read(json!({"type": "evaluate", "script": "1"})).is_err());
}

#[test]
fn only_keys_that_are_no_letters_have_a_code() {
    assert_eq!(key_code("Enter"), Some((13, Some("\r"))));
    assert_eq!(key_code("a"), None);
}
