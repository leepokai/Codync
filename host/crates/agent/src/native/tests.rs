//! The readers on lines the real CLIs wrote (`fixtures/`, recorded against a scripted model server: Claude Code
//! 2.1.337 running `Bash` after a permission request, Claude Code 2.1.345 and 2.1.354 running `/compact` (cut from real
//! runs), Codex 0.174.0 running a command).

use super::*;
use crate::events::{
    Compaction, CompactionState, HookFailure, Task, TaskChange, TaskEnd, ToolContent, TurnEnd, TurnOutcome,
};
use serde_json::json;

const CLAUDE: &str = include_str!("fixtures/claude-2.1.337-tool-permission.jsonl");
const CODEX: &str = include_str!("fixtures/codex-0.174.0-command.jsonl");

fn lines(fixture: &str) -> impl Iterator<Item = Value> + '_ {
    fixture.lines().map(|l| serde_json::from_str(l).expect("fixtures hold one JSON object per line"))
}

fn claude_events(lines: impl Iterator<Item = Value>) -> Vec<Event> {
    let mut reader = claude::Reader::new();
    lines.flat_map(|l| reader.read(l).events).collect()
}

fn codex_events(lines: impl Iterator<Item = Value>) -> Vec<Event> {
    let mut reader = codex::Reader::new();
    lines.flat_map(|l| reader.read(l).events).collect()
}

fn tool(event: &Event) -> &ToolCall {
    match event {
        Event::ToolStarted(call) | Event::ToolUpdated(call) => call,
        other => panic!("expected a tool call, got {other:?}"),
    }
}

#[test]
fn claude_turn_reads_as_reasoning_text_a_tool_call_and_its_end() {
    let events = claude_events(lines(CLAUDE));
    assert_eq!(events[0], Event::Model { model: "claude-haiku-5-5".into() });
    assert_eq!(events[1], Event::Thought { text: "Run the command.".into() });
    assert_eq!(events[2], Event::Text { text: "Listing files.".into(), notice: None });

    let started = tool(&events[3]);
    assert!(matches!(events[3], Event::ToolStarted(_)));
    assert_eq!((started.id.as_str(), started.kind.as_deref()), ("toolu_1", Some("execute")));
    let input = tool(&events[4]);
    assert!(matches!(events[4], Event::ToolUpdated(_)));
    assert_eq!(input.title.as_deref(), Some("touch /home/user/scratch/ws/made.txt"));
    assert_eq!(input.input.as_ref().map(|i| &i["description"]), Some(&json!("run it")));
    let result = tool(&events[5]);
    assert_eq!(
        (result.status.as_deref(), result.content.as_deref()),
        (Some("completed"), Some(&[ToolContent::Text("(Bash completed with no output)".into())][..]))
    );

    assert_eq!(events[6], Event::Text { text: "Done.".into(), notice: None });
    assert!(matches!(&events[7], Event::Usage(u) if u.size == Some(1_000_000) && u.used == Some(12)));
    assert_eq!(
        events[8],
        Event::TurnEnded(TurnEnd {
            outcome: TurnOutcome::Completed,
            reason: Some("completed".into()),
            error: None,
            category: None
        })
    );
    assert_eq!(events.len(), 9);
}

#[test]
fn a_claude_transcript_without_streamed_events_still_reads_its_text() {
    // A session's transcript file holds the whole messages and no `stream_event` lines.
    let transcript = lines(CLAUDE).filter(|l| l["type"] != "stream_event");
    let texts: Vec<Event> = claude_events(transcript)
        .into_iter()
        .filter(|e| matches!(e, Event::Text { .. } | Event::Thought { .. }))
        .collect();
    assert_eq!(
        texts,
        [
            Event::Thought { text: "Run the command.".into() },
            Event::Text { text: "Listing files.".into(), notice: None },
            Event::Text { text: "Done.".into(), notice: None },
        ]
    );
}

