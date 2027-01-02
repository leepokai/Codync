//! What is kept of a step, from what its agent says of it to what is beside its entry.

use super::super::test_support::{TurboFixture, turbo_cfg, turbo_test_actor};
use super::*;
use crate::chat::calls::context::tests::hub;
use crate::store::Lane;
use codync_agent::events::Event;
use codync_network::Access;
use serde_json::json;

/// A bot on `backend` in a turn.
async fn working(backend: &str) -> TurboFixture {
    let dir = std::env::temp_dir().join(format!("codync-step-texts-{}", uuid::Uuid::new_v4()));
    let mut cfg = turbo_cfg("steps", &dir, None, false);
    cfg.backend = backend.into();
    let mut fixture = turbo_test_actor(hub(), cfg, &dir, Access::Allow, None).await;
    fixture.actor.turn = Some(1);
    fixture
}

/// The agent starts call `c1`.
fn starts(actor: &mut Actor, title: &str, kind: &str, input: &Value) {
    actor.on_update(Event::parse(&json!({"sessionUpdate": "tool_call", "toolCallId": "c1", "title": title,
        "kind": kind, "status": "in_progress", "rawInput": input})));
}

/// It says what `c1` printed so far.
fn prints(actor: &mut Actor, status: &str, text: &str) {
    let content = json!([{"type": "content", "content": {"type": "text", "text": text}}]);
    actor.on_update(Event::parse(&json!({"sessionUpdate": "tool_call_update", "toolCallId": "c1",
        "status": status, "content": content})));
}

fn step(actor: &Actor) -> Entry {
    actor.hub.store.entry(&actor.tools["c1"]).expect("the step")
}

fn kept(actor: &Actor, part: StepPart) -> Option<StepText> {
    actor.hub.store.step_text(step(actor).seq, part)
}

fn output_of(actor: &Actor) -> Option<String> {
    kept(actor, StepPart::Output).map(|kept| kept.text)
}

fn long(end: &str) -> String {
    format!("{}{end}", "compiling\n".repeat(2000))
}

#[tokio::test]
async fn the_end_of_a_long_output_is_kept_and_the_entry_every_app_gets_stays_short() {
    let mut fixture = working("claude").await;
    let actor = &mut fixture.actor;
    starts(actor, "cargo test", "execute", &json!({"command": "cargo test"}));
    prints(actor, "completed", &long("test result: FAILED"));
    assert_eq!(kept(actor, StepPart::Output), Some(StepText { text: long("test result: FAILED"), left_out: 0 }));
    let shown = step(actor).data.to_string();
    assert!(shown.len() < STEP_TEXT + 1000 && !shown.contains("FAILED"), "{shown}");
}

#[tokio::test]
async fn only_an_output_its_entry_has_no_room_for_is_kept() {
    for (bytes, keeps) in [(STEP_TEXT, false), (STEP_TEXT + 1, true), (MOST, true)] {
        let mut fixture = working("claude").await;
        let actor = &mut fixture.actor;
        starts(actor, "cat notes", "execute", &json!({"command": "cat notes"}));
        prints(actor, "completed", &"x".repeat(bytes));
        assert_eq!(output_of(actor), keeps.then(|| "x".repeat(bytes)), "{bytes} bytes");
    }
}

#[tokio::test]
async fn an_output_past_the_most_keeps_its_start_and_its_end_and_says_how_much_is_missing() {
    let mut fixture = working("claude").await;
    let actor = &mut fixture.actor;
    starts(actor, "cat notes", "execute", &json!({"command": "cat notes"}));
    let text = format!("first 一{}last 二", "字".repeat(MOST));
    prints(actor, "completed", &text);
    let kept = kept(actor, StepPart::Output).expect("kept");
    let (start, end) = kept.text.split_once('…').expect("a cut");
    let end = end.split_once("…\n").expect("what is missing").1;
    assert!(start.starts_with("first 一") && end.ends_with("last 二"));
    assert!(kept.text.contains(&format!("… {} bytes weren't kept …", kept.left_out)));
    assert_eq!(start.trim_end().len() + end.len() + kept.left_out, text.len());
    assert!(kept.text.len() < MOST + 100);
}

#[tokio::test]
async fn a_running_steps_output_is_kept_once_it_ends_or_its_turn_is_cut_off() {
    let mut fixture = working("claude").await;
    let actor = &mut fixture.actor;
    starts(actor, "cargo test", "execute", &json!({"command": "cargo test"}));
    prints(actor, "in_progress", &long("test 41"));
    assert_eq!(output_of(actor), None, "it still runs");
    actor.close_attempt(true);
    assert_eq!(output_of(actor), Some(long("test 41")));
}

#[tokio::test]
async fn a_step_the_host_stops_keeps_what_it_printed_so_far() {
    let mut fixture = working("claude").await;
    let actor = &mut fixture.actor;
    starts(actor, "cargo test", "execute", &json!({"command": "cargo test"}));
    prints(actor, "in_progress", &long("test 41"));
    actor.shut_down().await;
    assert_eq!(output_of(actor), Some(long("test 41")));
}

#[tokio::test]
async fn what_work_in_the_background_says_after_the_end_replaces_what_was_kept() {
    let mut fixture = working("claude").await;
    let actor = &mut fixture.actor;
    starts(actor, "Review the change", "think", &json!({"prompt": "review"}));
    prints(actor, "completed", &long("it runs in the background"));
    prints(actor, "completed", &long("its report"));
    assert_eq!(output_of(actor), Some(long("its report")));
    prints(actor, "completed", "a short report, which its entry has");
    assert_eq!(output_of(actor), None);
}

