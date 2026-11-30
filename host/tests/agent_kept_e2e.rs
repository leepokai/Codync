//! A real host restarting mid-turn: a turn on an agent its shim keeps (`agent::shim`) goes on in the same agent
//! process, with nothing repeated, and the next host takes it over; a host that crashes leaves no agent behind, and
//! its turn is resumed as before.

#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::host::Host;
use serde_json::{Value, json};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// A test host whose bots' agents run under shims.
async fn kept_host() -> Host {
    Host::start_with(&[("CODYNC_AGENT_SHIMS", OsStr::new("on"))]).await
}

async fn kept_bot(host: &Host) -> (String, PathBuf) {
    let bot = json!({
        "name": "Kept", "backend": "custom", "command": common::fixture_command("kept_agent.py", ""),
        "permission": "ask", "notify": false,
    });
    let id = host.call("createBot", bot).await["bot"]["id"].as_str().unwrap().to_owned();
    (id, common::folder(&host.home, "Kept"))
}

/// The pids its agent processes started with, in order.
fn starts(folder: &Path) -> Vec<String> {
    std::fs::read_to_string(folder.join("agent.pid")).unwrap_or_default().lines().map(str::to_owned).collect()
}

async fn entries(host: &Host, bot: &str) -> Vec<Value> {
    host.call("history", json!({"botId": bot})).await["entries"].as_array().unwrap().clone()
}

async fn wait_for(host: &Host, bot: &str, what: &str, pred: impl Fn(&Value) -> bool) -> Value {
    let mut found = None;
    common::eventually(what, Duration::from_mins(1), async || {
        found = entries(host, bot).await.into_iter().rev().find(|e| pred(e));
        found.is_some()
    })
    .await;
    found.unwrap()
}

fn says(text: &'static str) -> impl Fn(&Value) -> bool {
    move |e| e["kind"] == "agent" && e["data"]["text"].as_str().is_some_and(|t| t.contains(text))
}

async fn idle(host: &Host, bot: &str) {
    common::eventually("the turn ends", Duration::from_mins(1), async || {
        common::bot(&host.snapshot().await, bot)["status"] == "idle"
    })
    .await;
}

#[tokio::test]
async fn a_turn_goes_on_in_the_same_agent_across_a_host_restart() {
    if common::python_missing() {
        return;
    }
    let mut host = kept_host().await;
    let (bot, folder) = kept_bot(&host).await;
    host.call("send", json!({"botId": bot, "text": "go"})).await;
    wait_for(&host, &bot, "the turn starts", says("Started.")).await;
    let pid = starts(&folder)[0].clone();

    // Two hours in: a turn its agent still works on is taken over however long it has run.
    host.restart(|home| {
        let db = rusqlite::Connection::open(home.join("codync.db")).unwrap();
        let hours_ago = chrono::Utc::now().timestamp_millis() - 2 * 60 * 60 * 1000;
        db.execute("UPDATE kv SET v = ?1 WHERE k LIKE 'turn.inflight.%'", [hours_ago.to_string()]).unwrap();
    })
    .await;
    assert!(common::alive(&pid), "the agent kept working while no host ran");
    std::fs::write(folder.join("release"), "").unwrap();
    wait_for(&host, &bot, "the kept turn finishes", says("Finished.")).await;
    idle(&host, &bot).await;

    assert_eq!(starts(&folder), [pid.as_str()], "no second agent started");
    let history = entries(&host, &bot).await;
    let count = |text| history.iter().filter(|e| says(text)(e)).count();
    assert_eq!((count("Started."), count("Finished."), count("Resumed.")), (1, 1, 0), "{history:#?}");
    assert!(!history.iter().any(|e| e["kind"] == "notice" && e["data"]["style"] == "error"), "{history:#?}");

    // The next turn starts a process this host sets up, on the same session.
    host.call("send", json!({"botId": bot, "text": "again"})).await;
    common::eventually("the next turn starts", Duration::from_mins(1), async || starts(&folder).len() == 2).await;
    common::eventually("the kept agent stops", Duration::from_secs(40), async || !common::alive(&pid)).await;
    // Idle when the test's host stops, so it leaves nothing running.
    idle(&host, &bot).await;
}

#[tokio::test]
async fn a_permission_the_agent_waits_on_is_asked_again_after_a_restart() {
    if common::python_missing() {
        return;
    }
    let mut host = kept_host().await;
    let (bot, folder) = kept_bot(&host).await;
    host.call("send", json!({"botId": bot, "text": "ask"})).await;
    let pending = |e: &Value| e["kind"] == "permission" && e["data"]["status"] == "pending";
    let first = wait_for(&host, &bot, "the card", pending).await;

    host.restart(|_| {}).await;
    let card = wait_for(&host, &bot, "the card again", move |e| pending(e) && e["id"] != first["id"]).await;
    host.call("respondPermission", json!({"entryId": card["id"], "optionId": "allow"})).await;
    let reply = wait_for(&host, &bot, "the answer reaches the agent", says("Answered:")).await;
    assert!(reply["data"]["text"].as_str().unwrap().contains("\"allow\""), "{reply}");
    assert_eq!(starts(&folder).len(), 1, "no second agent started");
}

#[tokio::test]
async fn a_host_that_crashes_leaves_no_agent_and_its_turn_resumes() {
    if common::python_missing() {
        return;
    }
    let mut host = kept_host().await;
    let (bot, folder) = kept_bot(&host).await;
    host.call("send", json!({"botId": bot, "text": "go"})).await;
    wait_for(&host, &bot, "the turn starts", says("Started.")).await;
    let pid = starts(&folder)[0].clone();

    host.crash();
    common::eventually("the agent stops with its host", Duration::from_secs(40), async || !common::alive(&pid)).await;
    host.restart(|_| {}).await;
    wait_for(&host, &bot, "the turn resumes", says("Resumed.")).await;
    idle(&host, &bot).await;
    let started = starts(&folder);
    assert_eq!(started.len(), 2, "{started:?}");
    assert!(!common::alive(&pid));
}