#[test]
fn claude_keeps_every_line_even_unread_ones() {
    let mut reader = claude::Reader::new();
    let records: Vec<Record> = lines(CLAUDE).map(|l| reader.read(l)).collect();
    assert_eq!(records.len(), CLAUDE.lines().count());
    let permission = records.iter().find(|r| r.kind == "control_request").expect("the fixture asks permission");
    assert_eq!(permission.events, []);
    assert_eq!(permission.native["request"]["subtype"], "can_use_tool");
    let unknown = reader.read(json!({"type": "something_new", "session_id": "s"}));
    assert_eq!(
        (unknown.kind.as_str(), unknown.session.as_deref(), unknown.events.len()),
        ("something_new", Some("s"), 0)
    );
}

#[test]
fn a_subagents_tool_calls_name_their_agent_and_its_words_stay_out_of_the_reply() {
    let mut reader = claude::Reader::new();
    let words = reader.read(json!({"type": "assistant", "parent_tool_use_id": "toolu_agent", "message": {"id": "m9",
        "content": [{"type": "text", "text": "child says"}, {"type": "tool_use", "id": "toolu_c", "name": "Read",
        "input": {"file_path": "/a"}}]}}));
    assert_eq!(words.events.len(), 1);
    let call = tool(&words.events[0]);
    assert_eq!((call.parent.as_deref(), call.title.as_deref()), (Some("toolu_agent"), Some("Read /a")));
}

#[test]
fn claude_background_tasks_start_report_progress_once_and_end() {
    let mut reader = claude::Reader::new();
    let mut read = |line: Value| reader.read(line).events;
    let started = read(json!({"type": "system", "subtype": "task_started", "task_id": "b1", "task_type": "local_bash",
        "description": "npm run dev", "tool_use_id": "toolu_9"}));
    assert!(matches!(&started[0], Event::Task(t) if t.id == "b1"
        && t.change == TaskChange::Started { kind: crate::events::TaskKind::Shell,
            name: "npm run dev".into(), description: Some("npm run dev".into()), tool_call: Some("toolu_9".into()) }));
    let progress = json!({"type": "system", "subtype": "task_progress", "task_id": "b1", "description": "listening"});
    assert_eq!(read(progress.clone()).len(), 1);
    assert!(read(progress).is_empty(), "a repeated report says nothing new");
    let ended = read(json!({"type": "system", "subtype": "task_notification", "task_id": "b1", "status": "killed"}));
    assert!(matches!(&ended[0], Event::Task(t) if t.change == TaskChange::Ended(TaskEnd::Stopped)));
}

/// Up to the first `result` of a capture: whether a background task ended unheard there.
fn unheard_at_result(fixture: &str) -> bool {
    let mut reader = claude::Reader::new();
    for line in lines(fixture) {
        if line["type"] == "result" {
            return reader.take_unheard();
        }
        reader.read(line);
    }
    panic!("the capture has a result")
}

#[test]
fn a_background_end_after_the_last_request_is_unheard_and_one_before_it_isnt() {
    assert!(unheard_at_result(include_str!("fixtures/claude-2.1.337-background-unheard.jsonl")));
    assert!(!unheard_at_result(include_str!("fixtures/claude-2.1.337-background-heard.jsonl")));
}

/// Claude Code's `task_started` of a command, and its list of background tasks.
fn claude_task_started(id: &str, background: bool) -> Value {
    json!({"type": "system", "subtype": "task_started", "task_id": id, "task_type": "local_bash", "description": id,
        "is_backgrounded": background})
}

fn claude_tasks_listed(ids: &[&str]) -> Value {
    json!({"type": "system", "subtype": "background_tasks_changed",
        "tasks": ids.iter().map(|id| json!({"task_id": id})).collect::<Vec<_>>()})
}

#[test]
fn a_foreground_claude_command_is_told_only_once_it_goes_to_the_background() {
    let mut reader = claude::Reader::new();
    let mut read = |line: Value| reader.read(line).events;
    let report = |subtype: &str, id: &str, more: &str| json!({"type": "system", "subtype": subtype, "task_id": id, "description": more, "status": more});
    assert_eq!(read(claude_task_started("quick", false)), []);
    assert_eq!(read(report("task_progress", "quick", "half way")), []);
    assert_eq!(read(report("task_notification", "quick", "completed")), []);
    assert_eq!(read(claude_task_started("slow", false)), []);
    let moved = read(claude_tasks_listed(&["slow"]));
    assert!(
        matches!(&moved[..], [Event::Task(t)] if t.id == "slow" && matches!(t.change, TaskChange::Started { .. })),
        "{moved:?}"
    );
    assert_eq!(read(claude_tasks_listed(&["slow"])), [], "told once");
    let ended = read(report("task_notification", "slow", "completed"));
    assert!(matches!(&ended[..], [Event::Task(t)] if t.change == TaskChange::Ended(TaskEnd::Completed)), "{ended:?}");
    assert_eq!(read(report("task_notification", "slow", "completed")), [], "an end said twice is one");
    assert!(reader.take_unheard(), "the model hears of the one that went to the background");
}

