use super::*;
use crate::api::devices::Caller;
use crate::hub::{BotStatus, Hub};
use crate::store::Store;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::Duration;

fn bot(cwd: &Path, id: &str) -> BotConfig {
    bot_with(cwd, id, "")
}

fn bot_with(cwd: &Path, id: &str, args: &str) -> BotConfig {
    let agent = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/team_agent.py");
    serde_json::from_value(json!({
        "id": id, "name": "Tester", "backend": "fixture", "cwd": cwd,
        "command": format!("{} {args}", codync_agent::shell::python(&agent)), "notify": false,
    }))
    .expect("valid bot")
}

/// A host with one fixture bot. `start()` is what lets the hub order entries; no bot turn is queued here.
fn hub(dir: &Path, cfg: &BotConfig) -> Arc<Hub> {
    let store = Store::open(&dir.join("test.db")).unwrap();
    store.save_bot(cfg).unwrap();
    let hub = Hub::new(
        store,
        "test-host".into(),
        crate::remote::identity::Identity::load_or_create(dir).unwrap(),
        "test-token".into(),
        19222,
    );
    hub.start().unwrap();
    hub
}

fn temp() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("codync-side-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn entry(hub: &Hub, bot_id: &str, kind: EntryKind, text: &str) {
    let data = json!({"text": text, "side": kind == EntryKind::Notice});
    hub.add_entry(&Lane::main(bot_id), kind, 1, &data).unwrap();
}

