//! What a restarted host takes over from the last one (docs/architecture/agent-shim/handoff-state.md): the calls
//! made as it starts, the messages queued behind a turn, a stop the user asked for, and a thread's mode as its bot has
//! it, whether the last host stopped cleanly or crashed.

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

/// Stops `bot`'s turn as the user does, and waits until the host has noted it (the agent ignores the cancel: it would
/// finish once released). The call is answered before the bot takes the stop, so a host killed at once never knew of it.
async fn stop(host: &Host, bot: &str) {
    let db = rusqlite::Connection::open(host.home.join("codync.db")).expect("the host's store");
    let to_resume = || {
        let turn = "SELECT count(*) FROM durable WHERE kind = 'turn' AND key = ?1";
        db.query_row(turn, [bot], |row| row.get::<_, i64>(0)).expect("read the turn's row") == 1
    };
    assert!(to_resume(), "the next host would go on with a running turn");
    host.call("stop", json!({"botId": bot})).await;
    common::eventually("the stop is noted", Duration::from_secs(30), async || !to_resume()).await;
}

/// A call made from the moment the next host's port is bound is answered once that host is ready. A kept agent's Codync
/// servers (`codync-host mcp`, of the version the agent started with) call again only while nothing listens, so an
/// earlier refusal fails the agent's tool call.
#[tokio::test]
async fn a_call_made_while_the_next_host_starts_is_answered() {
    let mut host = Host::start().await;
    let hello =
        reqwest::Client::new().post(format!("{}/api/hello", host.base)).bearer_auth(&host.token).json(&json!({}));
    // Gone before the call is made, so the next host is the one that answers it.
    host.crash();
    let call = async {
        loop {
            match hello.try_clone().expect("its body is in memory").send().await {
                Err(e) if e.is_connect() => tokio::time::sleep(Duration::from_millis(1)).await,
                answer => return answer.expect("an answer"),
            }
        }
    };
    let (answer, ()) = tokio::join!(call, host.restart_on_same_port(|_| {}));
    assert_eq!(answer.status(), 200);
}

/// A message queued behind a running turn as the host stops, cleanly or crashed, runs after that turn, which the next
/// host takes over. It used to be marked failed at start.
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

/// A turn the user stopped as the host stops, cleanly or crashed, before its agent answered the stop, isn't left
/// running for the next host, which would let it go on; nor is it resumed.
#[tokio::test]
async fn a_turn_stopped_as_the_host_stops_doesnt_go_on_after_the_restart() {
    if common::python_missing() {
        return;
    }
    for crash in [false, true] {
        stopped_turn_stays_stopped(crash).await;
    }
}

async fn stopped_turn_stays_stopped(crash: bool) {
    let mut host = kept_host().await;
    let (bot, folder) = kept_bot(&host, json!({})).await;
    host.call("send", json!({"botId": bot, "text": "go"})).await;
    wait_for(&host, &bot, "the turn starts", says("Started.")).await;
    let pid = starts(&folder)[0].clone();
    stop(&host, &bot).await;

    if crash {
        host.crash();
    }
    host.restart(|_| {}).await;
    std::fs::write(folder.join("release"), "").expect("the test sets it up");
    common::eventually("the stopped turn's agent stops", Duration::from_secs(40), async || !common::alive(&pid)).await;
    idle(&host, &bot).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    let history = entries(&host, &bot).await;
    assert!(!history.iter().any(|e| says("Finished.")(e) || says("Resumed.")(e)), "crash {crash}: {history:#?}");
    if crash {
        return;
    }
    let log = std::fs::read_to_string(host.home.join("host.log")).expect("the test sets it up");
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
    stop(&host, &bot).await;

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
        .filter(|e| e["kind"] == "permission" && e["data"]["title"] == "Start dev server: web")
        .cloned()
        .collect()
}

/// A dev server's approval card waiting as the host stops, cleanly or crashed
/// (docs/architecture/agent-shim/stored-actions.md): the same card is still open on the next host, the user's
/// press starts the server once, and the agent's call, which waited through the restart, gets the result.
#[tokio::test]
async fn a_dev_server_card_waiting_across_a_host_restart_still_works() {
    if common::python_missing() {
        return;
    }
    for crash in [false, true] {
        let mut host = kept_host().await;
        let (bot, _) = kept_bot(&host, json!({})).await;
        let port = free_port();
        let start = json!({"command": common::port_server(port), "name": "web"});
        host.call("send", json!({"botId": bot, "text": format!("CHAT start_dev_server {start}")})).await;
        let card = wait_for(&host, &bot, "the card", |e| {
            dev_server_cards(std::slice::from_ref(e)).len() == 1 && e["data"]["status"] == "pending"
        })
        .await;

        if crash {
            host.crash();
        }
        host.restart_on_same_port(|_| {}).await;
        let after = entries(&host, &bot).await;
        let shown = after.iter().find(|e| e["id"] == card["id"]).expect("the card is in the chat");
        assert_eq!(shown["data"]["status"], "pending", "crash {crash}: the same card stays open: {shown}");
        host.call("respondPermission", json!({"entryId": card["id"], "optionId": "allow"})).await;
        let answer = wait_for(&host, &bot, "the call's answer", says("Answer: ")).await;
        assert!(answer["data"]["text"].as_str().unwrap().contains("\"reused\":false"), "{answer}");
        common::eventually("the server serves", Duration::from_secs(20), async || serves(port)).await;
        let servers = common::bot(&host.snapshot().await, &bot)["devServers"].as_array().unwrap().clone();
        assert_eq!(servers.len(), 1, "crash {crash}: started once");
        let stop = json!({"botId": bot, "name": "stop_dev_server", "arguments": {"id": servers[0]["id"]}});
        host.call("chatCall", stop).await;
        assert_eq!(dev_server_cards(&entries(&host, &bot).await).len(), 1, "crash: {crash}: no second card");
    }
}