#[test]
fn claude_background_work_it_stops_listing_or_exits_with_is_lost_but_a_foreground_command_isnt() {
    let mut reader = claude::Reader::new();
    let mut read = |line: Value| reader.read(line).events;
    let (start, listed) = (claude_task_started, claude_tasks_listed);
    read(start("bg", true));
    read(start("fg", false));
    read(start("later", true));
    assert!(read(start("bg", true)).is_empty(), "a repeated start is one");
    let lost = read(listed(&["later"]));
    assert!(matches!(&lost[..], [Event::Task(t)] if t.id == "bg" && t.change == TaskChange::Ended(TaskEnd::Lost)));
    assert!(read(listed(&["later"])).is_empty(), "a lost task ends once");
    read(start("paused", true));
    let paused = read(json!({"type": "system", "subtype": "task_updated", "task_id": "paused",
        "patch": {"status": "paused"}}));
    assert!(matches!(&paused[..], [Event::Task(t)] if t.change == TaskChange::Ended(TaskEnd::Stopped)));
    assert!(read(listed(&["later"])).is_empty(), "a paused task leaving the list isn't lost too");
    assert!(!reader.take_unheard(), "the model hears nothing of a stop, so no turn of its own is owed");
    assert_eq!(reader.lose_running(), ["later"], "Claude Code exited: what ran in the background goes");
    assert!(!reader.take_unheard());
}

#[test]
fn claude_compaction_starts_and_ends_under_one_id() {
    let mut reader = claude::Reader::new();
    let start = reader.read(json!({"type": "system", "subtype": "status", "status": "compacting"})).events;
    let again = reader.read(json!({"type": "system", "subtype": "status", "status": "compacting"})).events;
    let end = reader
        .read(json!({"type": "system", "subtype": "compact_boundary",
        "compact_metadata": {"trigger": "auto"}}))
        .events;
    assert_eq!(compactions(&start), [("claude-1", CompactionState::Running)]);
    assert_eq!(again, []);
    assert_eq!(compactions(&end), [("claude-1", CompactionState::Done)]);
}

fn compactions(events: &[Event]) -> Vec<(&str, CompactionState)> {
    events
        .iter()
        .filter_map(|e| if let Event::Compaction(c) = e { Some((c.id.as_str(), c.state)) } else { None })
        .collect()
}

/// Claude Code 2.1.354 answers a `/compact` that failed with a successful `result`: only its status says so.
#[test]
fn a_failed_claude_compaction_is_told_as_failed_and_the_next_one_takes_its_number() {
    let mut reader = claude::Reader::after(2);
    let mut read = |fixture: &str| lines(fixture).flat_map(|l| reader.read(l).events).collect::<Vec<_>>();
    let failed = read(include_str!("fixtures/claude-2.1.354-compact-failed.jsonl"));
    assert_eq!(compactions(&failed), [("claude-3", CompactionState::Running), ("claude-3", CompactionState::Failed)]);
    let next = read(include_str!("fixtures/claude-2.1.345-compact.jsonl"));
    let done = ("claude-3", CompactionState::Done);
    assert_eq!(compactions(&next), [("claude-3", CompactionState::Running), done, done], "as its transcript counts");
}

/// A background job that ends while Claude Code compacts is news to the summarized session: it owes a turn about it.
#[test]
fn a_job_that_ends_during_a_claude_compaction_is_still_unheard_at_its_end() {
    assert!(unheard_at_result(include_str!("fixtures/claude-2.1.354-compact-job-ends.jsonl")));
    assert!(!unheard_at_result(include_str!("fixtures/claude-2.1.354-compact-failed.jsonl")), "it still ran");
}

