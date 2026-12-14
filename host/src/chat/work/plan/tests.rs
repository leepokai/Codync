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

#[test]
fn a_plan_in_the_bots_own_folder_opens_where_the_os_sandbox_holds_it() {
    let own = "/Users/me/.codync/bots/b1/workspace";
    assert!(gate_cant_read(Hold::Mode, own) && gate_cant_read(Hold::Gate, own), "the gate denies its own files");
    assert!(!gate_cant_read(Hold::Sandbox, own), "the sandbox keeps the thread's folder readable");
    assert!(!gate_cant_read(Hold::Copy, own), "a copy lives outside the data folder");
    assert!(!gate_cant_read(Hold::Mode, "/Users/me/project"));
}
