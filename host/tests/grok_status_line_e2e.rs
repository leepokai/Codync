//! Grok Build's status-line negotiation through a real host: sessions ask for it when they open and when they
//! reopen after the agent process starts again, while other agents are not given Grok's vendor keys.

use common::host::Host;
use serde_json::json;

/// The two prompts of a conversation rolled over while its second was opening: the replacement session gets the
/// handoff, which describes only what the replaced session had actually heard.
fn assert_replacement_handoff(prompts: &[serde_json::Value]) {
    assert_eq!(prompts.len(), 2);
    assert_ne!(
        prompts[0]["params"]["sessionId"], prompts[1]["params"]["sessionId"],
        "the handoff must not be consumed by the session it replaces"
    );
    let text = prompts[1]["params"]["prompt"][0]["text"].as_str().expect("a prompt starts with text");
    let (_, carried) = text.split_once("<handoff>").expect("the replacement carries the handoff");
    let (handoff, prompt) = carried.split_once("</handoff>").expect("the handoff closes");
    assert!(handoff.contains("first"), "the old conversation is still represented: {text}");
    assert!(!handoff.contains("again"), "the unwritten turn is no part of the old conversation: {text}");
    assert!(prompt.contains("again"), "the user's words still follow the handoff: {text}");
}

#[tokio::test]
async fn grok_sessions_ask_for_the_status_line_on_open_and_reopen() {
    if common::python_missing() {
        return;
    }
    let mut host = Host::start().await;
    let bot = host.fixture_bot_with_backend("Grok-like", "grok", "instructions_agent.py", "grok").await;

    host.reply(&bot, "hello").await;
    let opened = host.requests(&bot, "session/new");
    assert_eq!(opened.len(), 1);
    assert_eq!(opened[0]["params"]["_meta"]["clientStatusLine"], true);
    let initializes = host.requests(&bot, "initialize");
    assert_eq!(initializes.len(), 1);
    assert!(initializes.iter().all(|r| r["params"]["clientCapabilities"]["_meta"]["x.ai/statusLine"] == true));

    host.restart(|_| {}).await;
    host.reply(&bot, "again").await;
    assert_eq!(host.requests(&bot, "session/new").len(), 1, "the conversation must reopen, not start over");
    let loaded = host.requests(&bot, "session/load");
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0]["params"]["_meta"]["clientStatusLine"], true);
    let initializes = host.requests(&bot, "initialize");
    assert_eq!(initializes.len(), 2);
    assert!(initializes.iter().all(|r| r["params"]["clientCapabilities"]["_meta"]["x.ai/statusLine"] == true));
}

/// Attaching to a resident session emits Grok's transient status before the `session/load` response. That reading is
/// live, not replayed history: the reopen drain keeps it and the model-independent window it carries.
#[tokio::test]
async fn grok_attach_status_survives_reopening_with_load() {
    if common::python_missing() {
        return;
    }
    let mut host = Host::start().await;
    let bot = host.fixture_bot_with_backend("Grok-like", "grok", "instructions_agent.py", "grok").await;
    host.reply(&bot, "hello").await;
    host.restart(|_| {}).await;

    host.reply(&bot, "again").await;
    assert_eq!(host.requests(&bot, "session/load").len(), 1);
    let shown = common::bot(&host.snapshot().await, &bot).clone();
    assert_eq!(shown["context"], json!({"used": 1200, "size": 600_000}));
}

/// The same negotiation and transient reading apply when the agent only supports `session/resume`.
#[tokio::test]
async fn grok_attach_status_survives_reopening_with_resume() {
    if common::python_missing() {
        return;
    }
    let mut host = Host::start().await;
    let bot = host.fixture_bot_with_backend("Grok-like", "grok", "instructions_agent.py", "grok-resume").await;
    host.reply(&bot, "hello").await;
    host.restart(|_| {}).await;

    host.reply(&bot, "again").await;
    assert_eq!(host.requests(&bot, "session/load").len(), 0);
    let resumed = host.requests(&bot, "session/resume");
    assert_eq!(resumed.len(), 1);
    assert_eq!(resumed[0]["params"]["_meta"]["clientStatusLine"], true);
    let shown = common::bot(&host.snapshot().await, &bot).clone();
    assert_eq!(shown["context"], json!({"used": 1200, "size": 600_000}));
}

/// A full attach-time reading rolls the reopened conversation over before its pending prompt, so the handoff is
/// carried by the replacement session rather than consumed by the session it replaces.
#[tokio::test]
async fn grok_attach_rollover_opens_the_fresh_session_before_prompting() {
    if common::python_missing() {
        return;
    }
    let mut host = Host::start().await;
    let bot = host.fixture_bot_with_backend("Grok-like", "grok", "instructions_agent.py", "grok-full").await;
    host.reply(&bot, "first").await;
    host.restart(|_| {}).await;

    host.reply(&bot, "again").await;
    assert_eq!(host.requests(&bot, "session/load").len(), 1);
    assert_eq!(host.requests(&bot, "session/new").len(), 2, "the rollover opens a replacement session");
    let prompts = host.requests(&bot, "session/prompt");
    assert_replacement_handoff(&prompts);
}

/// The same protection applies when only the agent process restarted: the last turn's session id must not make its
/// attach-time reading look already written into this turn.
#[tokio::test]
async fn grok_attach_rollover_after_the_agents_restart_uses_the_fresh_session() {
    if common::python_missing() {
        return;
    }
    let host = Host::start().await;
    let bot = host.fixture_bot_with_backend("Grok-like", "grok", "instructions_agent.py", "grok-full").await;
    host.reply(&bot, "first EXIT_AFTER").await;
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;

    host.reply(&bot, "again").await;
    assert_eq!(host.requests(&bot, "initialize").len(), 2, "the idle agent started again");
    assert_eq!(host.requests(&bot, "session/load").len(), 1);
    assert_eq!(host.requests(&bot, "session/new").len(), 2, "the rollover opens a replacement session");
    let prompts = host.requests(&bot, "session/prompt");
    assert_replacement_handoff(&prompts);
}

/// Grok may write the attach-time snapshot just after the reopen response. It is still before the prompt, so the
/// replacement session is prepared before the user's words go out.
#[tokio::test]
async fn grok_late_attach_status_rolls_over_before_prompting() {
    if common::python_missing() {
        return;
    }
    let mut host = Host::start().await;
    let bot = host.fixture_bot_with_backend("Grok-like", "grok", "instructions_agent.py", "grok-full-late").await;
    host.reply(&bot, "first").await;
    host.restart(|_| {}).await;

    host.reply(&bot, "again").await;
    assert_eq!(host.requests(&bot, "session/load").len(), 1);
    assert_eq!(host.requests(&bot, "session/new").len(), 2, "the rollover opens a replacement session");
    let prompts = host.requests(&bot, "session/prompt");
    assert_replacement_handoff(&prompts);
}

#[tokio::test]
async fn a_custom_command_is_not_given_groks_status_line_keys() {
    if common::python_missing() {
        return;
    }
    let host = Host::start().await;
    let bot = host.fixture_bot("Custom", "instructions_agent.py", "reporting").await;

    host.reply(&bot, "hello").await;
    let initialize = host.requests(&bot, "initialize");
    assert_eq!(initialize.len(), 1);
    assert!(initialize[0]["params"]["clientCapabilities"]["_meta"].get("x.ai/statusLine").is_none());
    let opened = host.requests(&bot, "session/new");
    assert_eq!(opened.len(), 1);
    assert!(opened[0]["params"]["_meta"].get("clientStatusLine").is_none());
}