/// A model call that sent `context` tokens, then the end of its turn; the turn's reported context use.
fn claude_turn_use(reader: &mut claude::Reader, context: Option<u64>) -> Option<u64> {
    if let Some(context) = context {
        reader.read(json!({"type": "stream_event", "event": {"type": "message_start", "message": {"usage":
            {"input_tokens": 3, "cache_read_input_tokens": context - 3, "cache_creation_input_tokens": 0}}}}));
    }
    let end = reader.read(json!({"type": "result", "subtype": "success", "is_error": false,
        "modelUsage": {"claude-opus-5-5": {"contextWindow": 1_000_000}}}));
    end.events.into_iter().find_map(|e| match e {
        Event::Usage(usage) => Some(usage.used),
        _ => None,
    })?
}

#[test]
fn a_claude_compaction_turn_does_not_report_the_context_from_before_it() {
    let mut reader = claude::Reader::new();
    assert_eq!(claude_turn_use(&mut reader, Some(200_974)), Some(200_974));
    for line in lines(include_str!("fixtures/claude-2.1.345-compact.jsonl")).filter(|l| l["type"] != "result") {
        reader.read(line);
    }
    assert_eq!(claude_turn_use(&mut reader, None), None, "no model call has measured the summarized context yet");
    assert_eq!(claude_turn_use(&mut reader, Some(59_000)), Some(59_000), "the next turn's does");
}

#[test]
fn a_failed_claude_compaction_still_reports_the_context_it_left() {
    let mut reader = claude::Reader::new();
    claude_turn_use(&mut reader, Some(200_974));
    reader.read(json!({"type": "system", "subtype": "status", "status": "compacting"}));
    reader.read(json!({"type": "system", "subtype": "status", "status": null, "compact_result": "failed"}));
    assert_eq!(claude_turn_use(&mut reader, None), Some(200_974));
}

#[test]
fn a_failed_claude_result_carries_its_errors() {
    let mut reader = claude::Reader::new();
    let events = reader
        .read(json!({"type": "result", "subtype": "error_during_execution", "is_error": true,
        "errors": ["No conversation found with session ID x"]}))
        .events;
    assert_eq!(
        events,
        [Event::TurnEnded(TurnEnd {
            outcome: TurnOutcome::Failed,
            reason: None,
            error: Some("No conversation found with session ID x".into()),
            category: None,
        })]
    );
}

#[test]
fn a_claude_error_assistant_message_is_not_streamed_as_text_but_feeds_the_failed_result() {
    let mut reader = claude::Reader::new();
    let err_line = json!({
        "type": "assistant",
        "error": "rate_limit",
        "message": {"id": "m_err", "content": [{"type": "text", "text": "You've hit your 5-hour limit · resets 3:50am (Asia/Taipei)"}]}
    });
    assert_eq!(reader.read(err_line).events, [], "synthetic limit text must not overwrite progress notes");
    let ended = reader.read(json!({"type": "result", "subtype": "error_during_execution", "is_error": true})).events;
    assert_eq!(
        ended,
        [Event::TurnEnded(TurnEnd {
            outcome: TurnOutcome::Failed,
            reason: None,
            error: Some("You've hit your 5-hour limit · resets 3:50am (Asia/Taipei)".into()),
            category: Some("rate_limit".into()),
        })]
    );
    // The next turn starts clean: nothing of that failure is left.
    let next = reader.read(json!({"type": "result", "subtype": "success", "is_error": false})).events;
    assert_eq!(
        next,
        [Event::TurnEnded(TurnEnd { outcome: TurnOutcome::Completed, reason: None, error: None, category: None })]
    );
}

#[test]
fn a_claude_failed_result_s_own_error_wins_over_the_error_message() {
    let mut reader = claude::Reader::new();
    let err_line = json!({
        "type": "assistant",
        "error": "rate_limit",
        "message": {"id": "m_err", "content": [{"type": "text", "text": "API Error: 429"}]}
    });
    reader.read(err_line);
    let ended = reader
        .read(json!({"type": "result", "subtype": "success", "is_error": true, "result": "Rate limited by the API"}))
        .events;
    assert_eq!(
        ended,
        [Event::TurnEnded(TurnEnd {
            outcome: TurnOutcome::Failed,
            reason: None,
            error: Some("Rate limited by the API".into()),
            category: Some("rate_limit".into()),
        })]
    );
}

