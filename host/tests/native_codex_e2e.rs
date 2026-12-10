//! Codync's own Codex adapter (`codync-host agent-native codex`) on a Codex `app-server` that asks to approve an MCP
//! tool call (`fixtures/fake_codex.py`), driven as the host drives a bot's agent.

#![cfg(unix)]
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

/// #822: Codex asks to approve an MCP tool call with a form that has no fields. It reaches the client as a tool
/// permission, and the option picked goes back as Codex's answer, the session scope included. Two approvals for calls
/// with the same arguments each go on their own call.
#[test]
fn a_codex_mcp_tool_approval_asks_for_a_permission_and_answers_with_the_pick() {
    if common::python_missing() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("codync-codex-approval-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let answer_file = dir.join("answer.json");
    let fake = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake_codex.py");
    let mut child = Command::new(env!("CARGO_BIN_EXE_codync-host"))
        .args(["agent-native", "codex"])
        .arg(fake)
        .env("FAKE_CODEX_ANSWER", &answer_file)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("the adapter starts");
    let mut stdin = child.stdin.take().expect("piped");
    let stdout = child.stdout.take().expect("piped");
    let (tx, lines) = mpsc::channel::<Value>();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if let Ok(value) = serde_json::from_str(&line)
                && tx.send(value).is_err()
            {
                break;
            }
        }
    });
    let mut send = |line: Value| writeln!(stdin, "{line}").expect("the adapter reads");
    let until = |done: &dyn Fn(&Value) -> bool| loop {
        let line = lines.recv_timeout(Duration::from_secs(10)).expect("the adapter answers");
        if done(&line) {
            return line;
        }
    };

    send(json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": 1}}));
    until(&|l| l["id"] == 1);
    send(json!({"jsonrpc": "2.0", "id": 2, "method": "session/new",
        "params": {"cwd": dir, "mcpServers": []}}));
    let session = until(&|l| l["id"] == 2)["result"]["sessionId"].clone();
    send(json!({"jsonrpc": "2.0", "id": 3, "method": "session/prompt",
        "params": {"sessionId": session, "prompt": [{"type": "text", "text": "call echo"}]}}));

    let asked = until(&|l| l["method"].is_string() && !l["id"].is_null());
    assert_eq!(asked["method"], "session/request_permission", "{asked:#}");
    let second = until(&|l| l["method"] == "session/request_permission");
    assert_eq!(second["params"]["toolCall"]["toolCallId"], "call_2", "the second card is on the other call");
    let params = &asked["params"];
    assert_eq!(params["toolCall"]["toolCallId"], "call_1", "the card is on the call it asks for");
    assert_eq!(params["toolCall"]["title"], "demo.echo");
    assert_eq!(params["toolCall"]["kind"], "other");
    assert_eq!(params["toolCall"]["rawInput"], json!({"text": "hi"}));
    let options: Vec<&str> =
        params["options"].as_array().expect("options").iter().filter_map(|o| o["optionId"].as_str()).collect();
    assert_eq!(options, ["allow-once", "allow-always", "reject"]);

    send(json!({"jsonrpc": "2.0", "id": asked["id"],
        "result": {"outcome": {"outcome": "selected", "optionId": "allow-always"}}}));
    send(json!({"jsonrpc": "2.0", "id": second["id"],
        "result": {"outcome": {"outcome": "selected", "optionId": "reject"}}}));
    let ended = until(&|l| l["id"] == 3);
    assert_eq!(ended["result"]["stopReason"], "end_turn", "{ended:#}");
    let answer: Value =
        serde_json::from_slice(&std::fs::read(&answer_file).expect("Codex got an answer")).expect("JSON");
    assert_eq!(
        answer,
        json!([{"action": "accept", "content": null, "_meta": {"persist": "session"}},
        {"action": "decline", "content": null}])
    );

    let _ = child.kill();
    let _ = child.wait();
    let _ = std::fs::remove_dir_all(&dir);
}
