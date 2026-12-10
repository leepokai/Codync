//! A bot's routine runs give their MCP servers back, while its main chat keeps its conversation: through a real host
//! and `resource_agent.py`, whose every session holds a worker in a process group of its own. Unix only: on Windows the
//! agent's job holds every worker, and a worker that isn't Codync's keeps its agent (`background_work`).

#![cfg(unix)]
use common::host::Host;
use serde_json::{Value, json};
use std::time::Duration;

fn events(host: &Host, bot: &str) -> Vec<Value> {
    host.log(bot, "resources.jsonl")
}

async fn routine(host: &Host, bot: &str) -> String {
    routine_doing(host, bot, "Report once").await
}

async fn routine_doing(host: &Host, bot: &str, instruction: &str) -> String {
    let routine = json!({"botId": bot, "name": "Resource run", "instruction": instruction,
        "triggers": [{"type": "webhook"}], "timeoutSeconds": 30});
    host.call("saveRoutine", routine).await["routine"]["id"].as_str().expect("id is a string").to_owned()
}

/// Runs the routine and waits for it to succeed, the bot's `completed`th run to.
async fn run(host: &Host, bot: &str, routine: &str, completed: usize) {
    host.call("runRoutine", json!({"botId": bot, "id": routine})).await;
    succeeded(host, bot, completed).await;
}

/// Waits until `completed` of the bot's runs succeeded.
async fn succeeded(host: &Host, bot: &str, completed: usize) {
    common::eventually("the run succeeds", Duration::from_secs(30), async || {
        let listing = host.call("routines", json!({"botId": bot})).await;
        let runs = listing["runs"].as_array().expect("runs is a list");
        assert!(!runs.iter().any(|r| r["status"] == "failed"), "{listing}");
        runs.iter().filter(|r| r["status"] == "succeeded").count() >= completed
    })
    .await;
}

fn live(pid: &Value) -> bool {
    let out = std::process::Command::new("ps")
        .args(["-p", &pid.to_string(), "-o", "stat="])
        .output()
        .expect("run the command");
    out.status.success() && !String::from_utf8_lossy(&out.stdout).trim().starts_with('Z')
}

/// The workers (MCP servers) still running, of every session the agent opened.
fn live_workers(host: &Host, bot: &str) -> usize {
    events(host, bot).iter().filter(|r| r["event"] == "allocated" && live(&r["worker"])).count()
}

/// The session of every prompt the main chat sent, oldest first.
fn main_sessions(rows: &[Value]) -> Vec<Value> {
    let main =
        |r: &&Value| r["event"] == "prompt" && !r["text"].as_str().expect("text is a string").contains("Report once");
    rows.iter().filter(main).map(|r| r["session"].clone()).collect()
}

/// Each run is a thread on an agent of its own (`chat::work`): once it ends, that agent goes with its MCP servers,
/// whether or not the agent can close a session, and the main chat keeps its one conversation.
#[tokio::test]
async fn runs_leave_no_mcp_servers_behind_and_the_main_chat_keeps_its_conversation() {
    for (name, args) in [
        ("no-close", "--no-close --stubborn-workers"),
        ("close-failed", "--fail-close --stubborn-workers"),
        ("resume-only", "--resume-only --no-close"),
    ] {
        let host = Host::start().await;
        let bot = host.fixture_bot(name, "resource_agent.py", args).await;
        host.reply(&bot, "Main").await;
        let id = routine(&host, &bot).await;
        for n in 1..=2 {
            run(&host, &bot, &id, n).await;
            host.reply(&bot, "Continue").await;
            common::eventually("the run's agent ends with its workers", Duration::from_secs(30), async || {
                live_workers(&host, &bot) == 1
            })
            .await;
        }
        let main = main_sessions(&events(&host, &bot));
        assert!(main.iter().all(|s| *s == main[0]), "{name}: the main chat kept its conversation: {main:?}");
    }
}
