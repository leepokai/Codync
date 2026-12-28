//! A stateless MCP client (2026-07-28) on the `codync` stdio server (#1395): it never sends `initialize`, and names
//! itself in each request's `_meta` (`io.modelcontextprotocol/clientInfo`) instead. `codync-host mcp network`, driven
//! over its stdio against a stub host that records what it is posted, tells the host which agent calls from that name.

use serde_json::{Value, json};
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::net::TcpListener;
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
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

/// `codync-host mcp network`, asked over its stdio, whose calls go to the stub host at `port`.
struct Server {
    child: Child,
    stdin: ChildStdin,
    stdout: Lines<BufReader<ChildStdout>>,
    home: PathBuf,
    asked: u64,
}

impl Server {
    fn start(port: u16) -> Self {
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
        let stdin = child.stdin.take().expect("its piped stdin");
        let stdout = BufReader::new(child.stdout.take().expect("its piped stdout")).lines();
        Self { child, stdin, stdout, home, asked: 0 }
    }

    /// `method`'s answer, asked by a client that names itself `client` in the request's `_meta` when given.
    async fn ask(&mut self, method: &str, mut params: Value, client: Option<&str>) -> Value {
        if let Some(name) = client {
            params["_meta"] = json!({"io.modelcontextprotocol/clientInfo": {"name": name, "version": "2.1.353"}});
        }
        self.asked += 1;
        let msg = json!({"jsonrpc": "2.0", "id": self.asked, "method": method, "params": params});
        self.stdin.write_all(format!("{msg}\n").as_bytes()).await.expect("the server reads");
        let line = tokio::time::timeout(Duration::from_secs(60), self.stdout.next_line())
            .await
            .expect("the server answers in time")
            .expect("its stdout")
            .expect("a line");
        serde_json::from_str(&line).expect("JSON-RPC")
    }

    /// `whoami`, as `client`.
    async fn whoami(&mut self, client: Option<&str>) {
        let called = self.ask("tools/call", json!({"name": "whoami", "arguments": {}}), client).await;
        assert!(called.get("result").is_some(), "{called}");
    }

    async fn stop(mut self) {
        self.child.kill().await.expect("it stops");
        common::remove_dir(&self.home);
    }
}

/// Who the next tool call the stub host got (`whoami`) says it is from.
async fn caller(calls: &mut mpsc::UnboundedReceiver<(String, Value)>) -> Value {
    loop {
        let (path, body) = tokio::time::timeout(Duration::from_secs(30), calls.recv())
            .await
            .expect("the call reaches the host")
            .expect("a call");
        if path == "/api/agentCall" {
            assert_eq!(body["name"], "whoami", "{body}");
            return body["agent"].clone();
        }
    }
}

#[tokio::test]
async fn a_stateless_client_is_known_by_the_client_info_in_its_requests_meta() {
    let (port, mut calls) = stub_host().await;
    let mut server = Server::start(port);
    let discovered = server.ask("server/discover", json!({}), Some("claude-code")).await;
    assert_eq!(discovered["result"]["resultType"], "complete", "{discovered}");
    server.whoami(Some("claude-code")).await;
    let agent = caller(&mut calls).await;
    assert_eq!(agent["kind"], "claude-code", "the host is told which agent calls: {agent}");
    assert_eq!(agent["named"], true, "{agent}");
    server.stop().await;
}

/// The host is told when a client never says who it is, and a blank name doesn't stand in the way of a later one.
#[tokio::test]
async fn a_client_is_unnamed_until_it_gives_a_name() {
    let (port, mut calls) = stub_host().await;
    let mut server = Server::start(port);
    server.whoami(None).await;
    let agent = caller(&mut calls).await;
    assert_eq!((&agent["kind"], &agent["named"]), (&json!("other"), &json!(false)), "{agent}");
    server.whoami(Some(" ")).await;
    assert_eq!(caller(&mut calls).await["named"], false);
    server.whoami(Some("claude-code")).await;
    let agent = caller(&mut calls).await;
    assert_eq!((&agent["kind"], &agent["named"]), (&json!("claude-code"), &json!(true)), "{agent}");
    server.stop().await;
}
