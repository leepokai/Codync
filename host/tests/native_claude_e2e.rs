//! Codync's own Claude Code adapter (`codync-host agent-native claude`) on lines a real Claude Code wrote
//! (`fixtures/fake_claude.py` replays them), driven as the host drives a thread's agent: with background work
//! reported as tasks (`asyncTasks`).

#![cfg(unix)]
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

struct Adapter {
    child: Child,
    stdin: ChildStdin,
    lines: mpsc::Receiver<Value>,
    next: u64,
}

impl Adapter {
    /// The adapter on Claude Code replaying `capture`, with `env` (`fake_claude.py`'s and the adapter's settings).
    fn start(capture: &Path, env: &[(&str, &str)]) -> Self {
        let fake = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake_claude.py");
        let mut child = Command::new(env!("CARGO_BIN_EXE_codync-host"))
            .args(["agent-native", "claude"])
            .arg(fake)
            .env("FAKE_CLAUDE_LINES", capture)
            .envs(env.iter().copied())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("the adapter starts");
        let stdin = child.stdin.take().expect("piped");
        let stdout = child.stdout.take().expect("piped");
        let (tx, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if let Ok(value) = serde_json::from_str(&line)
                    && tx.send(value).is_err()
                {
                    break;
                }
            }
        });
        Self { child, stdin, lines, next: 0 }
    }

    fn send(&mut self, method: &str, params: &Value) -> u64 {
        self.next += 1;
        let line = json!({"jsonrpc": "2.0", "id": self.next, "method": method, "params": params});
        writeln!(self.stdin, "{line}").expect("the adapter reads");
        self.next
    }

    fn notify(&mut self, method: &str, params: &Value) {
        let line = json!({"jsonrpc": "2.0", "method": method, "params": params});
        writeln!(self.stdin, "{line}").expect("the adapter reads");
    }

    /// Lines until one matches `until` (included), within `within`.
    fn read_until(&self, within: Duration, until: impl Fn(&Value) -> bool) -> Vec<Value> {
        let mut seen = Vec::new();
        loop {
            let line =
                self.lines.recv_timeout(within).unwrap_or_else(|_| panic!("nothing more within {within:?}: {seen:#?}"));
            let done = until(&line);
            seen.push(line);
            if done {
                return seen;
            }
        }
    }

    /// Lines for `within`.
    fn read_for(&self, within: Duration) -> Vec<Value> {
        let end = std::time::Instant::now() + within;
        let mut seen = Vec::new();
        while let Some(left) = end.checked_duration_since(std::time::Instant::now()) {
            match self.lines.recv_timeout(left) {
                Ok(line) => seen.push(line),
                Err(_) => break,
            }
        }
        seen
    }

    /// `initialize` asking for tasks, a session, and one prompt: every line up to the prompt's answer.
    fn prompt(&mut self) -> Vec<Value> {
        let (_, id) = self.send_prompt();
        self.read_until(Duration::from_secs(10), |l| l["id"] == id)
    }

    /// `initialize` asking for tasks, a session, and one prompt sent: the session's id and the prompt's request id.
    fn send_prompt(&mut self) -> (Value, u64) {
        self.send_prompt_asking(&as_a_thread(), "go")
    }

    /// [`send_prompt`](Self::send_prompt) of `text`, with an `initialize` whose `_meta` is `asks`.
    fn send_prompt_asking(&mut self, asks: &Value, text: &str) -> (Value, u64) {
        let session = self.open_session(asks);
        let id =
            self.send("session/prompt", &json!({"sessionId": session, "prompt": [{"type": "text", "text": text}]}));
        (session, id)
    }

    /// `initialize` with `asks` as its `_meta`, then a session: the session's id.
    fn open_session(&mut self, asks: &Value) -> Value {
        let id = self.send("initialize", &json!({"protocolVersion": 1, "clientCapabilities": {"_meta": asks}}));
        self.read_until(Duration::from_secs(10), |l| l["id"] == id);
        let cwd = std::env::temp_dir();
        let id = self.send("session/new", &json!({"cwd": cwd, "mcpServers": []}));
        let session = self.read_until(Duration::from_secs(10), |l| l["id"] == id).pop().expect("answered");
        session["result"]["sessionId"].clone()
    }

    /// `session/set_config_option` `model` = `model`: its answer.
    fn set_model(&mut self, session: &Value, model: &str) -> Value {
        let params = json!({"sessionId": session, "configId": "model", "value": model});
        let id = self.send("session/set_config_option", &params);
        self.read_until(Duration::from_secs(10), |l| l["id"] == id).pop().expect("answered")
    }
}