/// Has the kept bot's agent ask to start a server on `port`, through its real chat helper; the card it waits on.
async fn asked_start(host: &Host, bot: &str, port: u16) -> Value {
    let start = json!({"command": common::port_server(port), "name": "web"});
    host.call("send", json!({"botId": bot, "text": format!("CHAT start_dev_server {start}")})).await;
    wait_for(host, bot, "the card", |e| {
        dev_server_cards(std::slice::from_ref(e)).len() == 1 && e["data"]["status"] == "pending"
    })
    .await
}

/// Stops the host (`crash`: SIGKILL; its agent stays either way), leaves every action in `state` as a host stopped
/// there would, and starts it again on its port.
async fn restart_at(host: &mut Host, crash: bool, state: &'static str) {
    if crash {
        host.crash();
    }
    host.restart_on_same_port(|home| {
        let db = rusqlite::Connection::open(home.join("codync.db")).expect("the database");
        db.execute("UPDATE actions SET state = ?1", [state]).expect("set");
        // As the press that moved it on left its card.
        let answered = "UPDATE entries SET data = json_set(data, '$.status', 'answered', '$.selected', 'allow')
            WHERE id IN (SELECT card FROM actions)";
        db.execute(answered, []).expect("answered");
    })
    .await;
}

fn action_state(host: &Host) -> String {
    let db = rusqlite::Connection::open(host.home.join("codync.db")).expect("the database");
    db.query_row("SELECT state FROM actions", [], |r| r.get(0)).expect("one action")
}

async fn stop_servers(host: &Host, bot: &str) {
    for server in common::bot(&host.snapshot().await, bot)["devServers"].as_array().expect("a list").clone() {
        let stop = json!({"botId": bot, "name": "stop_dev_server", "arguments": {"id": server["id"]}});
        host.call("chatCall", stop).await;
    }
}

/// An approval the last host recorded but never acted on (approved, not run) runs once on the next host, clean or
/// crashed, and the kept agent's call gets its result.
#[tokio::test]
async fn an_approved_dev_server_start_runs_once_on_the_next_host() {
    if common::python_missing() {
        return;
    }
    for crash in [false, true] {
        let mut host = kept_host().await;
        let (bot, _) = kept_bot(&host, json!({})).await;
        let port = free_port();
        asked_start(&host, &bot, port).await;
        restart_at(&mut host, crash, "approved").await;
        common::eventually("the server serves", Duration::from_secs(30), async || serves(port)).await;
        let answer = wait_for(&host, &bot, "the call's answer", says("Answer: ")).await;
        assert!(answer["data"]["text"].as_str().unwrap().contains("\"reused\":false"), "crash {crash}: {answer}");
        common::eventually("it ran", Duration::from_secs(30), async || action_state(&host) == "done").await;
        let servers = common::bot(&host.snapshot().await, &bot)["devServers"].as_array().unwrap().len();
        assert_eq!(servers, 1, "crash: {crash}: started once");
        stop_servers(&host, &bot).await;
    }
}

/// A start the last host was running when it stopped (executing) is checked by its key on the next host: the server
/// it made counts as done; with none it fails, saying to check before retrying, and nothing starts by itself.
#[tokio::test]
async fn a_dev_server_start_cut_off_while_it_ran_is_checked_rather_than_run_again() {
    if common::python_missing() {
        return;
    }
    for crash in [false, true] {
        // It never got to start the server.
        let mut host = kept_host().await;
        let (bot, _) = kept_bot(&host, json!({})).await;
        let port = free_port();
        asked_start(&host, &bot, port).await;
        restart_at(&mut host, crash, "executing").await;
        let check = |e: &Value| {
            e["kind"] == "notice" && e["data"]["text"].as_str().is_some_and(|t| t.contains("check before retrying"))
        };
        wait_for(&host, &bot, "the failure", check).await;
        assert_eq!(action_state(&host), "failed");
        assert!(!serves(port), "crash: {crash}: nothing started by itself");

        // It had started it: the next host finds that server.
        let port = free_port();
        let card = asked_start(&host, &bot, port).await;
        host.call("respondPermission", json!({"entryId": card["id"], "optionId": "allow"})).await;
        wait_for(&host, &bot, "the call's answer", |e| says("Answer: ")(e) && e["turn"] == card["turn"]).await;
        let db = rusqlite::Connection::open(host.home.join("codync.db")).expect("the database");
        db.execute("DELETE FROM actions WHERE state = 'failed'", []).expect("the first one cleared");
        drop(db);
        restart_at(&mut host, crash, "executing").await;
        common::eventually("found done", Duration::from_secs(30), async || action_state(&host) == "done").await;
        let failures = entries(&host, &bot).await.into_iter().filter(|e| check(e)).count();
        assert_eq!(failures, 1, "crash: {crash}: only the first failed");
        stop_servers(&host, &bot).await;
    }
}
