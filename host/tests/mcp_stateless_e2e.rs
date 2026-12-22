//! A stateless MCP client (2026-07-28) on the `codync` stdio server (#1395): it never sends `initialize`, and names
//! itself in each request's `_meta` (`io.modelcontextprotocol/clientInfo`) instead. `codync-host mcp network`, driven
//! over its stdio against a stub host that records what it is posted, tells the host which agent calls from that name.

use serde_json::{Value, json};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio::process::Command;
use tokio::sync::mpsc;

/// A host that answers every call with `{}`: its port, and each call's path and body as it comes.
async fn stub_host() -> (u16, mpsc::UnboundedReceiver<(String, Value)>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a free port");
    let port = listener.local_addr().expect("its address").port();
    let (tx, rx) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let tx = tx.clone();
            tokio::spawn(async move {
                let mut stream = BufReader::new(stream);
                let mut request_line = String::new();
                stream.read_line(&mut request_line).await.expect("the request line");
                let path = request_line.split_whitespace().nth(1).unwrap_or_default().to_owned();
                let mut length = 0;
                loop {
                    let mut header = String::new();
                    stream.read_line(&mut header).await.expect("a header");
                    let header = header.trim_end();
                    if header.is_empty() {
                        break;
                    }
                    if let Some((name, value)) = header.split_once(':')
                        && name.eq_ignore_ascii_case("content-length")
                    {
                        length = value.trim().parse().expect("a length");
                    }
                }
                let mut body = vec![0; length];
                stream.read_exact(&mut body).await.expect("the body");
                let _ = tx.send((path, serde_json::from_slice(&body).unwrap_or(Value::Null)));
                let answer = "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{}";
                let _ = stream.get_mut().write_all(answer.as_bytes()).await;
            });
        }
    });
    (port, rx)
}

#[tokio::test]
async fn a_stateless_client_is_known_by_the_client_info_in_its_requests_meta() {
    let (port, mut calls) = stub_host().await;
    let home = std::env::temp_dir().join(format!("codync-mcp-stateless-e2e-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&home).expect("a home folder");
    let mut child = Command::new(env!("CARGO_BIN_EXE_codync-host"))
        .args(["mcp", "network", "--port", &port.to_string()])
        .env("CODYNC_HOME", &home)
        // Nothing of this computer's Claude Code sessions is read.
        .env("HOME", &home)
        .env("USERPROFILE", &home)
        .env_remove("CODYNC_BOT")
        .env_remove("CODYNC_MCP_TOKEN")
        .env_remove("CLAUDE_CODE_MESSAGING_SOCKET")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .expect("codync-host mcp network starts");
    let mut stdin = child.stdin.take().expect("its piped stdin");
    let mut stdout = BufReader::new(child.stdout.take().expect("its piped stdout")).lines();
    let mut ask = async |id: u64, method: &str, params: Value| {
        let msg = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        stdin.write_all(format!("{msg}\n").as_bytes()).await.expect("the server reads");
        let line = tokio::time::timeout(Duration::from_secs(60), stdout.next_line())
            .await
            .expect("the server answers in time")
            .expect("its stdout")
            .expect("a line");
        serde_json::from_str::<Value>(&line).expect("JSON-RPC")
    };

    let info = json!({"name": "claude-code", "version": "2.1.353"});
    let discovered = ask(1, "server/discover", json!({"_meta": {"io.modelcontextprotocol/clientInfo": info}})).await;
    assert_eq!(discovered["result"]["resultType"], "complete", "{discovered}");
    let called = ask(
        2,
        "tools/call",
        json!({"name": "whoami", "arguments": {}, "_meta": {"io.modelcontextprotocol/clientInfo": {"name": "claude-code"}}}),
    )
    .await;
    assert!(called.get("result").is_some(), "{called}");

    let body = loop {
        let (path, body) = tokio::time::timeout(Duration::from_secs(30), calls.recv())
            .await
            .expect("the call reaches the host")
            .expect("a call");
        if path == "/api/agentCall" {
            break body;
        }
    };
    assert_eq!(body["name"], "whoami", "{body}");
    assert_eq!(body["agent"]["kind"], "claude-code", "the host is told which agent calls: {body}");

    drop(child);
    common::remove_dir(&home);
}
