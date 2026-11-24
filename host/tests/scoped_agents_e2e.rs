//! Scoped agent access turned on and off while an agent runs, through a real host and a fixture agent: an agent at
//! rest stops its process at once, a busy one when its turn ends, and each resumes its session on its next turn with
//! the servers of the new mode (synthetic data only, a separate test host).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::eventually;
use common::host::Host;
use serde_json::{Value, json};
use std::time::Duration;

fn alive(pid: u64) -> bool {
    std::path::Path::new(&format!("/proc/{pid}")).exists()
}

/// The agent process (pid) that logged the latest request.
fn latest_pid(host: &Host, bot: &str) -> u64 {
    host.log(bot, "requests.jsonl").last().unwrap()["pid"].as_u64().unwrap()
}

/// The `CODYNC_HOME` of the `chat` server a session was opened with.
fn chat_home(request: &Value) -> String {
    let chat = request["params"]["mcpServers"].as_array().unwrap().iter().find(|s| s["name"] == "chat").unwrap();
    chat["env"].as_array().unwrap().iter().find(|e| e["name"] == "CODYNC_HOME").unwrap()["value"]
        .as_str()
        .unwrap()
        .to_owned()
}

async fn set_mode(host: &Host, enabled: bool) {
    host.call("setScopedAgents", json!({"enabled": enabled})).await;
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_running_agent_gives_up_the_old_mode_at_rest_or_when_its_turn_ends() {
    if common::python_missing() {
        return;
    }
    let host = Host::start().await;
    let bot = host.fixture_bot("Scoped", "dropping_servers_agent.py", "").await;
    host.reply(&bot, "one").await;
    let first = latest_pid(&host, &bot);
    let operator_home = chat_home(&host.requests(&bot, "session/new")[0]);

    // At rest: its process stops now, and the next turn resumes the session with the scoped servers.
    set_mode(&host, true).await;
    eventually("the idle agent stopped", Duration::from_secs(30), async || !alive(first)).await;
    host.reply(&bot, "two").await;
    let loaded = host.requests(&bot, "session/load");
    assert_eq!(loaded.len(), 1, "the session resumes in a new process");
    let second = latest_pid(&host, &bot);
    assert_ne!(first, second);
    assert_ne!(chat_home(&loaded[0]), operator_home, "its servers read the bot's own token folder");

    // Busy: the turn finishes under the old mode, then the process stops with no new message.
    host.call("send", json!({"botId": bot, "text": "SLOW"})).await;
    eventually("the slow turn began", Duration::from_secs(30), async || {
        host.requests(&bot, "session/prompt").len() == 3
    })
    .await;
    set_mode(&host, false).await;
    assert!(alive(second), "the turn in progress isn't cut off");
    eventually("the agent stopped after its turn", Duration::from_secs(30), async || !alive(second)).await;
    host.reply(&bot, "three").await;
    let loaded = host.requests(&bot, "session/load");
    assert_eq!(loaded.len(), 2, "the session resumes again");
    assert_eq!(chat_home(&loaded[1]), operator_home, "back to the operator's servers");
}
