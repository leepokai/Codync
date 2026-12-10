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

#[test]
fn parts_that_wait_on_each_other_in_a_loop_are_refused() {
    let part = |title: &str, after: Option<&str>| start::Part {
        title: title.into(),
        brief: String::new(),
        after: after.map(Into::into),
    };
    let chain = [part("a", None), part("b", Some("a")), part("c", Some("b"))];
    assert!(!start::parts_loop(&chain));
    assert!(!start::parts_loop(&[part("a", Some("a")), part("b", None)]), "a part after itself follows none");
    assert!(start::parts_loop(&[part("a", Some("b")), part("b", Some("a"))]));
    assert!(start::parts_loop(&[part("x", None), part("a", Some("c")), part("b", Some("a")), part("c", Some("b"))]));
}
