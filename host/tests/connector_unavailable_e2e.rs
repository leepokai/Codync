//! A local connector that can't run on this computer, through a real host and a fixture agent: one whose command
//! isn't here stays out of the session, one that won't start answers as a server with no tools, and either way the
//! chat says so once and the turn goes on (Antigravity stopped every turn for such a server).

use common::host::Host;
use serde_json::{Value, json};
use std::io::{BufRead as _, BufReader, Write as _};
use std::process::{Command, Stdio};

async fn connector(host: &Host, name: &str, command: &str) -> String {
    let added = host.call("installConnector", json!({"name": name, "command": command})).await;
    added["connector"]["id"].as_str().expect("the added connector's id").to_owned()
}

async fn bot(host: &Host, connector: &str) -> String {
    let command = common::fixture_command("instructions_agent.py", "");
    let bot =
        json!({"name": "Tools", "backend": "custom", "command": command, "connectors": [connector], "notify": false});
    host.call("createBot", bot).await["bot"]["id"].as_str().expect("the new bot's id").to_owned()
}

/// The error notices in `bot`'s chat.
async fn error_notices(host: &Host, bot: &str) -> Vec<String> {
    let history = host.call("history", json!({"botId": bot})).await;
    let entries = history["entries"].as_array().expect("the chat's entries");
    let errors = entries.iter().filter(|e| e["kind"] == "notice" && e["data"]["style"] == "error");
    errors.map(|e| e["data"]["text"].as_str().expect("a notice's text").to_owned()).collect()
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
    let servers = sessions[0]["params"]["mcpServers"].as_array().expect("the session's MCP servers");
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
    let port = host.base.rsplit(':').next().expect("the host's port");

    let mut child = Command::new(env!("CARGO_BIN_EXE_codync-host"))
        .args(["mcp", "local", "--connector", &id, "--bot", &bot, "--port", port])
        .env("CODYNC_HOME", &host.home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("codync-host mcp local starts");
    let mut stdin = child.stdin.take().expect("its piped stdin");
    let mut stdout = BufReader::new(child.stdout.take().expect("its piped stdout"));
    let mut ask = |msg: Value| -> Value {
        writeln!(stdin, "{msg}").expect("it reads its stdin");
        let mut line = String::new();
        stdout.read_line(&mut line).expect("it answers");
        serde_json::from_str(&line).expect("its answer is JSON")
    };
    let init =
        ask(json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {"protocolVersion": "2025-06-18"}}));
    assert_eq!(init["result"]["serverInfo"]["name"], id, "{init}");
    let list = ask(json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}));
    assert_eq!(list["result"]["tools"], json!([]), "{list}");
    drop(stdin);
    assert!(child.wait().expect("it ends").success(), "ends when the agent closes it");

    let notices = error_notices(&host, &bot).await;
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert!(notices[0].contains("The connector Broken didn't start"), "{notices:?}");
}
