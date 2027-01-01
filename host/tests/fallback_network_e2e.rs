//! A fallback chain while the computer is offline: every agent would fail the same way, so the turn neither moves on
//! nor rests its agent; it waits for the network and goes out again from the top of the chain once it's back. The host
//! reads itself offline here while nothing listens on its probe port (`CODYNC_NET_PROBE`).

use common::host::Host;
use serde_json::{Value, json};
use std::ffi::OsStr;
use std::net::TcpListener;
use std::path::Path;
use std::time::{Duration, Instant};

fn agent(name: &str) -> String {
    common::fixture_command("relay_agent.py", name)
}

/// A host whose network probe is `port`, and the port: offline until something listens there.
async fn offline_host() -> (Host, u16) {
    let port = TcpListener::bind("127.0.0.1:0").expect("a free port").local_addr().expect("its address").port();
    let probe = format!("127.0.0.1:{port}");
    (Host::start_with(&[("CODYNC_NET_PROBE", OsStr::new(&probe))]).await, port)
}

/// The network is back: the probe port takes connections while the listener lives.
fn back_online(port: u16) -> TcpListener {
    TcpListener::bind(("127.0.0.1", port)).expect("the probe port is still free")
}

/// The newest of `entries` (from `fetch`) that `found` picks, within 30 s.
async fn wait_in<F, Fut>(what: &str, fetch: F, found: impl Fn(&Value) -> bool) -> Value
where
    F: Fn() -> Fut,
    Fut: Future<Output = Vec<Value>>,
{
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let entries = fetch().await;
        if let Some(e) = entries.iter().rev().find(|e| found(e)) {
            return e.clone();
        }
        assert!(Instant::now() < deadline, "no {what}: {entries:?}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

async fn chat(host: &Host, bot: &str) -> Vec<Value> {
    host.call("history", json!({"botId": bot})).await["entries"].as_array().expect("entries is a list").clone()
}

async fn thread(host: &Host, bot: &str, thread: &Value) -> Vec<Value> {
    let entries = host.call("threadEntries", json!({"botId": bot, "threadId": thread})).await;
    entries["entries"].as_array().expect("entries is a list").clone()
}

async fn bot_value(host: &Host, bot: &str) -> Value {
    let snapshot = host.snapshot().await;
    snapshot["bots"].as_array().expect("bots is a list").iter().find(|b| b["id"] == bot).cloned().expect("the bot")
}

/// The prompts agent `name` got in `folder`, oldest first.
fn prompts(folder: &Path, name: &str) -> Vec<String> {
    let log = std::fs::read_to_string(folder.join(format!("{name}.jsonl"))).unwrap_or_default();
    log.lines()
        .map(|l| serde_json::from_str::<Value>(l).expect("valid JSON"))
        .filter(|r| r["method"] == "session/prompt")
        .map(|r| r["params"]["prompt"][0]["text"].as_str().expect("a prompt is text").to_owned())
        .collect()
}

fn offline(e: &Value) -> bool {
    e["data"]["text"].as_str().is_some_and(|t| t.contains("This computer is offline"))
}

fn switched(entries: &[Value]) -> bool {
    entries.iter().any(|e| e["data"]["agentSwitch"].is_object())
}

fn fallbacks() -> Value {
    json!([{"backend": "codex", "command": agent("standin")}])
}

#[tokio::test]
async fn offline_the_chat_keeps_its_agent_and_goes_out_again_on_it_once_back_online() {
    let (host, port) = offline_host().await;
    let bot = json!({"name": "Relay", "backend": "custom", "command": agent("primary"), "connectors": [],
        "notify": false, "fallbacks": fallbacks()});
    let bot = host.call("createBot", bot).await["bot"]["id"].as_str().expect("an id").to_owned();
    let folder = host.workspace(&bot);
    std::fs::write(folder.join("primary.unreachable"), "").unwrap();

    host.call("send", json!({"botId": bot, "text": "Fix the build", "clientNonce": "n1"})).await;
    let notice = wait_in("the offline notice", || chat(&host, &bot), offline).await;
    assert_eq!(notice["data"]["style"], "error", "{notice}");
    assert!(notice["data"]["resend"].is_null(), "no time to promise: {notice}");
    assert!(!switched(&chat(&host, &bot).await), "the chain didn't move on");
    assert_eq!(prompts(&folder, "standin").len(), 0, "the fallback was never asked");
    let on = bot_value(&host, &bot).await;
    assert_eq!(on["resting"], json!([]), "nothing rests for the network: {on}");
    assert!(on["agentStep"].is_null(), "{on}");

    std::fs::remove_file(folder.join("primary.unreachable")).unwrap();
    let _online = back_online(port);
    wait_in("the reply", || chat(&host, &bot), |e| e["kind"] == "agent" && e["data"]["text"] == "primary answered")
        .await;
    let asked = prompts(&folder, "primary");
    assert_eq!(asked.len(), 2, "the failed try, and the one once back online: {asked:?}");
    assert!(asked[1].ends_with("Fix the build\n</user_message>"), "{asked:?}");
    assert!(!switched(&chat(&host, &bot).await));
    assert_eq!(prompts(&folder, "standin").len(), 0);
}

#[tokio::test]
async fn offline_a_threads_task_waits_for_the_network_and_carries_on_with_its_first_agent() {
    let (host, port) = offline_host().await;
    let bot = json!({"name": "Relay", "backend": "custom", "command": agent("primary"), "connectors": [],
        "notify": false, "fallbacks": fallbacks()});
    let bot = host.call("createBot", bot).await["bot"]["id"].as_str().expect("an id").to_owned();
    let folder = host.home.join("project");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("primary.unreachable"), "").unwrap();

    let started = host.call("startThread", json!({"botId": bot, "text": "Fix the build", "setup": {"cwd": folder}}));
    let task = started.await["taskId"].clone();
    let task_of = |work: &Value| work.as_array().and_then(|w| w.iter().find(|t| t["id"] == task)).cloned();
    let deadline = Instant::now() + Duration::from_secs(30);
    let waiting = loop {
        let work = bot_value(&host, &bot).await["work"].clone();
        if let Some(t) = task_of(&work).filter(|t| t["thread"].is_string()) {
            let entries = thread(&host, &bot, &t["thread"]).await;
            if entries.iter().any(offline) {
                break t;
            }
        }
        assert!(Instant::now() < deadline, "the thread never said it's offline: {work}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    assert_ne!(waiting["status"], "failed", "the task waits instead: {waiting}");
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let t = task_of(&bot_value(&host, &bot).await["work"]).expect("the task");
        if t["status"] == "working" && t["activity"] == "Waiting for the network to come back" {
            break;
        }
        assert!(Instant::now() < deadline, "the task never said it waits for the network: {t}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let entries = thread(&host, &bot, &waiting["thread"]).await;
    assert!(!switched(&entries), "the chain didn't move on: {entries:?}");
    assert_eq!(prompts(&folder, "standin").len(), 0);

    std::fs::remove_file(folder.join("primary.unreachable")).unwrap();
    let _online = back_online(port);
    wait_in(
        "the thread's reply",
        || thread(&host, &bot, &waiting["thread"]),
        |e| e["kind"] == "agent" && e["data"]["text"] == "primary answered",
    )
    .await;
    assert_eq!(prompts(&folder, "standin").len(), 0, "the fallback was never asked");
    let deadline = Instant::now() + Duration::from_secs(30);
    while task_of(&bot_value(&host, &bot).await["work"]).is_none_or(|t| t["status"] != "done") {
        assert!(Instant::now() < deadline, "the task never finished");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test]
async fn an_offline_fallback_start_after_a_limit_waits_and_retries_once_online() {
    let (host, port) = offline_host().await;
    let cfg = json!({"name":"Relay","backend":"custom","command":agent("primary"),
        "connectors":[],"notify":false,"fallbacks":fallbacks()});
    let bot = host.call("createBot", cfg).await["bot"]["id"].as_str().expect("an id").to_owned();
    let folder = host.workspace(&bot);
    std::fs::write(folder.join("primary.limit"), "").unwrap();
    std::fs::write(folder.join("standin.nostart"), "").unwrap();
    host.call("send", json!({"botId":bot,"text":"Check the build","clientNonce":"n1"})).await;
    wait_in("the offline notice after the primary hit its limit", || chat(&host, &bot), offline).await;
    assert_eq!(prompts(&folder, "standin").len(), 0);
    std::fs::remove_file(folder.join("standin.nostart")).unwrap();
    let _online = back_online(port);
    wait_in(
        "the fallback reply",
        || chat(&host, &bot),
        |e| e["kind"] == "agent" && e["data"]["text"] == "standin answered",
    )
    .await;
    assert_eq!(prompts(&folder, "standin").len(), 1);
}