#[test]
fn a_claude_error_message_followed_by_a_successful_result_is_the_agent_s_text() {
    let mut reader = claude::Reader::new();
    let err_line = json!({
        "type": "assistant",
        "error": "overloaded",
        "message": {"id": "m_err", "content": [{"type": "text", "text": "Retried after an overload."}]}
    });
    assert_eq!(reader.read(err_line).events, []);
    let ended = reader.read(json!({"type": "result", "subtype": "success", "is_error": false})).events;
    assert_eq!(
        ended,
        [
            Event::Text { text: "Retried after an overload.".into(), notice: None },
            Event::TurnEnded(TurnEnd { outcome: TurnOutcome::Completed, reason: None, error: None, category: None }),
        ]
    );
}

#[test]
fn codex_turn_reads_as_a_command_text_usage_and_its_end() {
    let events = codex_events(lines(CODEX));
    assert_eq!(events[0], Event::Model { model: "fake-model".into() });
    assert_eq!(events[1], Event::UserText { text: "list files".into() });
    let started = tool(&events[2]);
    assert_eq!(
        (started.id.as_str(), started.kind.as_deref(), started.title.as_deref()),
        ("call_1", Some("execute"), Some("echo hi"))
    );
    let ended = tool(&events[3]);
    assert_eq!(ended.status.as_deref(), Some("completed"));
    assert_eq!(ended.content.as_deref(), Some(&[ToolContent::Text("hi\n".into())][..]));
    assert!(matches!(&events[4], Event::Usage(u) if u.used == Some(10) && u.size == Some(258_400)));
    assert_eq!(events[5], Event::Text { text: "Done.".into(), notice: None });
    assert!(matches!(events[6], Event::Usage(_)));
    assert_eq!(
        events[7],
        Event::TurnEnded(TurnEnd {
            outcome: TurnOutcome::Completed,
            reason: Some("completed".into()),
            error: None,
            category: None
        })
    );
    assert_eq!(events.len(), 8);
}

#[test]
fn codex_streams_command_output_and_leaves_a_subagent_threads_words_out() {
    let mut reader = codex::Reader::new();
    reader.read(json!({"method": "thread/started", "params": {"thread": {"id": "root", "parentThreadId": null}}}));
    let output = reader.read(json!({"method": "item/commandExecution/outputDelta",
        "params": {"threadId": "root", "itemId": "c1", "delta": "line\n"}}));
    assert_eq!(output.events, [Event::ToolOutput { id: "c1".into(), delta: "line\n".into() }]);
    let child = reader.read(json!({"method": "item/agentMessage/delta",
        "params": {"threadId": "child", "itemId": "m", "delta": "hi"}}));
    assert_eq!(child.session.as_deref(), Some("child"));
    assert_eq!(child.events, []);
    let interrupted = reader.read(json!({"method": "turn/completed",
        "params": {"threadId": "root", "turn": {"status": "interrupted", "error": null}}}));
    assert!(matches!(&interrupted.events[..], [Event::TurnEnded(t)] if t.outcome == TurnOutcome::Interrupted));
}

#[test]
fn a_codex_server_request_is_kept_for_the_session_to_answer() {
    let mut reader = codex::Reader::new();
    let request = reader.read(json!({"id": 7, "method": "item/commandExecution/requestApproval",
        "params": {"threadId": "t", "itemId": "c1", "command": "rm -rf build"}}));
    assert_eq!(request.kind, "item/commandExecution/requestApproval");
    assert_eq!(request.events, []);
}

#[test]
fn leaving_plan_mode_reads_as_a_mode_switch_a_plan_threads_gate_refuses() {
    let mut reader = claude::Reader::new();
    let asked = reader.read(json!({"type": "assistant", "message": {"id": "m1", "content": [
        {"type": "tool_use", "id": "toolu_p", "name": "ExitPlanMode", "input": {"plan": "1. Edit"}}]}}));
    let call = tool(&asked.events[0]);
    assert_eq!((call.kind.as_deref(), call.title.as_deref()), (Some("switch_mode"), Some("Approve Plan")));
}

