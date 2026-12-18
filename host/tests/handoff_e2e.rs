//! What a restarted host takes over from the last one (docs/plans/host-handoff-state.md): the messages queued behind a
//! turn, a stop the user asked for, and a thread's mode as its bot has it, whether the last host stopped cleanly or
//! crashed.

#![cfg(unix)]
use common::host::Host;
use serde_json::{Value, json};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::time::Duration;

async fn kept_host() -> Host {
    Host::start_with(&[("CODYNC_AGENT_SHIMS", OsStr::new("on"))]).await
}

async fn kept_bot(host: &Host, fields: Value) -> (String, PathBuf) {
    let mut bot = json!({"name": "Kept", "backend": "custom", "notify": false,
        "command": common::fixture_command("kept_agent.py", "")});
    bot.as_object_mut().expect("an object").extend(fields.as_object().expect("an object").clone());
    let id = host.call("createBot", bot).await["bot"]["id"].as_str().expect("id is a string").to_owned();
    (id, common::folder(&host.home, "Kept"))
}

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
    common::eventually("the bot is idle", Duration::from_mins(1), async || {
        common::bot(&host.snapshot().await, bot)["status"] == "idle"
    })
    .await;
}

/// A message queued behind a running turn as the host stops runs after that turn, on the next host: taken over (a
/// clean stop) or resumed (a crash). It used to be marked failed at start.
#[tokio::test]
async fn a_message_queued_behind_a_turn_runs_after_a_host_restart() {
    if common::python_missing() {
        return;
    }
    for crash in [false, true] {
        let mut host = kept_host().await;
        let (bot, folder) = kept_bot(&host, json!({})).await;
        host.call("send", json!({"botId": bot, "text": "go"})).await;
        wait_for(&host, &bot, "the turn starts", says("Started.")).await;
        let queued = host.call("send", json!({"botId": bot, "text": "later"})).await["entry"]["id"].clone();

        if crash {
            host.crash();
            let pid = starts(&folder)[0].clone();
            common::eventually("the agent stops with its host", Duration::from_secs(40), async || !common::alive(&pid))
                .await;
        }
        std::fs::write(folder.join("release"), "").unwrap();
        host.restart(|_| {}).await;
        wait_for(&host, &bot, "the queued message's reply", |e| {
            e["kind"] == "agent" && e["data"]["final"] == true && e["turn"].as_i64() > Some(1)
        })
        .await;
        idle(&host, &bot).await;
        let history = entries(&host, &bot).await;
        let message = history.iter().find(|e| e["id"] == queued).expect("the queued message is in the chat");
        assert_ne!(message["data"]["status"], "failed", "crash: {crash}: {message}");
        assert_ne!(message["data"]["status"], "queued", "crash: {crash}: {message}");
    }
}

/// A turn the user stopped as the host stops, before its agent answered the stop, isn't left running for the next host,
/// which would let it go on; nor is it resumed.
#[tokio::test]
async fn a_turn_stopped_as_the_host_stops_doesnt_go_on_after_the_restart() {
    if common::python_missing() {
        return;
    }
    let mut host = kept_host().await;
    let (bot, folder) = kept_bot(&host, json!({})).await;
    host.call("send", json!({"botId": bot, "text": "go"})).await;
    wait_for(&host, &bot, "the turn starts", says("Started.")).await;
    let pid = starts(&folder)[0].clone();
    // The agent ignores the cancel: it would finish once released.
    host.call("stop", json!({"botId": bot})).await;

    host.restart(|_| {}).await;
    std::fs::write(folder.join("release"), "").unwrap();
    common::eventually("the stopped turn's agent stops", Duration::from_secs(40), async || !common::alive(&pid)).await;
    idle(&host, &bot).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    let history = entries(&host, &bot).await;
    assert!(!history.iter().any(|e| says("Finished.")(e) || says("Resumed.")(e)), "{history:#?}");
    let log = std::fs::read_to_string(host.home.join("host.log")).unwrap();
    let stopped = log.lines().find(|l| l.contains("the agent stops with the host")).unwrap_or_default();
    assert!(stopped.contains("\"cancel\""), "the host said why the agent stopped with it: {stopped}");
}

/// The same stop where the agent runs without a shim (shims off, Windows): the agent stops with the host either way,
/// and the turn the user stopped isn't resumed by the next host.
#[tokio::test]
async fn a_turn_stopped_as_the_host_stops_isnt_resumed_without_a_shim() {
    if common::python_missing() {
        return;
    }
    let mut host = Host::start().await;
    let (bot, folder) = kept_bot(&host, json!({})).await;
    host.call("send", json!({"botId": bot, "text": "go"})).await;
    wait_for(&host, &bot, "the turn starts", says("Started.")).await;
    // The agent ignores the cancel: it would finish once released.
    host.call("stop", json!({"botId": bot})).await;

    host.restart(|_| {}).await;
    std::fs::write(folder.join("release"), "").unwrap();
    idle(&host, &bot).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    let history = entries(&host, &bot).await;
    assert!(!history.iter().any(|e| says("Finished.")(e) || says("Resumed.")(e)), "{history:#?}");
}

