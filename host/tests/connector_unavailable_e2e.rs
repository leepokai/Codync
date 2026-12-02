//! A local connector that can't run on this computer, through a real host and a fixture agent: one whose command
//! isn't here stays out of the session, one that won't start answers as a server with no tools, and either way the
//! chat says so once and the turn goes on (Antigravity stopped every turn for such a server).

#![expect(clippy::unwrap_used, clippy::expect_used, reason = "test code: a panic is the failure report")]

#[expect(dead_code, reason = "each test binary uses only part of common")]
mod common;

use common::host::Host;
use serde_json::{Value, json};
use std::io::{BufRead as _, BufReader, Write as _};
use std::process::{Command, Stdio};

async fn connector(host: &Host, name: &str, command: &str) -> String {
    let added = host.call("installConnector", json!({"name": name, "command": command})).await;
    added["connector"]["id"].as_str().unwrap().to_owned()
}

async fn bot(host: &Host, connector: &str) -> String {
    let command = common::fixture_command("instructions_agent.py", "");
    let bot =
        json!({"name": "Tools", "backend": "custom", "command": command, "connectors": [connector], "notify": false});
    host.call("createBot", bot).await["bot"]["id"].as_str().unwrap().to_owned()
}

/// The error notices in `bot`'s chat.
async fn error_notices(host: &Host, bot: &str) -> Vec<String> {
    let history = host.call("history", json!({"botId": bot})).await;
    let entries = history["entries"].as_array().unwrap();
    let errors = entries.iter().filter(|e| e["kind"] == "notice" && e["data"]["style"] == "error");
    errors.map(|e| e["data"]["text"].as_str().unwrap().to_owned()).collect()
}

#[tokio::test]
async fn a_connector_whose_command_isnt_here_stays_out_and_the_chat_is_told_once() {
    if common::python_missing() {
        return;
    }
    let host = Host::start().await;
    let missing = if cfg!(windows) { "C:\\nonexistent\\codync\\server.exe" } else { "/nonexistent/codync/server" };
    let id = connector(&host, "Gone", missing).await;
    let bot = bot(&host, &id).await;

    host.reply(&bot, "one").await;
    host.reply(&bot, "two").await;
    let sessions = host.requests(&bot, "session/new");
    let servers = sessions[0]["params"]["mcpServers"].as_array().unwrap();
    assert!(!servers.iter().any(|s| s["name"] == id), "left out of the session: {servers:?}");
    let notices = error_notices(&host, &bot).await;
    assert_eq!(notices.len(), 1, "told once: {notices:?}");
    assert!(notices[0].contains("The connector Gone isn't in this chat"), "{notices:?}");
}

#[tokio::test]
async fn a_connector_that_wont_start_answers_with_no_tools_and_the_chat_is_told() {
    let host = Host::start().await;
    // A relative path is judged where the bot runs it, so the session keeps it; here it can't start.
    let id = connector(&host, "Broken", "./not-here/server").await;
    let bot = bot(&host, &id).await;
    let port = host.base.rsplit(':').next().unwrap();

    let mut child = Command::new(env!("CARGO_BIN_EXE_codync-host"))
        .args(["mcp", "local", "--connector", &id, "--bot", &bot, "--port", port])
        .env("CODYNC_HOME", &host.home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let mut ask = |msg: Value| -> Value {
        writeln!(stdin, "{msg}").unwrap();
        let mut line = String::new();
        stdout.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    };
    let init =
        ask(json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {"protocolVersion": "2025-06-18"}}));
    assert_eq!(init["result"]["serverInfo"]["name"], id, "{init}");
    let list = ask(json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}));
    assert_eq!(list["result"]["tools"], json!([]), "{list}");
    drop(stdin);
    assert!(child.wait().unwrap().success(), "ends when the agent closes it");

    let notices = error_notices(&host, &bot).await;
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert!(notices[0].contains("The connector Broken didn't start"), "{notices:?}");
}