#[tokio::test]
async fn no_secret_stays_in_what_is_kept() {
    let token = format!("ghp_{}", "R8xK2mP9qL4vN7wT3yH6jB1cF5dG0sA2eZ8u");
    let mut fixture = working("claude").await;
    let actor = &mut fixture.actor;
    let body = format!("{}\ntoken {token}\nthe end", "word ".repeat(200));
    starts(actor, "mcp__github__create_issue", "other", &json!({"body": body, "apiKey": "sk-1"}));
    prints(actor, "completed", &long(&format!("token {token}\ndone")));
    let input = kept(actor, StepPart::Input).expect("long arguments").text;
    assert_eq!(
        input,
        json!({"body": format!("{}\n[withheld]\nthe end", "word ".repeat(200)), "apiKey": "••••"}).to_string()
    );
    assert_eq!(output_of(actor), Some(long("[withheld]\ndone")));
}

/// Half a key is no secret any rule knows.
#[test]
fn a_key_the_cut_falls_in_goes_whole() {
    let block =
        format!("-----BEGIN {0} KEY-----\n{1}\n-----END {0} KEY-----\n", "RSA PRIVATE", "MIIEow+x\n".repeat(200));
    let log = |before: usize| format!("{}\n{block}{}", "a".repeat(before), "b\n".repeat(MOST));
    for cut in [log(MOST / 2 - 900), log(MOST / 2 - block.len() + 10)] {
        let kept = within(&cut).text;
        assert!(!kept.contains("MIIEow") && kept.contains("[withheld]"), "{}", &kept[MOST / 2 - 100..MOST / 2 + 100]);
    }
    let log = format!("{}{block}{}", "a\n".repeat(MOST), "b".repeat(MOST / 2 - 900));
    assert!(!within(&log).text.contains("MIIEow"));
}

#[tokio::test]
async fn what_codync_keeps_elsewhere_or_read_on_another_computer_is_not_kept_again() {
    for (title, keeps) in [
        ("mcp__memory__search_history", false),
        ("mcp__memory__read_memory", false),
        ("mcp__chat__work_status", false),
        ("mcp__chat__recall_task", false),
        ("mcp__chat__report_conclusion", false),
        ("mcp__team__list_bots", false),
        ("mcp__remote__remote_bash", false),
        ("mcp__chat__dev_server_logs", true),
        ("mcp__browser__read", true),
        ("mcp__github__list_issues", true),
    ] {
        let mut fixture = working("claude").await;
        let actor = &mut fixture.actor;
        starts(actor, title, "other", &json!({"query": "word ".repeat(200)}));
        prints(actor, "completed", &long("the end"));
        assert_eq!(output_of(actor).is_some(), keeps, "{title}");
        assert_eq!(kept(actor, StepPart::Input).is_some(), keeps, "{title}");
    }
}

#[tokio::test]
async fn a_script_that_may_have_asked_codync_is_not_kept() {
    for (code, keeps) in [
        ("return await tools.github.list_issues({});", true),
        ("return await tools.chat.dev_server_logs({});", true),
        ("return await tools.memory.search_history({});", false),
        ("const said = await tools.memory.search_history({}); return said;", false),
        ("const file = await tools.remote.remote_read({}); return file;", false),
    ] {
        let mut fixture = working("opencode").await;
        let actor = &mut fixture.actor;
        starts(actor, "execute", "other", &json!({"code": code}));
        prints(actor, "completed", &long("the end"));
        assert_eq!(output_of(actor).is_some(), keeps, "{code}");
    }
    // The host that took the turn over never heard the script.
    let mut fixture = working("opencode").await;
    let actor = &mut fixture.actor;
    starts(actor, "execute", "other", &json!({"code": "return await tools.github.list_issues({});"}));
    actor.step_texts.clear();
    prints(actor, "completed", &long("the end"));
    assert_eq!(output_of(actor), None);
}

#[tokio::test]
async fn long_arguments_are_kept_unless_the_step_or_its_file_has_them() {
    let text = "word ".repeat(200);
    for (title, kind, input, keeps) in [
        ("mcp__github__create_issue", "other", json!({"body": text}), true),
        ("Run the script", "execute", json!({"command": text}), true),
        (text.as_str(), "execute", json!({"command": text}), false),
        ("Write notes.md", "edit", json!({"path": "notes.md", "content": text}), false),
        ("mcp__github__list_issues", "other", json!({"repo": "codync"}), false),
    ] {
        let mut fixture = working("claude").await;
        let actor = &mut fixture.actor;
        starts(actor, title, kind, &input);
        prints(actor, "completed", "ok");
        let whole = keeps.then(|| StepText { text: input.to_string(), left_out: 0 });
        assert_eq!(kept(actor, StepPart::Input), whole, "{title}");
    }
}

#[tokio::test]
async fn a_workflows_log_which_no_agent_looks_up_keeps_nothing() {
    let mut fixture = working("claude").await;
    let actor = &mut fixture.actor;
    // A log takes entries only while its step's row is there, which this turn has none of.
    let any = |tx: &rusqlite::Transaction<'_>| Ok(tx.execute_batch("DROP TRIGGER workflow_transcript_live")?);
    actor.hub.store.with_immediate(any).expect("a log without a run");
    actor.lane = Lane::main("thread-workflow-log-run1");
    starts(actor, "cargo test", "execute", &json!({"command": "cargo test"}));
    prints(actor, "completed", &long("the end"));
    assert_eq!(output_of(actor), None);
}
