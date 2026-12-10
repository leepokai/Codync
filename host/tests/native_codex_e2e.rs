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
/// with the same arguments each go on their own call, in whatever order they arrive; once the turn ends, its calls are
/// gone and an approval with no running call gets an id of its own.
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

    let mut cards: Vec<Value> = (0..2).map(|_| until(&|l| l["method"] == "session/request_permission")).collect();
    cards.sort_by_key(|card| card["params"]["toolCall"]["toolCallId"].as_str().map(str::to_owned));
    let ids: Vec<&Value> = cards.iter().map(|card| &card["params"]["toolCall"]["toolCallId"]).collect();
    assert_eq!(ids, ["call_1", "call_2"], "each card is on its own call with the arguments asked for");
    let params = &cards[0]["params"];
    assert_eq!(params["toolCall"]["title"], "demo.echo");
    assert_eq!(params["toolCall"]["kind"], "other");
    assert_eq!(params["toolCall"]["rawInput"], json!({"text": "hi"}));
    let options: Vec<&str> =
        params["options"].as_array().expect("options").iter().filter_map(|o| o["optionId"].as_str()).collect();
    assert_eq!(options, ["allow-once", "allow-always", "reject"]);

    for (card, pick) in cards.iter().zip(["allow-always", "reject"]) {
        send(
            json!({"jsonrpc": "2.0", "id": card["id"], "result": {"outcome": {"outcome": "selected", "optionId": pick}}}),
        );
    }
    let ended = until(&|l| l["id"] == 3);
    assert_eq!(ended["result"]["stopReason"], "end_turn", "{ended:#}");
    let answers = read_answers(&answer_file);
    let mut first_turn: Vec<&Value> = ["900", "901"].iter().map(|id| &answers[id]).collect();
    first_turn.sort_by_key(|answer| answer["action"].as_str().map(str::to_owned));
    assert_eq!(
        first_turn,
        [
            &json!({"action": "accept", "content": null, "_meta": {"persist": "session"}}),
            &json!({"action": "decline", "content": null})
        ],
        "each request got its own answer: {answers:#}"
    );

    send(json!({"jsonrpc": "2.0", "id": 4, "method": "session/prompt",
        "params": {"sessionId": session, "prompt": [{"type": "text", "text": "again"}]}}));
    let late = until(&|l| l["method"] == "session/request_permission");
    let id = late["params"]["toolCall"]["toolCallId"].as_str().expect("an id");
    assert!(id.starts_with("mcp-approval-"), "not a call of the ended turn: {id}");
    send(
        json!({"jsonrpc": "2.0", "id": late["id"], "result": {"outcome": {"outcome": "selected", "optionId": "reject"}}}),
    );
    let ended = until(&|l| l["id"] == 4);
    assert_eq!(ended["result"]["stopReason"], "end_turn", "{ended:#}");
    assert_eq!(read_answers(&answer_file)["902"]["action"], "decline");

    let _ = child.kill();
    let _ = child.wait();
    let _ = std::fs::remove_dir_all(&dir);
}

/// The answers the fake Codex got, by request id.
fn read_answers(file: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(file).expect("Codex got an answer")).expect("JSON")
}