impl Drop for Adapter {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// What the host's `initialize` asks for a thread's agent, and for a bot's own chat's.
fn as_a_thread() -> Value {
    json!({"jetbrains": {"air": {"capabilities": ["asyncTasks"]}}})
}

fn as_a_chat() -> Value {
    json!({"codync": {"ownTurns": true}})
}

const UNHEARD: &str = "crates/agent/src/native/fixtures/claude-2.1.337-background-unheard.jsonl";
const DROPPED: &str = "tests/fixtures/claude-background-dropped.jsonl";
/// The unheard capture's lines up to its first `result`, before Claude's own turn begins.
const UNHEARD_TO_RESULT: &str = "25";

fn capture(name: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(name)
}

fn task_updates(lines: &[Value]) -> Vec<(String, String)> {
    lines
        .iter()
        .map(|l| &l["params"]["update"])
        .filter_map(|u| {
            let what = u["taskType"].as_str().or(u["state"].as_str())?;
            Some((u["asyncTaskId"].as_str()?.to_owned(), format!("{}:{what}", u["sessionUpdate"].as_str()?)))
        })
        .collect()
}

fn said(lines: &[Value]) -> String {
    lines
        .iter()
        .map(|l| &l["params"]["update"])
        .filter(|u| u["sessionUpdate"] == "agent_message_chunk")
        .filter_map(|u| u["content"]["text"].as_str())
        .collect()
}

/// Background work that ends after the model's last request began (Claude Code 2.1.337): the turn's last words
/// ("started, will notify") were written without it, and Claude Code goes on with a turn of its own about it once the
/// turn ends. That turn is announced before the prompt's answer, so the host takes it as part of the turn and its
/// words, not the progress line, are the report.
#[test]
fn background_work_that_ends_unheard_holds_the_turn_for_claudes_own_turn() {
    if common::python_missing() {
        return;
    }
    let mut adapter = Adapter::start(&capture(UNHEARD), &[]);
    let turn = adapter.prompt();
    let updates = task_updates(&turn);
    let own = updates.iter().find(|(_, u)| u == "async_task_spawned:turn").map(|(id, _)| id.clone());
    let own = own.unwrap_or_else(|| panic!("Claude's own turn is announced before the answer: {updates:?}"));
    assert!(!updates.iter().any(|(id, u)| *id == own && u.starts_with("async_task_state_update")), "{updates:?}");
    assert_eq!(said(&turn), "STARTED, will notify");
    let after = adapter.read_until(Duration::from_secs(10), |l| {
        l["params"]["update"]["asyncTaskId"] == own.as_str() && l["params"]["update"]["state"] == "completed"
    });
    assert_eq!(said(&after), "REPORT after notification", "the own turn's words come before its end");
    let spawned = task_updates(&after).into_iter().filter(|(_, u)| u == "async_task_spawned:turn").count();
    assert_eq!(spawned, 0, "the turn that begins is the one announced");
}

/// #1329: a bot's own chat asks for the turns Claude begins by itself apart from its prompts': the prompt ends with its
/// own turn, and the next one is announced as it begins. It hears of the background work too, but not of the command
/// that ran in the foreground.
#[test]
fn a_chat_hears_of_claudes_background_work_and_of_each_turn_of_its_own_apart() {
    if common::python_missing() {
        return;
    }
    let mut adapter = Adapter::start(&capture(UNHEARD), &[]);
    let (_, id) = adapter.send_prompt_asking(&as_a_chat(), "go");
    let turn = adapter.read_until(Duration::from_secs(10), |l| l["id"] == id);
    assert_eq!(said(&turn), "STARTED, will notify");
    let kinds = |lines: &[Value]| task_updates(lines).into_iter().map(|(_, u)| u).collect::<Vec<_>>();
    assert_eq!(kinds(&turn), ["async_task_spawned:shell", "async_task_state_update:completed"]);
    let own = adapter.read_until(Duration::from_secs(10), |l| l["params"]["update"]["state"] == "completed");
    assert_eq!(said(&own), "REPORT after notification");
    assert_eq!(kinds(&own), ["async_task_spawned:turn", "async_task_state_update:completed"]);
}

/// The lines of a `/compact` sent as `asks`, on Claude Code replaying `fixture`, up to the prompt's answer and then up
/// to the end of the turn Claude began by itself.
fn compact(asks: &Value, fixture: &str) -> (Vec<Value>, Vec<Value>) {
    let fixture = capture(&format!("crates/agent/src/native/fixtures/claude-2.1.354-compact-{fixture}.jsonl"));
    let mut adapter = Adapter::start(&fixture, &[]);
    let (_, id) = adapter.send_prompt_asking(asks, "/compact Keep the running jobs");
    let answered = adapter.read_until(Duration::from_secs(10), |l| l["id"] == id);
    let over = |l: &Value| {
        let update = &l["params"]["update"];
        update["asyncTaskId"] == "claude-turn-1" && update["state"] == "completed"
    };
    let after = if answered.iter().any(over) { Vec::new() } else { adapter.read_until(Duration::from_secs(10), over) };
    (answered, after)
}

/// Where the compaction and the turn Claude began by itself stand in `lines`, in order.
fn course(lines: &[Value]) -> Vec<String> {
    let updates = lines.iter().map(|l| &l["params"]["update"]);
    updates
        .filter_map(|u| match u["sessionUpdate"].as_str()? {
            "compaction_update" => Some(format!("compaction {}", u["status"].as_str()?)),
            "async_task_spawned" => Some(format!("{} began", u["taskType"].as_str()?)),
            "async_task_state_update" if u["asyncTaskId"] == "claude-turn-1" => Some("turn ended".to_owned()),
            "async_task_state_update" => Some("shell ended".to_owned()),
            "agent_message_chunk" => u["content"]["text"].as_str().map(str::to_owned),
            _ => None,
        })
        .collect()
}

/// A background job that ends while Claude Code 2.1.354 compacts waits for the compaction: Claude begins its turn about
/// it once the `/compact` is answered (a thread hears of that turn just before, as at any turn's end).
#[test]
fn a_job_that_ends_during_a_compaction_is_answered_after_it() {
    if common::python_missing() {
        return;
    }
    let summarized =
        ["shell began", "compaction in_progress", "shell ended", "compaction completed", "compaction completed"];
    let (answered, after) = compact(&as_a_chat(), "job-ends");
    assert_eq!(course(&answered), summarized);
    assert_eq!(course(&after), ["turn began", "HEARD the job", "turn ended"]);
    let (answered, after) = compact(&as_a_thread(), "job-ends");
    assert_eq!(course(&answered), [&summarized[..], &["turn began"]].concat());
    assert_eq!(course(&after), ["HEARD the job", "turn ended"]);
}

/// A `/compact` that reaches Claude Code as it answers a job that just ended waits for that turn, which is Claude's own
/// and not the compaction's.
#[test]
fn a_turn_claude_owed_goes_before_a_compaction_as_its_own() {
    if common::python_missing() {
        return;
    }
    let (answered, _) = compact(&as_a_chat(), "own-turn-first");
    let expected = [
        "shell began",
        "shell ended",
        "turn began",
        "HEARD the job",
        "turn ended",
        "compaction in_progress",
        "compaction completed",
        "compaction completed",
    ];
    assert_eq!(course(&answered), expected);
}

/// A message that reaches Claude Code as it answers a job that just ended (one that waited for a compaction goes out
/// just then) is answered after that turn, which is told as Claude's own at its end, so the host doesn't run the two
/// answers together.
#[test]
fn a_message_sent_as_claudes_own_turn_begins_is_answered_apart_from_it() {
    if common::python_missing() {
        return;
    }
    let own_first = capture("crates/agent/src/native/fixtures/claude-2.1.354-compact-own-turn-first.jsonl");
    let own_first = std::fs::read_to_string(own_first).expect("the capture");
    let lines: Vec<&str> = own_first.lines().collect();
    let said = lines.iter().position(|l| l.contains(r#""type":"stream_event""#)).expect("the own turn's words");
    let over = lines.iter().position(|l| l.contains(r#""type":"result""#)).expect("the own turn's result");
    let read = json!({"type": "user", "message": {"role": "user", "content": "go"}, "isReplay": true,
        "uuid": "11111111-1111-4111-8111-111111111111"});
    let answer = lines[said..=over].join("\n").replace("HEARD the job", "ANSWER");
    let file = std::env::temp_dir().join(format!("own-turn-apart-{}.jsonl", std::process::id()));
    std::fs::write(&file, format!("{}\n{read}\n{answer}", lines[..=over].join("\n"))).expect("write the capture");

    for asks in [as_a_chat(), as_a_thread()] {
        let mut adapter = Adapter::start(&file, &[]);
        let (_, id) = adapter.send_prompt_asking(&asks, "go");
        let answered = adapter.read_until(Duration::from_secs(10), |l| l["id"] == id);
        let apart = ["shell began", "shell ended", "HEARD the job", "turn began", "turn ended", "ANSWER"];
        assert_eq!(course(&answered), apart);
    }
}

/// Claude Code 2.1.354 answers a `/compact` that failed with a successful `result` and says why in a line of the
/// command's own: the compaction is told as failed, and that line begins no turn of Claude's.
#[test]
fn a_failed_compaction_is_told_as_failed_and_the_job_beside_it_goes_on() {
    if common::python_missing() {
        return;
    }
    let (answered, after) = compact(&as_a_chat(), "failed");
    let why = said(&answered);
    assert!(why.starts_with("Error during compaction"), "{why}");
    assert_eq!(course(&answered), ["shell began", "compaction in_progress", "compaction failed", &why]);
    assert_eq!(course(&after), ["shell ended", "turn began", "HEARD the job", "turn ended"]);
}

/// A cancel while Claude works on a turn it began by itself interrupts that turn, as it does a prompt's.
#[test]
fn a_cancel_interrupts_a_turn_claude_began_by_itself() {
    if common::python_missing() {
        return;
    }
    // Up to the own turn's first words, with no `result` until the interrupt.
    let env = [("FAKE_CLAUDE_FIRST", "28"), ("FAKE_CLAUDE_INTERRUPTED", "1")];
    let mut adapter = Adapter::start(&capture(UNHEARD), &env);
    let (session, id) = adapter.send_prompt_asking(&as_a_chat(), "go");
    adapter.read_until(Duration::from_secs(10), |l| l["id"] == id);
    adapter.read_until(Duration::from_secs(10), |l| l["params"]["update"]["taskType"] == "turn");
    adapter.notify("session/cancel", &json!({"sessionId": session}));
    adapter.read_until(Duration::from_secs(10), |l| l["params"]["update"]["state"] == "completed");
}

/// Background work whose end the model heard within the turn: no turn of Claude's own follows, and none is announced.
#[test]
fn background_work_heard_within_the_turn_owes_no_turn() {
    if common::python_missing() {
        return;
    }
    let mut adapter =
        Adapter::start(&capture("crates/agent/src/native/fixtures/claude-2.1.337-background-heard.jsonl"), &[]);
    let mut lines = adapter.prompt();
    lines.extend(adapter.read_for(Duration::from_secs(1)));
    let updates = task_updates(&lines);
    assert!(!updates.iter().any(|(_, u)| u == "async_task_spawned:turn"), "{updates:?}");
    assert!(updates.iter().any(|(_, u)| u == "async_task_state_update:completed"), "{updates:?}");
}

/// #774: background work Claude Code drops without an end (it no longer lists it) ends as lost, so it doesn't stay
/// listed and hold the thread in the background phase.
#[test]
fn background_work_claude_stops_listing_ends_as_lost() {
    if common::python_missing() {
        return;
    }
    let mut adapter = Adapter::start(&capture(DROPPED), &[]);
    let updates = task_updates(&adapter.prompt());
    let started = updates.iter().find(|(_, u)| u == "async_task_spawned:shell").map(|(id, _)| id.clone());
    let started = started.unwrap_or_else(|| panic!("the background command is reported: {updates:?}"));
    assert!(updates.contains(&(started, "async_task_state_update:lost".into())), "{updates:?}");
}

/// The turn of its own Claude owes but never begins ends once its wait is over, with nothing more said.
#[test]
fn an_owed_turn_claude_never_begins_ends_after_its_wait() {
    if common::python_missing() {
        return;
    }
    let env = [("FAKE_CLAUDE_FIRST", UNHEARD_TO_RESULT), ("CODYNC_CLAUDE_OWN_TURN_START_SECS", "1")];
    let mut adapter = Adapter::start(&capture(UNHEARD), &env);
    let updates = task_updates(&adapter.prompt());
    let own = updates.iter().find(|(_, u)| u == "async_task_spawned:turn").map(|(id, _)| id.clone());
    let own = own.unwrap_or_else(|| panic!("Claude's own turn is announced: {updates:?}"));
    let after = adapter.read_until(Duration::from_secs(5), |l| l["params"]["update"]["asyncTaskId"] == own.as_str());
    assert_eq!(task_updates(&after).pop(), Some((own, "async_task_state_update:completed".into())));
    assert_eq!(said(&after), "");
}

/// #774: Claude Code exiting ends the background work it still ran as lost, and a turn of its own it owed as failed.
#[test]
fn claude_exiting_loses_its_background_work_and_fails_its_own_turn() {
    if common::python_missing() {
        return;
    }
    // The dropped capture up to its background command's start.
    let mut adapter = Adapter::start(&capture(DROPPED), &[("FAKE_CLAUDE_FIRST", "12"), ("FAKE_CLAUDE_EXIT", "1")]);
    let updates = task_updates(&adapter.prompt());
    assert!(updates.contains(&("bdf785tf1".into(), "async_task_state_update:lost".into())), "{updates:?}");
    let mut adapter =
        Adapter::start(&capture(UNHEARD), &[("FAKE_CLAUDE_FIRST", UNHEARD_TO_RESULT), ("FAKE_CLAUDE_EXIT", "1")]);
    let updates = task_updates(&adapter.prompt());
    let own = updates.iter().find(|(_, u)| u == "async_task_spawned:turn").map(|(id, _)| id.clone());
    let own = own.unwrap_or_else(|| panic!("Claude's own turn is announced: {updates:?}"));
    let after = adapter.read_until(Duration::from_secs(5), |l| l["params"]["update"]["asyncTaskId"] == own.as_str());
    assert_eq!(task_updates(&after).pop(), Some((own, "async_task_state_update:failed".into())));
    // Said why, so the host doesn't count the exit as a turn that failed with no reason.
    let end = after.last().expect("the own turn's end");
    assert_eq!(end["params"]["update"]["error"]["message"], "Claude Code exited", "{end:#}");
}

/// Claude's own turn that fails says why on its end, so the host can move to another agent.
#[test]
fn an_own_turn_that_fails_says_why() {
    if common::python_missing() {
        return;
    }
    let lines = std::fs::read_to_string(capture(UNHEARD)).expect("the capture");
    let mut lines: Vec<String> = lines.lines().map(str::to_owned).collect();
    let last = lines.iter().rposition(|l| l.contains(r#""type":"result""#)).expect("the own turn's result");
    let said = json!({"type": "assistant", "error": "rate_limit", "parent_tool_use_id": null,
        "message": {"content": [{"type": "text", "text": "You've hit your weekly limit"}]}});
    let failed = json!({"type": "result", "subtype": "error_during_execution", "is_error": true});
    lines.splice(last.., [said.to_string(), failed.to_string()]);
    let file = std::env::temp_dir().join(format!("own-turn-limit-{}.jsonl", std::process::id()));
    std::fs::write(&file, lines.join("\n")).expect("write the capture");

    let mut adapter = Adapter::start(&file, &[]);
    let mut updates = adapter.prompt();
    updates.extend(adapter.read_until(Duration::from_secs(10), |l| l["params"]["update"]["state"] == "failed"));
    let end = updates.last().expect("the own turn's end");
    assert_eq!(end["params"]["update"]["error"]["data"]["errorKind"], "rate_limit", "{end:#}");
}

/// A `/compact` on Claude Code 2.1.345 completes with its summary, never sent as the user's words.
#[test]
fn a_compaction_on_claude_2_1_345_carries_its_summary() {
    if common::python_missing() {
        return;
    }
    let mut adapter = Adapter::start(&capture("crates/agent/src/native/fixtures/claude-2.1.345-compact.jsonl"), &[]);
    let turn = adapter.prompt();
    let updates: Vec<&Value> = turn.iter().map(|l| &l["params"]["update"]).collect();
    let summary = updates
        .iter()
        .filter(|u| u["sessionUpdate"] == "compaction_update" && u["status"] == "completed")
        .find_map(|u| u["summary"]["text"].as_str());
    assert!(summary.is_some_and(|s| s.contains("Summary:")), "{updates:#?}");
    assert!(
        !updates.iter().any(|u| u["content"]["text"].as_str().is_some_and(|t| t.starts_with("This session"))
            && u["sessionUpdate"] != "compaction_update"),
        "{updates:#?}"
    );
}

/// A Stop during the `UserPromptSubmit` hooks (Claude Code 2.1.339): the message is dropped without its echo, and the
/// prompt answers `cancelled` at the interrupt's `result` instead of waiting for an echo until the host kills Claude.
#[test]
fn a_cancel_before_the_echo_answers_at_the_result() {
    if common::python_missing() {
        return;
    }
    let mut adapter = Adapter::start(&capture(UNHEARD), &[("FAKE_CLAUDE_HOOK_DROP", "1")]);
    let (session, id) = adapter.send_prompt();
    // Past the prompt's start, so the cancel stops its turn rather than crossing with it.
    assert!(adapter.read_for(Duration::from_millis(300)).iter().all(|l| l["id"] != id), "nothing answers yet");
    adapter.notify("session/cancel", &json!({"sessionId": session}));
    let answer = adapter.read_until(Duration::from_secs(2), |l| l["id"] == id).pop().expect("answered");
    assert_eq!(answer["result"]["stopReason"], "cancelled", "{answer:#}");
}

/// A Stop while Claude Code still has the message queued: the interrupt's answer lists it under `cancelled`, no turn
/// begins and no `result` comes, so the prompt answers `cancelled` at the interrupt's answer.
#[test]
fn a_cancel_of_a_queued_message_answers_at_the_interrupt() {
    if common::python_missing() {
        return;
    }
    let mut adapter = Adapter::start(&capture(UNHEARD), &[("FAKE_CLAUDE_QUEUED_DROP", "1")]);
    let (session, id) = adapter.send_prompt();
    assert!(adapter.read_for(Duration::from_millis(300)).iter().all(|l| l["id"] != id), "nothing answers yet");
    adapter.notify("session/cancel", &json!({"sessionId": session}));
    let answer = adapter.read_until(Duration::from_secs(2), |l| l["id"] == id).pop().expect("answered");
    assert_eq!(answer["result"]["stopReason"], "cancelled", "{answer:#}");
}

/// Claude Code started on a model's full id (a settings file's `model: claude-fable-5-2`) lists that id where its
/// alias was (Claude Code 2.1.354), yet still takes the alias: a bot set to `fable` starts on it (#1407), and a model
/// Claude Code refuses stays a missing model.
#[test]
fn an_alias_claude_code_lists_by_its_full_id_is_still_selected() {
    if common::python_missing() {
        return;
    }
    let models = json!([
        {"value": "default", "resolvedModel": "claude-opus-5-5", "displayName": "Default (recommended)"},
        {"value": "opus", "resolvedModel": "claude-opus-5-6", "displayName": "Opus 5.6"},
        {"value": "claude-fable-5-2", "resolvedModel": "claude-fable-5-2", "displayName": "Fable 5.2",
         "supportedEffortLevels": ["low", "high"]},
        {"value": "claude-fable-5-1", "resolvedModel": "claude-fable-5-1", "displayName": "Fable 5.1"},
    ])
    .to_string();
    let env = [("FAKE_CLAUDE_MODELS", models.as_str()), ("FAKE_CLAUDE_ALIASES", r#"{"fable": "claude-fable-5-2"}"#)];
    let mut adapter = Adapter::start(&capture(UNHEARD), &env);
    let session = adapter.open_session(&json!({}));
    let answer = adapter.set_model(&session, "fable");
    let options = answer["result"]["configOptions"].as_array().unwrap_or_else(|| panic!("selected: {answer:#}"));
    let model = options.iter().find(|o| o["id"] == "model").expect("a model option");
    assert_eq!(model["currentValue"], "claude-fable-5-2", "on the listed entry Claude Code runs: {answer:#}");
    assert!(options.iter().any(|o| o["id"] == "effort"), "with that model's efforts: {answer:#}");
    let refused = adapter.set_model(&session, "claude-gone-1");
    assert_eq!(refused["error"]["data"]["errorKind"], "model_not_found", "{refused:#}");
}

/// A Claude Code that quits (or hangs) at `set_model` refused nothing: its answer says so, or the host would read a
/// model the list doesn't name as one Claude Code dropped, and clear it from the bot.
#[test]
fn a_claude_code_that_quits_at_set_model_refused_no_model() {
    if common::python_missing() {
        return;
    }
    let mut adapter = Adapter::start(&capture(UNHEARD), &[("FAKE_CLAUDE_QUITS_ON", "fable")]);
    let session = adapter.open_session(&json!({}));
    let answer = adapter.set_model(&session, "fable");
    assert_eq!(answer["error"]["data"]["errorKind"], "no_answer", "{answer:#}");
}
