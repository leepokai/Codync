//! Scoped agent access through a real host and a fixture agent, on a separate test host with synthetic data only:
//! turned on and off while an agent runs (an agent at rest stops its process at once, a busy one when its turn ends,
//! and each goes on with the servers of the new mode on its next turn, where it can reopen its session or not), and a
//! real `codync-host mcp chat` server calling the host with the bot token its folder holds.

#![expect(clippy::unwrap_used, clippy::expect_used, reason = "test code: a panic is the failure report")]

use common::eventually;
use common::host::Host;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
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

/// Whether the turn the fixture held ended normally (it writes the marker only once released, so an agent stopped
/// mid-turn never does).
fn finished(host: &Host, bot: &str) -> bool {
    host.workspace(bot).join("finished").exists()
}

/// Lets the turn the fixture holds (`SLOW`) end.
fn release(host: &Host, bot: &str) {
    std::fs::write(host.workspace(bot).join("release"), "").unwrap();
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
    release(&host, &bot);
    eventually("the slow turn ended normally", Duration::from_secs(30), async || finished(&host, &bot)).await;
    eventually("the agent stopped after its turn", Duration::from_secs(30), async || !alive(second)).await;
    host.reply(&bot, "three").await;
    let loaded = host.requests(&bot, "session/load");
    assert_eq!(loaded.len(), 2, "the session resumes again");
    assert_eq!(chat_home(&loaded[1]), operator_home, "back to the operator's servers");
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn an_agent_that_cannot_reopen_its_session_starts_a_new_one_in_the_new_mode() {
    if common::python_missing() {
        return;
    }
    let host = Host::start().await;
    let bot = host.fixture_bot("Scoped", "dropping_servers_agent.py", "noload").await;
    host.reply(&bot, "one").await;
    let first = latest_pid(&host, &bot);
    let operator_home = chat_home(&host.requests(&bot, "session/new")[0]);

    // At rest: its process stops now; with no session to reopen, the next turn opens a new one with the scoped servers.
    set_mode(&host, true).await;
    eventually("the idle agent stopped", Duration::from_secs(30), async || !alive(first)).await;
    host.reply(&bot, "two").await;
    assert!(host.requests(&bot, "session/load").is_empty(), "this agent can't reopen a session");
    let opened = host.requests(&bot, "session/new");
    assert_eq!(opened.len(), 2);
    let second = latest_pid(&host, &bot);
    assert_ne!(first, second);
    let scoped_home = chat_home(&opened[1]);
    assert_ne!(scoped_home, operator_home, "its servers read the bot's own token folder");

    // Busy: the turn finishes under the old mode, then the process stops with no new message.
    host.call("send", json!({"botId": bot, "text": "SLOW"})).await;
    eventually("the slow turn began", Duration::from_secs(30), async || {
        host.requests(&bot, "session/prompt").len() == 3
    })
    .await;
    set_mode(&host, false).await;
    release(&host, &bot);
    eventually("the slow turn ended normally", Duration::from_secs(30), async || finished(&host, &bot)).await;
    eventually("the agent stopped after its turn", Duration::from_secs(30), async || !alive(second)).await;
    host.reply(&bot, "three").await;
    let opened = host.requests(&bot, "session/new");
    assert_eq!(opened.len(), 3, "a new session again");
    assert_eq!(chat_home(&opened[2]), operator_home, "back to the operator's servers");
}

/// A running `codync-host mcp chat` server, spoken to over stdio as an agent does.
struct McpServer {
    child: Child,
    stdin: std::process::ChildStdin,
    lines: mpsc::Receiver<Value>,
    next_id: u64,
}

impl McpServer {
    /// Starts the `chat` server a session was opened with, with only the environment the host gave it.
    fn start(request: &Value) -> Self {
        Self::start_with(request, true)
    }

    /// As `start`; without `env_token` the server's own `CODYNC_TOKEN` is left out, so it reads the token file.
    fn start_with(request: &Value, env_token: bool) -> Self {
        let chat = request["params"]["mcpServers"].as_array().unwrap().iter().find(|s| s["name"] == "chat").unwrap();
        let args: Vec<&str> = chat["args"].as_array().unwrap().iter().map(|a| a.as_str().unwrap()).collect();
        let env = chat["env"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| env_token || e["name"] != "CODYNC_TOKEN")
            .map(|e| (e["name"].as_str().unwrap(), e["value"].as_str().unwrap()));
        let mut child = Command::new(chat["command"].as_str().unwrap())
            .args(args)
            .env_clear()
            .envs(env)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let stdin = child.stdin.take().unwrap();
        let stdout = child.stdout.take().unwrap();
        let (tx, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if let Ok(value) = serde_json::from_str::<Value>(&line) {
                    let _ = tx.send(value);
                }
            }
        });
        Self { child, stdin, lines, next_id: 0 }
    }

    fn request(&mut self, method: &str, params: &Value) -> Value {
        self.next_id += 1;
        let id = self.next_id;
        writeln!(self.stdin, "{}", json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})).unwrap();
        self.stdin.flush().unwrap();
        loop {
            let reply = self.lines.recv_timeout(Duration::from_secs(30)).expect("the server answers");
            if reply["id"] == id {
                return reply["result"].clone();
            }
        }
    }

    fn tool(&mut self, name: &str) -> Value {
        self.request("tools/call", &json!({"name": name, "arguments": {}}))
    }
}

impl Drop for McpServer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_chat_server_reaches_only_what_its_bot_token_allows_and_loses_it_with_the_mode() {
    if common::python_missing() {
        return;
    }
    let host = Host::start().await;
    let bot = host.fixture_bot("Scoped", "dropping_servers_agent.py", "").await;
    set_mode(&host, true).await;
    host.reply(&bot, "one").await;
    let request = host.requests(&bot, "session/new").pop().unwrap();
    let token_file = std::path::Path::new(&chat_home(&request)).join("token");
    let bot_token = std::fs::read_to_string(&token_file).unwrap();
    assert_ne!(bot_token.trim(), host.token, "the folder holds a bot token, never the operator's");

    let mut server = McpServer::start(&request);
    server.request("initialize", &json!({"protocolVersion": "2025-06-18"}));
    assert_ne!(server.tool("list_agents")["isError"], true, "an approved read works");
    for tool in ["add_task", "set_instructions", "start_dev_server", "made_up_tool"] {
        assert_eq!(server.tool(tool)["isError"], true, "{tool} is refused to a bot token");
    }

    // The mode off: the same server, with the same token, is refused.
    set_mode(&host, false).await;
    assert_eq!(server.tool("list_agents")["isError"], true, "the token stops working with the mode");

    // A token with no authority behind it is refused too, while the mode is on again.
    set_mode(&host, true).await;
    std::fs::write(&token_file, format!("{bot}.forged")).unwrap();
    // Without the environment's token, so the forged file is what it reads.
    let mut forged = McpServer::start_with(&request, false);
    forged.request("initialize", &json!({"protocolVersion": "2025-06-18"}));
    assert_eq!(forged.tool("list_agents")["isError"], true, "a forged token is refused");
    assert_eq!(server.tool("list_agents")["isError"], true, "a token of an earlier turn-on stays revoked");
}