#[test]
fn a_failed_codex_turn_names_its_category_as_an_acp_client_reads_it() {
    let mut reader = codex::Reader::new();
    let mut ended = |info: Value| {
        let line = json!({"method": "turn/completed", "params": {"threadId": "t", "turn": {"id": "u", "status": "failed",
            "error": {"message": "no", "codexErrorInfo": info}}}});
        match reader.read(line).events.pop() {
            Some(Event::TurnEnded(end)) => end.category,
            other => panic!("expected the turn's end, got {other:?}"),
        }
    };
    assert_eq!(ended(json!("usageLimitExceeded")).as_deref(), Some("usage_limit_exceeded"));
    assert_eq!(
        ended(json!({"httpConnectionFailed": {"httpStatusCode": 502}})).as_deref(),
        Some("http_connection_failed")
    );
}

#[test]
fn claudes_compaction_summary_finishes_the_compaction_instead_of_reading_as_the_users_words() {
    let mut reader = claude::Reader::new();
    reader.read(json!({"type": "system", "subtype": "compact_boundary"}));
    let events = reader
        .read(json!({"type": "user", "isCompactSummary": true,
            "message": {"role": "user", "content": "This session continues from an earlier one: …"}}))
        .events;
    assert!(
        matches!(&events[..], [Event::Compaction(c)] if c.state == CompactionState::Done
            && c.summary.as_deref().is_some_and(|s| s.starts_with("This session"))),
        "{events:?}"
    );
}

/// The summary a boundary names finishes the compaction, even without `isCompactSummary`.
#[test]
fn claudes_streamed_summary_named_by_the_boundary_finishes_the_compaction() {
    let events = claude_events(lines(include_str!("fixtures/claude-2.1.345-compact.jsonl")));
    let summaries: Vec<&str> = events
        .iter()
        .filter_map(|e| match e {
            Event::Compaction(c) => c.summary.as_deref(),
            _ => None,
        })
        .collect();
    assert!(
        matches!(&summaries[..], [s] if s.starts_with("This session is being continued") && s.contains("Summary:")),
        "{events:?}"
    );
    assert!(
        !events.iter().any(|e| matches!(e, Event::UserText { text } if text.starts_with("This session"))),
        "the summary isn't the user's words: {events:?}"
    );
}

/// A boundary that keeps no messages names no anchor: the summary is the synthetic user line that follows it.
#[test]
fn claudes_summary_after_a_boundary_without_an_anchor_finishes_the_compaction() {
    let events = claude_events(lines(include_str!("fixtures/claude-2.1.345-compact-no-anchor.jsonl")));
    let summaries: Vec<&str> = events
        .iter()
        .filter_map(|e| match e {
            Event::Compaction(c) => c.summary.as_deref(),
            _ => None,
        })
        .collect();
    assert!(matches!(&summaries[..], [s] if s.contains("Summary:")), "{events:?}");
    assert!(
        !events.iter().any(|e| matches!(e, Event::UserText { text } if text.starts_with("This session"))),
        "the summary isn't the user's words: {events:?}"
    );
}

#[test]
fn a_codex_mcp_call_is_titled_by_its_server_and_tool() {
    let item = json!({"type": "mcpToolCall", "id": "m1", "server": "linear", "tool": "list_issues",
        "status": "inProgress", "arguments": {}});
    let events =
        codex_events([json!({"method": "item/started", "params": {"threadId": "t", "item": item}})].into_iter());
    assert_eq!(tool(&events[0]).title.as_deref(), Some("linear.list_issues"));
}