/// A thread whose row a previous host left in another mode than its bot's runs as its bot is set from the first
/// turn after the restart: its actor starts from the aligned row, not the stale one (`approvals_sync_failed` `stale`).
#[tokio::test]
async fn a_stale_threads_first_turn_after_a_restart_runs_in_its_bots_mode() {
    if common::python_missing() {
        return;
    }
    let mut host = Host::start().await;
    let command = common::fixture_command("kept_agent.py", "modes");
    let (bot, folder) = kept_bot(&host, json!({"command": command, "mode": "default"})).await;
    let thread = "thread-stale";
    host.restart(|home| {
        let db = rusqlite::Connection::open(home.join("codync.db")).unwrap();
        let config: String = db.query_row("SELECT config FROM bots WHERE id = ?1", [&bot], |r| r.get(0)).unwrap();
        let mut config: Value = serde_json::from_str(&config).unwrap();
        config["id"] = thread.into();
        config["threadOf"] = bot.clone().into();
        config["mode"] = "bypassPermissions".into();
        db.execute("INSERT INTO bots(id, rev, config) VALUES (?1, 1, ?2)", [thread, &config.to_string()]).unwrap();
        let task = json!([{"id": "t1", "title": "Stale", "brief": "go", "status": "working", "order": 0,
            "createdAt": 0, "startedAt": 1, "thread": thread}]);
        db.execute("INSERT INTO kv(k, v) VALUES (?1, ?2)", [format!("work.{bot}"), task.to_string()]).unwrap();
    })
    .await;
    std::fs::write(folder.join("release"), "").unwrap();
    host.call("send", json!({"botId": bot, "taskId": "t1", "text": "go"})).await;
    // Its reply reaches the bot's chat as the task's.
    wait_for(&host, &bot, "the thread's turn", says("Finished.")).await;

    let modes = std::fs::read_to_string(folder.join("modes.log")).unwrap_or_default();
    assert!(!modes.contains("bypassPermissions"), "the thread ran in the stale row's mode: {modes}");
    let db = rusqlite::Connection::open(host.home.join("codync.db")).unwrap();
    let mode: Option<String> =
        db.query_row("SELECT json_extract(config, '$.mode') FROM bots WHERE id = ?1", [thread], |r| r.get(0)).unwrap();
    assert_eq!(mode.as_deref(), Some("default"), "the row follows its bot");
}

fn free_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a free port");
    listener.local_addr().expect("a bound address").port()
}

fn serves(port: u16) -> bool {
    std::net::TcpStream::connect(("127.0.0.1", port)).is_ok()
}

fn dev_server_cards(history: &[Value]) -> Vec<Value> {
    history
        .iter()
        .filter(|e| e["kind"] == "permission" && e["data"]["title"] == "Start a dev server")
        .cloned()
        .collect()
}

/// A dev server's approval card waiting as the host stops (docs/plans/host-handoff-state.md, stored actions): after a
/// clean restart the same card is still open, the user's press starts the server once, and the agent's call, which
/// waited through the restart, gets the result. After a crash its agent went with the host: the card expires and
/// nothing starts, even when pressed.
#[tokio::test]
async fn a_dev_server_card_waiting_across_a_host_restart_still_works_or_expires_with_its_call() {
    if common::python_missing() {
        return;
    }
    for crash in [false, true] {
        let mut host = kept_host().await;
        let (bot, folder) = kept_bot(&host, json!({})).await;
        let port = free_port();
        let start = json!({"command": common::port_server(port), "name": "web"});
        host.call("send", json!({"botId": bot, "text": format!("CHAT start_dev_server {start}")})).await;
        let card = wait_for(&host, &bot, "the card", |e| {
            dev_server_cards(std::slice::from_ref(e)).len() == 1 && e["data"]["status"] == "pending"
        })
        .await;

        if crash {
            host.crash();
            let pid = starts(&folder)[0].clone();
            common::eventually("the agent stops with its host", Duration::from_secs(40), async || !common::alive(&pid))
                .await;
        }
        host.restart(|_| {}).await;
        let after = entries(&host, &bot).await;
        let shown = after.iter().find(|e| e["id"] == card["id"]).expect("the card is in the chat");
        if crash {
            assert_eq!(shown["data"]["status"], "expired", "{shown}");
            host.call("respondPermission", json!({"entryId": card["id"], "optionId": "allow"})).await;
            tokio::time::sleep(Duration::from_secs(2)).await;
            assert!(!serves(port), "a press on the expired card started nothing");
        } else {
            assert_eq!(shown["data"]["status"], "pending", "the same card stays open: {shown}");
            host.call("respondPermission", json!({"entryId": card["id"], "optionId": "allow"})).await;
            let answer = wait_for(&host, &bot, "the call's answer", says("Answer: ")).await;
            assert!(answer["data"]["text"].as_str().unwrap().contains("\"reused\":false"), "{answer}");
            common::eventually("the server serves", Duration::from_secs(20), async || serves(port)).await;
            let servers = common::bot(&host.snapshot().await, &bot)["devServers"].as_array().unwrap().clone();
            assert_eq!(servers.len(), 1, "started once");
            let stop = json!({"botId": bot, "name": "stop_dev_server", "arguments": {"id": servers[0]["id"]}});
            host.call("chatCall", stop).await;
        }
        assert_eq!(dev_server_cards(&entries(&host, &bot).await).len(), 1, "crash: {crash}: no second card");
    }
}