/// The first side notice in `bot`'s chat, once one lands.
async fn side_notice(hub: &Hub, bot: &str) -> Entry {
    tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            let entries = hub.store.history(bot, i64::MAX, 100).unwrap();
            if let Some(e) = entries.into_iter().find(|e| e.kind == "notice" && e.data["side"] == true) {
                break e;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the side notice lands in the chat")
}

#[test]
fn parses_a_side_command_and_leaves_everything_else_alone() {
    assert_eq!(parse("/side what did we finish?"), Some("what did we finish?"));
    assert_eq!(parse("  /side   what changed?  "), Some("what changed?"));
    assert_eq!(parse("/side"), Some(""), "an empty question is still the command");
    assert_eq!(parse("/side    "), Some(""));
    assert_eq!(parse("/sidebar is a component"), None, "another slash command");
    assert_eq!(parse("/sideswipe"), None);
    assert_eq!(parse("what about /side?"), None, "only at the start");
    assert_eq!(parse("hello"), None);
}

#[tokio::test]
async fn a_snapshot_shows_recent_messages_and_skips_side_lines_and_steps() {
    let dir = temp();
    let cfg = bot(&dir.join("a"), "a");
    let hub = hub(&dir, &cfg);
    entry(&hub, "a", EntryKind::User, "start the release");
    entry(&hub, "a", EntryKind::Agent, "the build is green");
    entry(&hub, "a", EntryKind::Tool, "cargo test output");
    entry(&hub, "a", EntryKind::Notice, "a previous side answer");
    entry(&hub, "a", EntryKind::User, "and then?");

    let all = snapshot_of(&hub.store, "a", 24).unwrap();
    assert_eq!(all, "User: start the release\nTester: the build is green\nUser: and then?");
    let last = snapshot_of(&hub.store, "a", 2).unwrap();
    assert_eq!(last, "Tester: the build is green\nUser: and then?", "the limit takes the newest lines");
    assert_eq!(snapshot_of(&hub.store, "a", 24).unwrap(), all, "reading the snapshot changes nothing");
    hub.shutdown().await;
    std::fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn an_empty_chat_asks_from_an_empty_snapshot() {
    let dir = temp();
    let cfg = bot(&dir.join("a"), "a");
    let hub = hub(&dir, &cfg);
    assert_eq!(snapshot_of(&hub.store, "a", 24).unwrap(), "");
    let p = prompt("", "what's done?", None);
    assert!(p.contains("No messages yet."));
    assert!(p.ends_with("Question: what's done?"));
    let p = prompt("", "why this one?", Some("we picked sqlite"));
    assert!(p.ends_with("The question replies to this message:\nwe picked sqlite\n\nQuestion: why this one?"));
    hub.shutdown().await;
    std::fs::remove_dir_all(&dir).ok();
}

/// `/side` never reaches the bot's actor: the bot stays idle, its own prompt log stays untouched, and the
/// throwaway agent's answer lands as a notice in the chat rather than as a turn in the bot's session.
#[tokio::test]
async fn a_side_question_runs_off_to_the_side_of_the_bot() {
    let dir = temp();
    let cwd = dir.join("a");
    std::fs::create_dir_all(&cwd).unwrap();
    let cfg = bot(&cwd, "a");
    let hub = hub(&dir, &cfg);
    let sent = crate::api::dispatch(&hub, &Caller::Local, "send", json!({"botId": "a", "text": "/side what's done?"}))
        .await
        .unwrap();
    let e = hub.store.entry(sent["entry"]["id"].as_str().unwrap()).unwrap();
    assert_eq!(e.data["status"], "sent", "a side question isn't queued behind a bot turn");
    assert_eq!(e.data["side"], true);

    let answer = side_notice(&hub, "a").await;
    let text = answer.data["text"].as_str().unwrap();
    assert!(text.contains("reply:"), "the throwaway agent answered: {text}");
    assert_eq!(hub.runtime("a").status, BotStatus::Idle, "the bot's actor never got a turn");
    assert!(!cwd.join("prompts.jsonl").exists(), "nothing was written to the bot's own session");
    let entries = hub.store.history("a", i64::MAX, 100).unwrap();
    assert_eq!(entries.iter().filter(|e| e.kind == "agent").count(), 0, "no agent turn in the main transcript");
    hub.shutdown().await;
    std::fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn an_empty_side_question_and_a_group_get_a_notice_not_an_agent_turn() {
    let dir = temp();
    let cwd = dir.join("a");
    std::fs::create_dir_all(&cwd).unwrap();
    let cfg = bot(&cwd, "a");
    let hub = hub(&dir, &cfg);
    let group: BotConfig = serde_json::from_value(json!({
        "id": "g", "name": "Crew", "kind": "group", "members": ["a"], "backend": "fixture", "cwd": cwd,
    }))
    .unwrap();
    hub.store.save_bot(&group).unwrap();

    for (bot_id, text, expected) in [("a", "/side", "Write a question"), ("g", "/side what's done?", "bot's own chat")]
    {
        let sent: Value =
            crate::api::dispatch(&hub, &Caller::Local, "send", json!({"botId": bot_id, "text": text})).await.unwrap();
        assert_eq!(sent["entry"]["data"]["status"], "sent");
        let entries = hub.store.history(bot_id, i64::MAX, 100).unwrap();
        let notice = entries.iter().find(|e| e.kind == "notice" && e.data["side"] == true).unwrap();
        assert!(notice.data["text"].as_str().unwrap().contains(expected), "{}", notice.data["text"]);
    }
    assert_eq!(hub.runtime("a").status, BotStatus::Idle);
    assert!(!cwd.join("prompts.jsonl").exists());
    hub.shutdown().await;
    std::fs::remove_dir_all(&dir).ok();
}

/// The side agent is offered no tool at all: it tries one anyway, and the answer says the session had none.
#[tokio::test]
async fn a_side_question_offers_its_agent_no_tool() {
    let dir = temp();
    let cwd = dir.join("a");
    std::fs::create_dir_all(&cwd).unwrap();
    let cfg = bot(&cwd, "a");
    let hub = hub(&dir, &cfg);
    crate::api::dispatch(&hub, &Caller::Local, "send", json!({"botId": "a", "text": "/side TRY_TOOL send a message"}))
        .await
        .unwrap();

    let answer = side_notice(&hub, "a").await.data["text"].as_str().unwrap().to_owned();
    assert!(answer.contains("tools: none"), "the session was opened with no tools: {answer}");
    assert!(answer.contains("servers: 0"), "no MCP server was offered: {answer}");
    assert!(answer.contains("attempted: refused"), "the tool call got nowhere: {answer}");
    let entries = hub.store.history("a", i64::MAX, 100).unwrap();
    assert_eq!(entries.iter().filter(|e| e.kind == "agent").count(), 0, "and nothing was said by the agent");
    hub.shutdown().await;
    std::fs::remove_dir_all(&dir).ok();
}

/// A harness whose sessions can't be opened without tools never runs one for `/side`: the bot says why.
#[tokio::test]
async fn a_bot_that_cannot_run_without_tools_is_told_so() {
    let dir = temp();
    let cwd = dir.join("a");
    std::fs::create_dir_all(&cwd).unwrap();
    let cfg = bot_with(&cwd, "a", "--no-claude");
    let hub = hub(&dir, &cfg);
    crate::api::dispatch(&hub, &Caller::Local, "send", json!({"botId": "a", "text": "/side what's done?"}))
        .await
        .unwrap();

    let answer = side_notice(&hub, "a").await.data["text"].as_str().unwrap().to_owned();
    assert_eq!(answer, NEEDS_CLAUDE);
    assert!(!cwd.join("prompts.jsonl").exists(), "no session ran, so there was no tool to use");
    hub.shutdown().await;
    std::fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn a_snapshot_pages_past_a_tool_heavy_turn() {
    let dir = temp();
    let cfg = bot(&dir.join("a"), "a");
    let hub = hub(&dir, &cfg);
    entry(&hub, "a", EntryKind::User, "run the whole suite");
    for _ in 0..500 {
        entry(&hub, "a", EntryKind::Tool, "a test ran");
    }
    assert_eq!(snapshot_of(&hub.store, "a", 24).unwrap(), "User: run the whole suite", "steps never crowd it out");
    hub.shutdown().await;
    std::fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn only_the_users_own_slash_side_is_a_command() {
    let dir = temp();
    let cfg = bot(&dir.join("a"), "a");
    let hub = hub(&dir, &cfg);
    let relayed =
        crate::chat::messages::save(&hub, &cfg, json!({"text": "/side note for later", "from": "host"})).unwrap();
    assert!(relayed.data["side"].is_null(), "what the host passes on reaches the bot as written");
    assert_eq!(relayed.data["status"], "queued");
    let typed = crate::chat::messages::save(&hub, &cfg, json!({"text": "/side what's left?"})).unwrap();
    assert_eq!(typed.data["side"], true);
    hub.shutdown().await;
    std::fs::remove_dir_all(&dir).ok();
}

/// A side question asked while the bot works, with a message queued behind it, joins the turn running now: the
/// queue, its turn and the running turn every client reads stay as they were.
#[tokio::test]
async fn a_side_question_during_a_turn_leaves_the_queue_and_the_running_turn() {
    let dir = temp();
    let cwd = dir.join("a");
    std::fs::create_dir_all(&cwd).unwrap();
    let cfg = bot(&cwd, "a");
    let hub = hub(&dir, &cfg);
    let main = Lane::main("a");
    hub.add_entry(&main, EntryKind::User, 5, &json!({"text": "run the suite", "status": "sent"})).unwrap();
    hub.add_entry(&main, EntryKind::Agent, 5, &json!({"text": "running it now", "final": false})).unwrap();
    let queued =
        hub.add_entry(&main, EntryKind::User, 6, &json!({"text": "then the docs", "status": "queued"})).unwrap();
    // A message the user took back while it waited: removed, so no client shows its turn.
    let gone = json!({"text": "never mind", "status": "cancelled", "removed": true});
    hub.add_entry(&main, EntryKind::User, 7, &gone).unwrap();

    let sent = crate::api::dispatch(&hub, &Caller::Local, "send", json!({"botId": "a", "text": "/side what's done?"}))
        .await
        .unwrap();
    assert_eq!(sent["entry"]["turn"], 5, "the question joins the running turn");
    assert_eq!(side_notice(&hub, "a").await.turn, 5, "and so does its answer");
    assert_eq!(hub.store.live_turn("a"), 5, "the running turn every client reads");
    let waiting = hub.store.queued_messages("a").unwrap();
    assert_eq!(
        waiting.iter().map(|e| (&e.id, e.turn)).collect::<Vec<_>>(),
        [(&queued.id, 6)],
        "the queue is untouched"
    );
    assert!(!cwd.join("prompts.jsonl").exists(), "the bot's own agent got no turn");
    hub.shutdown().await;
    std::fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn a_threads_slash_side_is_an_ordinary_message() {
    let dir = temp();
    let cfg = bot(&dir.join("a"), "a");
    let hub = hub(&dir, &cfg);
    let thread: BotConfig = serde_json::from_value(json!({
        "id": "thread-1", "name": "Tester", "backend": "fixture", "cwd": dir.join("a"), "threadOf": "a",
    }))
    .unwrap();
    let e = crate::chat::messages::save(&hub, &thread, json!({"text": "/side what's left?"})).unwrap();
    assert!(e.data["side"].is_null(), "a thread's words go to its agent as written");
    assert_eq!(e.data["status"], "queued");
    hub.shutdown().await;
    std::fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn a_read_only_side_question_uses_the_app_snapshot_and_history_without_writing_entries() {
    let dir = temp();
    let cwd = dir.join("a");
    std::fs::create_dir_all(&cwd).unwrap();
    let cfg = bot(&cwd, "a");
    let hub = hub(&dir, &cfg);
    let before = hub.store.history("a", i64::MAX, 100).unwrap();
    let context = [ContextLine { who: "User".into(), text: "first request".into() }];
    let history = [HistoryTurn { question: "what changed?".into(), answer: "the build is green".into() }];
    let answer = ask_read_only(&hub, "a", "TRY_ECHO why?", &context, &history, None).await.unwrap();
    assert!(answer.contains("User: first request"), "{answer}");
    assert!(answer.contains("Q: what changed?\nA: the build is green"), "{answer}");
    assert!(answer.contains("Question: TRY_ECHO why?"), "{answer}");
    let after = hub.store.history("a", i64::MAX, 100).unwrap();
    assert_eq!(after.len(), before.len(), "no entry is written");
    assert_eq!(after.iter().filter(|e| e.kind == "agent").count(), 0, "no agent turn");
    hub.shutdown().await;
    std::fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn a_group_side_question_answers_from_the_app_snapshot_without_writing_entries() {
    use axum::{Router, routing::post};

    async fn completions() -> axum::Json<Value> {
        axum::Json(json!({"choices": [{"message": {"content": "The group agreed on Friday."}}]}))
    }

    let app = Router::new().route("/v1/chat/completions", post(completions));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let dir = temp();
    let cwd = dir.join("g");
    std::fs::create_dir_all(&cwd).unwrap();
    let group: BotConfig = serde_json::from_value(json!({
        "id": "g", "name": "Crew", "kind": "group", "members": [], "backend": "codex", "cwd": cwd,
    }))
    .unwrap();
    let hub = hub(&dir, &group);
    let before = hub.store.history("g", i64::MAX, 100).unwrap().len();
    let context = [ContextLine { who: "User".into(), text: "when do we ship?".into() }];
    let fb = fallback::SideFallbackConfig::from_vars(Some(&format!("http://{addr}")), Some("group/fast"), None)
        .unwrap()
        .unwrap();
    let answer = ask_read_only_with(&hub, "g", "when?", &context, &[], None, Some(fb)).await.unwrap();
    assert_eq!(answer, "The group agreed on Friday.");
    assert_eq!(hub.store.history("g", i64::MAX, 100).unwrap().len(), before, "no entry written");
    server.abort();
    hub.shutdown().await;
    std::fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn a_remote_bot_side_question_answers_from_the_app_snapshot() {
    use axum::{Router, routing::post};

    async fn completions() -> axum::Json<Value> {
        axum::Json(json!({"choices": [{"message": {"content": "It runs on Oracle."}}]}))
    }

    let app = Router::new().route("/v1/chat/completions", post(completions));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let dir = temp();
    let cfg = bot(&dir.join("a"), "a");
    let hub = hub(&dir, &cfg);
    let context = [ContextLine { who: "User".into(), text: "where does it run?".into() }];
    let fb = fallback::SideFallbackConfig::from_vars(Some(&format!("http://{addr}")), Some("group/fast"), None)
        .unwrap()
        .unwrap();
    let answer = ask_read_only_with(&hub, "chief@oracle", "where?", &context, &[], None, Some(fb)).await.unwrap();
    assert_eq!(answer, "It runs on Oracle.");
    server.abort();
    hub.shutdown().await;
    std::fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn a_read_only_side_question_without_claude_or_fallback_says_unsupported() {
    let dir = temp();
    let cwd = dir.join("a");
    std::fs::create_dir_all(&cwd).unwrap();
    let cfg: BotConfig = serde_json::from_value(json!({
        "id": "c1", "name": "Codex", "backend": "codex", "cwd": &cwd, "notify": false,
    }))
    .unwrap();
    let hub = hub(&dir, &cfg);
    let err = ask_read_only_with(&hub, "c1", "why?", &[], &[], None, None).await.unwrap_err().to_string();
    assert!(err.contains("Claude Code"), "{err}");
    assert!(err.contains(fallback::ENV_URL), "{err}");
    hub.shutdown().await;
    std::fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn structured_quote_leads_prompt_expands_from_store_and_preserves_multiline_errors() {
    let dir = temp();
    let cwd = dir.join("a");
    std::fs::create_dir_all(&cwd).unwrap();
    let cfg = bot(&cwd, "a");
    let hub = hub(&dir, &cfg);
    let full_error = format!("Xingchi: loop detected\n{}\nstack tail", "detail ".repeat(90));
    let saved =
        hub.add_entry(&Lane::main("a"), EntryKind::Agent, 1, &json!({"text": full_error, "final": true})).unwrap();
    let context = [ContextLine { who: "User".into(), text: "unrelated earlier topic".into() }];
    let truncated_quote = SideQuote {
        id: Some(saved.id.clone()),
        author: Some("Tester".into()),
        text: full_error.chars().take(500).collect(),
        part: false,
    };
    let answer =
        ask_read_only(&hub, "a", "TRY_ECHO explain this?", &context, &[], Some(&truncated_quote)).await.unwrap();
    assert!(
        answer.starts_with(
            "PRIMARY FOCUS — QUOTED MESSAGE (the user is specifically asking about this message from Tester):"
        ),
        "{answer}"
    );
    assert!(answer.contains("stack tail"), "full stored text >500 chars preserved: {answer}");
    assert!(answer.contains("Question (about the quoted message above): TRY_ECHO explain this?"), "{answer}");

    let excerpt_quote =
        SideQuote { id: Some(saved.id), author: Some("Tester".into()), text: "loop detected".into(), part: true };
    let excerpt_answer =
        ask_read_only(&hub, "a", "TRY_ECHO why excerpt?", &context, &[], Some(&excerpt_quote)).await.unwrap();
    assert!(excerpt_answer.contains("selected excerpt from Tester"), "{excerpt_answer}");
    assert!(!excerpt_answer.contains("stack tail"), "part quote is not overwritten by full message");
    hub.shutdown().await;
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn failure_category_and_http_status_classify_fallback_and_agent_errors() {
    let timeout_err = anyhow::Error::new(fallback::SideFallbackError::Timeout);
    assert_eq!(failure_category(&timeout_err), "timeout");
    assert_eq!(http_status_of(&timeout_err), None);

    let unreachable_err = anyhow::Error::new(fallback::SideFallbackError::Unreachable);
    assert_eq!(failure_category(&unreachable_err), "unreachable");
    assert_eq!(http_status_of(&unreachable_err), None);

    let rate_limit_err = anyhow::Error::new(fallback::SideFallbackError::HttpStatus {
        status: 429,
        detail: Some("rate_limit_exceeded".into()),
    });
    assert_eq!(failure_category(&rate_limit_err), "http_status");
    assert_eq!(http_status_of(&rate_limit_err), Some(429));

    let bad_req_err = anyhow::Error::new(fallback::SideFallbackError::HttpStatus { status: 400, detail: None });
    assert_eq!(failure_category(&bad_req_err), "http_status");
    assert_eq!(http_status_of(&bad_req_err), Some(400));

    let unsupported = anyhow::anyhow!(
        "Side questions without tools need a Claude Code bot, or CODYNC_SIDE_FALLBACK_URL configured to an OpenAI-compatible tool-free endpoint."
    );
    assert_eq!(failure_category(&unsupported), "unsupported_agent");
    assert_eq!(http_status_of(&unsupported), None);
}
