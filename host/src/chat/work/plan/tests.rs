use super::*;

#[test]
fn plan_and_start_are_read_as_commands_and_nothing_longer() {
    assert_eq!(parse("/plan fix the login"), Some("fix the login"));
    assert_eq!(parse("  /plan"), Some(""));
    assert_eq!(parse("/planner x"), None);
    assert_eq!(parse("plan x"), None);
    assert!(parse_start("/start"));
    assert!(parse_start(" /start "));
    assert!(!parse_start("/start now"));
    assert!(!parse_start("/started"));
}

#[test]
fn each_agent_is_held_by_its_layer() {
    assert_eq!(readonly::hold("claude"), Hold::Mode);
    assert_eq!(readonly::hold("opencode"), Hold::Gate);
    assert_eq!(readonly::hold("gemini"), Hold::Copy);
    assert!(Hold::Mode.in_place() && Hold::Gate.in_place() && !Hold::Copy.in_place());
}