#[test]
fn a_claude_hook_that_fails_is_told_and_one_that_refuses_or_passes_is_not() {
    let hook = |outcome: &str, exit: i64| {
        json!({"type": "system", "subtype": "hook_response", "hook_id": "h", "hook_name": "PreToolUse:Bash",
            "hook_event": "PreToolUse", "output": "x", "stdout": "", "stderr": "Cannot find module '/own/x.mjs'",
            "exit_code": exit, "outcome": outcome, "session_id": "s"})
    };
    let mut reader = claude::Reader::default();
    assert_eq!(
        reader.read(hook("error", 1)).events,
        [Event::HookFailed(HookFailure {
            event: "PreToolUse".to_owned(),
            exit_code: Some(1),
            error: "Cannot find module '/own/x.mjs'".to_owned(),
        })]
    );
    assert_eq!(reader.read(hook("error", 2)).events, []);
    assert_eq!(reader.read(hook("success", 0)).events, []);
}

#[test]
fn what_the_adapters_send_reads_back_as_the_same_events() {
    let events = [
        Event::Text { text: "hi".to_owned(), notice: None },
        Event::Thought { text: "hmm".to_owned() },
        Event::UserText { text: "do it".to_owned() },
        Event::ModeChanged { mode: Some("plan".to_owned()) },
        Event::HookFailed(HookFailure {
            event: "PreToolUse".to_owned(),
            exit_code: Some(127),
            error: "sh: ./guard: not found".to_owned(),
        }),
        Event::Task(Task { id: "t1".to_owned(), change: TaskChange::Ended(TaskEnd::Completed), error: None }),
        Event::Compaction(Compaction { id: "c1".to_owned(), state: CompactionState::Running, ..Compaction::default() }),
        Event::Compaction(Compaction {
            id: "c1".to_owned(),
            state: CompactionState::Done,
            summary: Some("the gist".to_owned()),
            error: None,
        }),
        Event::Compaction(Compaction {
            id: "c1".to_owned(),
            state: CompactionState::Failed,
            summary: None,
            error: Some("fetch failed".to_owned()),
        }),
    ];
    for event in events {
        let update = to_acp::update(&event).expect("an update for each");
        assert_eq!(Event::parse(&update), event);
    }
    let call = ToolCall {
        id: "c1".to_owned(),
        title: Some("ls".to_owned()),
        kind: Some("execute".to_owned()),
        status: Some("completed".to_owned()),
        content: Some(vec![ToolContent::Text("a b".to_owned())]),
        ..ToolCall::default()
    };
    let update = to_acp::update(&Event::ToolUpdated(Box::new(call.clone()))).expect("an update");
    let Event::ToolUpdated(read) = Event::parse(&update) else { panic!("a tool update: {update}") };
    assert_eq!(
        (read.id, read.title, read.kind, read.status, read.content),
        (call.id, call.title, call.kind, call.status, call.content)
    );
}

#[test]
fn a_claude_edit_carries_its_diff_and_file_for_a_preview() {
    let mut reader = claude::Reader::new();
    let events = reader
        .read(json!({"type": "assistant", "message": {"content": [{"type": "tool_use", "id": "e1", "name": "Edit",
            "input": {"file_path": "/w/a.rs", "old_string": "x", "new_string": "y"}}]}}))
        .events;
    let call = events.iter().find_map(|e| matches!(e, Event::ToolStarted(_) | Event::ToolUpdated(_)).then(|| tool(e)));
    let call = call.expect("the Edit call");
    assert_eq!(
        call.content,
        Some(vec![ToolContent::Diff {
            path: "/w/a.rs".to_owned(),
            old_text: "x".to_owned(),
            new_text: "y".to_owned()
        }])
    );
    assert_eq!(call.locations, Some(json!([{"path": "/w/a.rs"}])));
}

#[test]
fn a_resumed_claude_session_numbers_its_next_compaction_after_the_transcripts() {
    let mut reader = claude::Reader::after(2);
    let events = reader.read(json!({"type": "system", "subtype": "compact_boundary"})).events;
    assert_eq!(compactions(&events), [("claude-3", CompactionState::Done)]);
}

