//! A real host restarting mid-turn: a turn on an agent its shim keeps (`agent::shim`) goes on in the same agent
//! process, with nothing repeated, and the next host takes it over; a host that crashes leaves no agent behind, and
//! its turn is resumed as before.

#![cfg(unix)]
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
        "notify": false,
    });
    let id = host.call("createBot", bot).await["bot"]["id"].as_str().expect("id is a string").to_owned();
    (id, common::folder(&host.home, "Kept"))
}

/// The pids its agent processes started with, in order.
fn starts(folder: &Path) -> Vec<String> {
    std::fs::read_to_string(folder.join("agent.pid")).unwrap_or_default().lines().map(str::to_owned).collect()
}

async fn entries(host: &Host, bot: &str) -> Vec<Value> {
    host.call("history", json!({"botId": bot})).await["entries"].as_array().expect("entries is a list").clone()
}

async fn wait_for(host: &Host, bot: &str, what: &str, pred: impl Fn(&Value) -> bool) -> Value {
    let mut found = None;
    common::eventually(what, Duration::from_mins(1), async || {
        found = entries(host, bot).await.into_iter().rev().find(|e| pred(e));
        found.is_some()
    })
    .await;
    found.expect("eventually returned only once it was found")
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
    // The reply it was streaming as the host stopped goes on in the same message, which ends the turn.
    let reply = history.iter().find(|e| says("Finished.")(e)).unwrap();
    assert!(says("Started.")(reply), "{history:#?}");
    assert_eq!(reply["data"]["final"], true, "{reply}");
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
    let again = wait_for(&host, &bot, "the card again", move |e| pending(e) && e["id"] != first["id"]).await;
    // Unanswered through a second restart too.
    host.restart(|_| {}).await;
    let card = wait_for(&host, &bot, "the card a third time", move |e| pending(e) && e["id"] != again["id"]).await;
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

#[tokio::test]
async fn a_kept_turn_that_cant_be_taken_over_stops_its_agent_and_resumes() {
    if common::python_missing() {
        return;
    }
    // The bot runs another agent now; the record can't be read.
    for change in [
        "UPDATE kv SET v = json_set(v, '$.backend', 'other') WHERE k LIKE 'agent.kept.%'",
        "UPDATE kv SET v = 'x' WHERE k LIKE 'agent.kept.%'",
    ] {
        let mut host = kept_host().await;
        let (bot, folder) = kept_bot(&host).await;
        host.call("send", json!({"botId": bot, "text": "go"})).await;
        wait_for(&host, &bot, "the turn starts", says("Started.")).await;
        let pid = starts(&folder)[0].clone();

        host.restart(|home| {
            let db = rusqlite::Connection::open(home.join("codync.db")).unwrap();
            assert_eq!(db.execute(change, []).unwrap(), 1, "{change}");
        })
        .await;
        wait_for(&host, &bot, "the turn resumes", says("Resumed.")).await;
        idle(&host, &bot).await;
        assert!(!common::alive(&pid), "{change}: the kept agent stopped before the turn resumed");
        assert_eq!(starts(&folder).len(), 2, "{change}");
    }
}

#[tokio::test]
async fn a_taken_over_turn_keeps_its_number_past_a_queued_message() {
    if common::python_missing() {
        return;
    }
    let mut host = kept_host().await;
    let (bot, folder) = kept_bot(&host).await;
    host.call("send", json!({"botId": bot, "text": "go with a tool"})).await;
    let started = wait_for(&host, &bot, "the turn starts", says("Started.")).await;
    // Queued behind the running turn, it holds the turn after it.
    host.call("send", json!({"botId": bot, "text": "later"})).await;

    host.restart(|_| {}).await;
    std::fs::write(folder.join("release"), "").unwrap();
    let tool = wait_for(&host, &bot, "the kept turn's tool call", |e| e["kind"] == "tool").await;
    assert_eq!(tool["turn"], started["turn"], "{tool}");
    assert_eq!(starts(&folder).len(), 1, "no second agent started");
}

#[tokio::test]
async fn a_switch_waiting_for_the_turn_stops_its_agent_and_the_turn_resumes() {
    if common::python_missing() {
        return;
    }
    let mut host = kept_host().await;
    let (bot, folder) = kept_bot(&host).await;
    host.call("send", json!({"botId": bot, "text": "go"})).await;
    wait_for(&host, &bot, "the turn starts", says("Started.")).await;
    let pid = starts(&folder)[0].clone();
    // Another command, same backend: the switch waits for the turn to end.
    host.call("updateBot", json!({"id": bot, "command": common::fixture_command("kept_agent.py", "switched")})).await;

    host.restart(|_| {}).await;
    wait_for(&host, &bot, "the turn resumes", says("Resumed.")).await;
    idle(&host, &bot).await;
    assert!(!common::alive(&pid), "the old agent stopped with the host");
    assert_eq!(starts(&folder).len(), 2);
}

#[tokio::test]
async fn a_scoped_mode_stop_waiting_for_the_turn_stops_its_agent_with_the_host() {
    if common::python_missing() {
        return;
    }
    let mut host = kept_host().await;
    let (bot, folder) = kept_bot(&host).await;
    host.call("send", json!({"botId": bot, "text": "go"})).await;
    wait_for(&host, &bot, "the turn starts", says("Started.")).await;
    let pid = starts(&folder)[0].clone();
    // The mode changes during the turn: the agent stops once the turn ends, which the next host wouldn't know.
    host.call("setScopedAgents", json!({"enabled": true})).await;

    host.restart(|_| {}).await;
    wait_for(&host, &bot, "the turn resumes", says("Resumed.")).await;
    idle(&host, &bot).await;
    assert!(!common::alive(&pid), "the old agent, started with the other mode's servers, stopped with the host");
    assert_eq!(starts(&folder).len(), 2);
}

/// Sets the scoped-mode flag the way `setScopedAgents` stores it, while no host runs (a change no actor handled).
fn set_scoped(home: &Path, on: bool) {
    let db = rusqlite::Connection::open(home.join("codync.db")).expect("the test database takes it");
    let set = "INSERT INTO kv(k, v) VALUES(?1, ?2) ON CONFLICT(k) DO UPDATE SET v = ?2";
    if on {
        db.execute(set, ["scopedAgentsEpoch", "synthetic-epoch-2"]).expect("the test database takes it");
    }
    db.execute(set, ["scopedAgents", if on { "1" } else { "0" }]).expect("the test database takes it");
}

fn drop_scope_field(home: &Path) {
    let db = rusqlite::Connection::open(home.join("codync.db")).expect("the test database takes it");
    let sql = "UPDATE kv SET v = json_remove(v, '$.scope') WHERE k LIKE 'agent.kept.%'";
    assert_eq!(db.execute(sql, []).expect("the test database takes it"), 1, "the record exists");
}

/// Starts a turn, stops the host in the middle of it with `change` made while it is down, and reports whether the
/// next host kept the same agent (`true`) or stopped it and resumed the turn (`false`).
async fn kept_after(scoped_first: bool, change: impl FnOnce(&Path)) -> bool {
    let mut host = kept_host().await;
    if scoped_first {
        host.call("setScopedAgents", json!({"enabled": true})).await;
    }
    let (bot, folder) = kept_bot(&host).await;
    host.call("send", json!({"botId": bot, "text": "go"})).await;
    wait_for(&host, &bot, "the turn starts", says("Started.")).await;
    let pid = starts(&folder)[0].clone();
    host.restart(change).await;
    // Released at once: a kept agent finishes the turn itself ("Finished."), and a stopped one is resumed ("Resumed.").
    std::fs::write(folder.join("release"), "").expect("the test database takes it");
    let mut kept = false;
    common::eventually("the kept turn finishes or is resumed", Duration::from_mins(1), async || {
        let history = entries(&host, &bot).await;
        kept = history.iter().any(says("Finished."));
        kept || history.iter().any(says("Resumed."))
    })
    .await;
    idle(&host, &bot).await;
    assert_eq!(starts(&folder).len(), if kept { 1 } else { 2 }, "{kept}: the agents started");
    assert!(kept || !common::alive(&pid), "the stale agent stopped");
    kept
}

#[tokio::test]
async fn a_kept_agent_started_under_another_scoped_mode_is_stopped_not_taken_over() {
    if common::python_missing() {
        return;
    }
    // Mode turned on while the host was down: the old agent holds the operator's servers.
    assert!(!kept_after(false, |home| set_scoped(home, true)).await, "turned on");
    // Turned off, or off and on again (a new epoch) while the host was down.
    assert!(!kept_after(true, |home| set_scoped(home, false)).await, "turned off");
    assert!(!kept_after(true, |home| set_scoped(home, true)).await, "a new epoch");
    // A record from before the field is the mode off: stopped once the mode is on.
    assert!(
        !kept_after(false, |home| {
            drop_scope_field(home);
            set_scoped(home, true);
        })
        .await
    );
}

#[tokio::test]
async fn a_kept_agent_in_an_unchanged_mode_is_still_taken_over() {
    if common::python_missing() {
        return;
    }
    assert!(kept_after(false, |_| {}).await, "mode off, unchanged");
    assert!(kept_after(true, |_| {}).await, "mode on, unchanged");
    // The default operation is unchanged for a record from before the field.
    assert!(kept_after(false, drop_scope_field).await, "an old record, mode off");
}
