use super::*;

#[test]
fn a_call_that_never_started_says_why() {
    let refused = outcomes(br#"{"error":"Session name 'a' is too long.","success":false}"#).unwrap();
    assert_eq!(refused.len(), 1);
    assert!(!refused[0].success);
    assert_eq!(refused[0].error.as_deref(), Some("Session name 'a' is too long."));

    let ran = outcomes(br#"[{"success":true,"result":{}},{"success":false,"error":"Unknown ref"}]"#).unwrap();
    assert_eq!(ran.iter().map(|outcome| outcome.success).collect::<Vec<_>>(), [true, false]);
    assert!(outcomes(b"").is_err());
}