/// What a summary left is known at the next model call, before the rest of the turn fills the context again (#1626).
#[test]
fn claudes_first_model_call_after_a_compaction_says_what_it_left() {
    let mut reader = claude::Reader::new();
    let call = |reader: &mut claude::Reader, tokens: u64| {
        let usage = json!({"input_tokens": 10, "cache_read_input_tokens": tokens - 10, "output_tokens": 1});
        let start = json!({"type": "message_start", "message": {"usage": usage}});
        let events = reader.read(json!({"type": "stream_event", "event": start})).events;
        events.into_iter().filter_map(|e| if let Event::Usage(u) = e { u.used } else { None }).collect::<Vec<_>>()
    };
    assert_eq!(call(&mut reader, 169_000), [0; 0]);
    reader.read(json!({"type": "system", "subtype": "compact_boundary"}));
    assert_eq!(call(&mut reader, 154_000), [154_000]);
    assert_eq!(call(&mut reader, 160_000), [0; 0], "the rest is told as the turn ends");

    // Codync stops Claude Code after a compaction of its own: the reopened session's first call says it.
    let mut reopened = claude::Reader::after(1);
    assert_eq!(call(&mut reopened, 50_000), [50_000]);
    assert_eq!(call(&mut reopened, 110_000), [0; 0]);
}

#[test]
fn a_codex_file_change_carries_its_files_and_diff() {
    let item = json!({"type": "fileChange", "id": "f1", "status": "completed", "changes": [
        {"path": "/w/a.rs", "kind": {"type": "update"}, "diff": "--- a/w/a.rs\n+++ b/w/a.rs\n@@ -1,2 +1,3 @@\n keep\n-old\n+new\n+---\n"},
        {"path": "/w/b.rs", "kind": {"type": "add"}, "diff": "fresh\n"}]});
    let events =
        codex_events([json!({"method": "item/completed", "params": {"threadId": "t", "item": item}})].into_iter());
    let call = tool(&events[0]);
    assert_eq!(call.locations, Some(json!([{"path": "/w/a.rs"}, {"path": "/w/b.rs"}])));
    assert_eq!(
        call.content,
        Some(vec![
            ToolContent::Diff {
                path: "/w/a.rs".to_owned(),
                old_text: "keep\nold".to_owned(),
                new_text: "keep\nnew\n---".to_owned()
            },
            ToolContent::Diff { path: "/w/b.rs".to_owned(), old_text: String::new(), new_text: "fresh\n".to_owned() },
        ])
    );
}

#[test]
fn a_claude_write_diffs_against_the_file_it_overwrote() {
    let mut reader = claude::Reader::new();
    let result = |kind: &str, original: Value| {
        json!({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": "w1", "content": "ok"}]},
            "tool_use_result": {"type": kind, "filePath": "/w/a.md", "content": "new", "originalFile": original}})
    };
    let diffs = |events: Vec<Event>| tool(&events[0]).content.clone().unwrap_or_default()[1..].to_vec();
    let diff = |old: &str| ToolContent::Diff {
        path: "/w/a.md".to_owned(),
        old_text: old.to_owned(),
        new_text: "new".to_owned(),
    };
    assert_eq!(diffs(reader.read(result("update", json!("old"))).events), [diff("old")]);
    assert_eq!(diffs(reader.read(result("create", Value::Null)).events), [diff("")]);
    assert!(
        diffs(reader.read(result("update", Value::Null)).events).is_empty(),
        "too large: no diff, never a new file"
    );
}

#[test]
fn workflow_updates_keep_phase_and_agent_changes_but_never_previews() {
    let mut reader = claude::Reader::new();
    reader.read(json!({"type":"system","subtype":"task_started","task_id":"w1","task_type":"local_workflow","description":"Example"}));
    for state in ["start", "done"] {
        let out=reader.read(json!({"type":"system","subtype":"task_progress","task_id":"w1","description":"Check: Read",
            "workflow_progress":[{"type":"workflow_phase","index":1,"title":"Check"},
            {"type":"workflow_agent","index":1,"phaseIndex":1,"label":"Read","state":state,"model":"example","startedAt":99,"cached":true,"lastProgressAt":105,
             "promptPreview":"private","outputPreview":"private","unexpected":"private"}]}));
        let update = to_acp::update(&out.events[0]).unwrap();
        assert_eq!(update["workflowProgress"][1]["state"], state);
        assert_eq!(update["workflowProgress"][1]["lastProgressAt"], 105);
        assert_eq!(update["workflowProgress"][1]["cached"], true);
        assert_eq!(update["workflowProgress"][0]["title"], "Check");
        assert!(!update.to_string().contains("private"));
    }
}
