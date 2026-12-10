//! Grok Build's status-line negotiation through a real host: sessions ask for it when they open and when they
//! reopen after the agent process starts again, while other agents are not given Grok's vendor keys.

use common::host::Host;
use serde_json::json;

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
