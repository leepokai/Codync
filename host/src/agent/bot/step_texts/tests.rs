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

/// It says no more than that `c1` ended.
fn ends(actor: &mut Actor) {
    actor.on_update(Event::parse(&json!({"sessionUpdate": "tool_call_update", "toolCallId": "c1",
        "status": "completed"})));
}

fn step(actor: &Actor) -> Entry {
    actor.tools.values().next().and_then(|entry| actor.hub.store.entry(entry)).expect("the step")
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
    actor.on_update(Event::parse(&json!({"sessionUpdate": "tool_call_update", "toolCallId": "c1",
        "status": "in_progress", "rawInput": {"command": "cargo test", "cwd": "host"},
        "content": [{"type": "content", "content": {"type": "text", "text": long("test 41")}}]})));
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

fn key_block() -> String {
    format!("-----BEGIN {0} KEY-----\n{1}\n-----END {0} KEY-----\n", "RSA PRIVATE", "MIIEow+x\n".repeat(200))
}

/// Half a key is no secret any rule knows.
#[test]
fn a_key_the_cut_falls_in_goes_whole() {
    let block = key_block();
    let log = |before: usize| format!("{}\n{block}{}", "a".repeat(before), "b\n".repeat(MOST));
    for cut in [log(MOST / 2 - 900), log(MOST / 2 - block.len() + 10)] {
        let kept = within(&cut).text;
        assert!(!kept.contains("MIIEow") && kept.contains("[withheld]"), "{}", &kept[MOST / 2 - 100..MOST / 2 + 100]);
    }
    let log = format!("{}{block}{}", "a\n".repeat(MOST), "b".repeat(MOST / 2 - 900));
    assert!(!within(&log).text.contains("MIIEow"));
}

/// Where what is looked at for a cut ends, a key may end too: hidden lines before it must not bring that in.
#[test]
fn hidden_lines_bring_in_nothing_from_past_the_cut() {
    let (block, hidden) = (key_block(), format!("password is hunter22 {}\n", "a".repeat(2 * KEY_BLOCK)));
    let apart = "b".repeat(MOST / 2 + KEY_BLOCK - hidden.len() - 900);
    for log in [
        format!("{hidden}{apart}\n{block}{}", "c\n".repeat(MOST)),
        format!("{}{block}{apart}\n{hidden}", "c\n".repeat(MOST)),
    ] {
        let kept = within(&log).text;
        assert!(!kept.contains("MIIEow") && kept.contains("[withheld]"), "{}", kept.len());
    }
}

/// What hides a line is longer than a short password is.
#[test]
fn a_short_password_on_every_line_takes_no_text_past_the_most() {
    let kept = [MOST / 10, MOST].map(|lines| within(&format!("password is 1a2b\n{}the end", "1a2b\n".repeat(lines))));
    let sizes = kept.each_ref().map(|kept| kept.text.len());
    assert!(sizes.iter().all(|size| *size < MOST + 100), "{sizes:?}");
    for kept in kept {
        let missing = format!("\n… {} bytes weren't kept …\n", kept.left_out);
        let (start, end) = kept.text.split_once(&missing).expect("a cut");
        assert!(start.starts_with("[withheld]\n") && end.ends_with("\nthe end") && !kept.text.contains("1a2b"));
    }
}

/// Only its label tells a password from a word, and a long log says it once.
#[test]
fn a_password_one_end_names_is_hidden_at_the_other() {
    let middle = "a\n".repeat(MOST);
    for (start, end) in [("password is hunter22", "signed in: hunter22"), ("sign in: hunter22", "password is hunter22")]
    {
        let kept = within(&format!("{start}\n{middle}{end}\nthe end")).text;
        assert!(!kept.contains("hunter22") && kept.ends_with("\n[withheld]\nthe end"), "{start} … {end}");
    }
}

/// Arguments too long for a card are cut, and half a key is no secret any rule knows.
#[test]
fn a_key_in_arguments_too_long_to_keep_goes_whole() {
    let body = format!("{}\n{}{}", "a".repeat(1500), key_block(), "b\n".repeat(tool_input::MAX_CARD));
    let kept = arguments(&json!({"body": body}), &json!({"title": "mcp__github__create_issue"})).expect("kept").text;
    assert!(!kept.contains("MIIEow") && kept.contains("[withheld]"), "{kept}");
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
        ("mcp__remote_remote_bash", false),
        ("rg mcp__remote__remote_bash src", true),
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

/// A call of `server`'s `tool` as `agent` writes it: its id, its title and its arguments.
fn written(agent: &str, server: &str, tool: &str) -> (String, String, Value) {
    let (mut id, mut input) = ("c1".to_owned(), json!({}));
    let title = match agent {
        "antigravity" => {
            input = json!({"ServerName": server, "ToolName": tool, "Arguments": {}});
            format!("MCP Tool {tool}")
        }
        "copilot" => format!("{server}-{tool}"),
        "gemini" => {
            id = format!("mcp_{server}_{tool}__mcp_{server}_{tool}_1797765248548_0");
            format!("{tool}(path: notes.md)")
        }
        "goose" => format!("{server}: {} · notes.md", tool.replace('_', " ")),
        "hermes" => format!("mcp__editor_{server}_6050ea2f__{tool}"),
        "kilo" => format!("{server}_{tool}"),
        "qwen" => format!("{tool} ({server} MCP Server): {{}}"),
        other => unreachable!("{other} has no way of its own"),
    };
    (id, title, input)
}

/// No label is read for a tool Codync has no sentence for: `remote`'s, and a new one of another server.
#[tokio::test]
async fn a_tool_without_a_sentence_is_told_from_an_outside_one_on_every_agent() {
    let mut wrong = Vec::new();
    for agent in ["antigravity", "copilot", "gemini", "goose", "hermes", "kilo", "qwen"] {
        for (server, tool, kind, keeps) in [
            ("remote", "remote_read", "other", false),
            ("remote", "remote_bash", "execute", false),
            ("chat", "a_new_tool", "other", false),
            ("browser", "a_new_tool", "other", true),
            ("github", "list_issues", "other", true),
        ] {
            let mut fixture = working(agent).await;
            let actor = &mut fixture.actor;
            let (id, title, input) = written(agent, server, tool);
            actor.on_update(Event::parse(&json!({"sessionUpdate": "tool_call", "toolCallId": id, "title": title,
                "kind": kind, "status": "completed", "rawInput": input,
                "content": [{"type": "content", "content": {"type": "text", "text": long("the end")}}]})));
            if output_of(actor).is_some() != keeps {
                wrong.push(format!("{title} on {agent}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[tokio::test]
async fn a_script_that_may_have_asked_codync_is_not_kept() {
    for (code, keeps) in [
        ("return await tools.github.list_issues({});", true),
        ("return await tools.chat.dev_server_logs({});", true),
        ("return await tools.memory.search_history({});", false),
        ("const said = await tools.memory.search_history({}); return said;", false),
        ("const file = await tools.remote.remote_read({}); return file;", false),
        ("const mail = await tools.codync.check_inbox({}); return mail;", false),
    ] {
        let mut fixture = working("opencode").await;
        let actor = &mut fixture.actor;
        starts(actor, "execute", "other", &json!({"code": code}));
        prints(actor, "completed", &long("the end"));
        assert_eq!(output_of(actor).is_some(), keeps, "{code}");
    }
}

/// An agent says a script once: the host that takes the turn over has what the one before it kept.
#[tokio::test]
async fn a_script_from_before_a_restart_is_judged_by_all_of_it() {
    let long_script = |call: &str| format!("{}{call}", "// a line of the script\n".repeat(40));
    let (github, memory) = ("await tools.github.list_issues({});", "await tools.memory.search_history({});");
    for (code, lost, keeps) in [
        (github.to_owned(), false, true),
        (long_script(github), false, true),
        (long_script(memory), false, false),
        // A host from before this one kept only its start: the rest may have asked.
        (long_script(github), true, false),
    ] {
        let mut fixture = working("opencode").await;
        let actor = &mut fixture.actor;
        starts(actor, "execute", "other", &json!({"code": code}));
        actor.step_texts.clear();
        if lost {
            actor.hub.store.set_step_text(step(actor).seq, StepPart::Input, None).expect("forgotten");
        }
        prints(actor, "completed", &long("the end"));
        assert_eq!(output_of(actor).is_some(), keeps, "{code} {lost}");
    }
}

/// An agent says a call's arguments once, and may say no more at its end than that it ended.
#[tokio::test]
async fn what_the_host_before_heard_of_a_step_stays_unless_it_turns_out_to_be_a_copy() {
    for (renamed, keeps) in [(None, true), (Some("mcp__remote__remote_bash"), false)] {
        let mut fixture = working("claude").await;
        let actor = &mut fixture.actor;
        let input = json!({"body": "word ".repeat(200)});
        starts(actor, "mcp__github__create_issue", "other", &input);
        assert_eq!(kept(actor, StepPart::Input).map(|kept| kept.text), Some(input.to_string()), "while it runs");
        prints(actor, "in_progress", &long("test 41"));
        actor.shut_down().await;
        if let Some(title) = renamed {
            actor.on_update(Event::parse(&json!({"sessionUpdate": "tool_call_update", "toolCallId": "c1",
                "title": title})));
        }
        ends(actor);
        assert_eq!(kept(actor, StepPart::Input).is_some(), keeps, "{renamed:?}");
        assert_eq!(output_of(actor), keeps.then(|| long("test 41")), "{renamed:?}");
    }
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
