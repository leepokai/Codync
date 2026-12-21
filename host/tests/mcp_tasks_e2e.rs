//! The MCP Tasks extension on the `codync` stdio server (docs/features/mcp-access.md#tasks), as a client that declares
//! it drives it: against a real host, `codync-host mcp network` with an app's token, and a scripted agent. A thread it
//! starts is a task; a listen streams its changes, a choice card comes as an input request it answers with
//! `tasks/update`, and the stream ends with the thread; a message to a bot is a task that ends with its reply. A client
//! that doesn't declare the extension gets plain results and is refused the task methods.

use common::host::Host;
use serde_json::{Value, json};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};

const TASKS: &str = "io.modelcontextprotocol/tasks";

fn declared() -> Value {
    json!({"io.modelcontextprotocol/clientCapabilities": {"extensions": {TASKS: {}}}})
}

/// `codync-host mcp network` with an outside app's token, spoken to over its stdio.
struct Server {
    _child: Child,
    stdin: ChildStdin,
    stdout: Lines<BufReader<ChildStdout>>,
    next: u64,
}

impl Server {
    fn start(host: &Host, token: &str) -> Self {
        Self::start_with_env(host, &[("CODYNC_MCP_TOKEN", token)])
    }

    fn start_with_env(host: &Host, extra_env: &[(&str, &str)]) -> Self {
        let port = host.base.rsplit(':').next().expect("the host's port");
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_codync-host"));
        cmd.args(["mcp", "network", "--port", port])
            .env("CODYNC_HOME", &host.home)
            .env_remove("CODYNC_BOT")
            .env_remove("CODYNC_TOKEN")
            .env_remove("CODYNC_MCP_TOKEN")
            .env_remove("CLAUDE_CODE_MESSAGING_SOCKET")
            .env_remove("CLAUDE_CODE_SESSION_ID")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        for (k, v) in extra_env {
            cmd.env(k, v);
        }
        let mut child = cmd.spawn().expect("codync-host mcp network starts");
        let stdin = child.stdin.take().expect("its piped stdin");
        let stdout = BufReader::new(child.stdout.take().expect("its piped stdout")).lines();
        Self { _child: child, stdin, stdout, next: 0 }
    }

    /// Sends request `method`; its id.
    async fn send(&mut self, method: &str, params: Value) -> u64 {
        self.next += 1;
        let msg = json!({"jsonrpc": "2.0", "id": self.next, "method": method, "params": params});
        self.stdin.write_all(format!("{msg}\n").as_bytes()).await.expect("the server reads");
        self.next
    }

    /// The next message the server writes.
    async fn read(&mut self) -> Value {
        let line = tokio::time::timeout(Duration::from_secs(60), self.stdout.next_line())
            .await
            .expect("the server answers in time")
            .expect("its stdout")
            .expect("a line");
        serde_json::from_str(&line).expect("JSON-RPC")
    }

    /// The answer to request `id`, passing over notifications.
    async fn answer(&mut self, id: u64) -> Value {
        loop {
            let msg = self.read().await;
            if msg["id"] == id {
                return msg;
            }
        }
    }

    async fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.send(method, params).await;
        self.answer(id).await
    }
}

async fn app(host: &Host, label: &str) -> String {
    let made = host.call("mcpClientCreate", json!({"label": label, "access": "allow"})).await;
    made["token"].as_str().expect("token is a string").to_owned()
}

#[tokio::test]
async fn a_declaring_client_follows_a_thread_as_a_task_answers_its_choice_and_hears_it_end() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Ada", "team_agent.py", "").await;
    let token = app(&host, "Tasker").await;
    let mut server = Server::start(&host, &token);

    let init =
        server.request("initialize", json!({"protocolVersion": "2025-11-25", "clientInfo": {"name": "e2e"}})).await;
    assert_eq!(init["result"]["capabilities"]["extensions"][TASKS], json!({}), "{init}");
    let found = server.request("server/discover", json!({"_meta": declared()})).await;
    assert!(found["result"]["supportedVersions"].to_string().contains("2026-07-28"), "{found}");

    // Without the extension declared on the call: the plain result, as always, and no task methods.
    let plain = server
        .request("tools/call", json!({"name": "worker_capabilities", "arguments": {}, "_meta": declared()}))
        .await;
    assert!(plain["result"]["content"][0]["text"].is_string(), "a read stays a plain result: {plain}");

    // Declared: starting a thread answers a task.
    let launch = json!({"name": "thread_launch", "_meta": declared(),
        "arguments": {"message": "ASK Which?|Left|Right", "botId": bot, "approval": "allow"}});
    let made = server.request("tools/call", launch).await["result"].clone();
    assert_eq!((&made["resultType"], &made["status"]), (&json!("task"), &json!("working")), "{made}");
    let task = made["taskId"].as_str().expect("a task id").to_owned();
    let refused = server.request("tasks/get", json!({"taskId": task})).await;
    assert_eq!(refused["error"]["code"], -32021, "{refused}");
    let lost = server.request("tasks/get", json!({"taskId": "0".repeat(64), "_meta": declared()})).await;
    assert_eq!(lost["error"]["code"], -32602, "{lost}");

    // Listening: acknowledged, then its state as it changes.
    let sub =
        server.send("subscriptions/listen", json!({"_meta": declared(), "notifications": {"taskIds": [task]}})).await;
    let ack = server.read().await;
    assert_eq!(ack["method"], "notifications/subscriptions/acknowledged", "{ack}");
    assert_eq!(ack["params"]["notifications"]["taskIds"], json!([task]));
    assert_eq!(ack["params"]["_meta"]["io.modelcontextprotocol/subscriptionId"], sub);
    let asked = loop {
        let msg = server.read().await;
        assert_eq!(msg["method"], "notifications/tasks", "{msg}");
        assert_eq!(msg["params"]["_meta"]["io.modelcontextprotocol/subscriptionId"], sub);
        if msg["params"]["status"] == "input_required" {
            break msg["params"].clone();
        }
    };
    let (key, request) =
        asked["inputRequests"].as_object().unwrap().iter().next().map(|(k, v)| (k.clone(), v.clone())).unwrap();
    assert_eq!(request["method"], "elicitation/create");
    assert_eq!(request["params"]["requestedSchema"]["properties"]["option"]["enum"], json!(["Left", "Right"]));
    let update = json!({"taskId": task, "_meta": declared(),
        "inputResponses": {key: {"action": "accept", "content": {"option": "Right"}}}});
    let id = server.send("tasks/update", update).await;
    // The listen's notifications may come before the update's answer.
    let mut ended = None;
    loop {
        let msg = server.read().await;
        if msg["id"] == id {
            assert_eq!(msg["result"]["resultType"], "complete", "{msg}");
            continue;
        }
        if msg["id"] == sub {
            assert_eq!(msg["result"]["resultType"], "complete", "the stream ends once its task did: {msg}");
            break;
        }
        if msg["params"]["status"] == "completed" {
            ended = Some(msg["params"].clone());
        }
    }
    let ended = ended.expect("its end was streamed");
    assert_eq!(ended["result"]["isError"], false, "{ended}");
    let got = server.request("tasks/get", json!({"taskId": task, "_meta": declared()})).await["result"].clone();
    assert_eq!((&got["status"], &got["resultType"]), (&json!("completed"), &json!("complete")), "{got}");

    // A message to a bot is a task that ends with its reply.
    let message = json!({"name": "message_bot", "_meta": declared(), "arguments": {"botId": bot, "message": "hello"}});
    let letter = server.request("tools/call", message).await["result"].clone();
    assert_eq!(letter["resultType"], "task", "{letter}");
    let get = json!({"taskId": letter["taskId"], "_meta": declared()});
    let mut reply = server.request("tasks/get", get.clone()).await["result"].clone();
    for _ in 0..120 {
        if reply["status"] != "working" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
        reply = server.request("tasks/get", get.clone()).await["result"].clone();
    }
    assert_eq!(reply["status"], "completed", "{reply}");
    let text = reply["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("\"reply\""), "{text}");

    // Cancelling: the app's own thread stops.
    let launch = json!({"name": "thread_launch", "_meta": declared(),
        "arguments": {"message": "ASK Wait?|Yes|No", "botId": bot, "approval": "allow"}});
    let made = server.request("tools/call", launch).await["result"].clone();
    let cancel = server.request("tasks/cancel", json!({"taskId": made["taskId"], "_meta": declared()})).await;
    assert_eq!(cancel["result"]["resultType"], "complete", "{cancel}");
    let get = json!({"taskId": made["taskId"], "_meta": declared()});
    let mut stopped = server.request("tasks/get", get.clone()).await["result"].clone();
    for _ in 0..80 {
        if stopped["status"] == "cancelled" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
        stopped = server.request("tasks/get", get.clone()).await["result"].clone();
    }
    assert_eq!(stopped["status"], "cancelled", "{stopped}");
}

#[tokio::test]
async fn a_client_that_declares_nothing_gets_what_it_always_did() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Rin", "work_agent.py", "").await;
    let token = app(&host, "Plain").await;
    let mut server = Server::start(&host, &token);
    server.request("initialize", json!({"protocolVersion": "2025-06-18", "clientInfo": {"name": "e2e"}})).await;
    let launch = json!({"name": "thread_launch", "arguments": {"message": "hi", "botId": bot}});
    let answered = server.request("tools/call", launch).await;
    let text = answered["result"]["content"][0]["text"].as_str().expect("a plain tool result");
    let body: Value = serde_json::from_str(text).unwrap();
    assert!(body["thread"]["taskId"].is_string() && answered["result"]["resultType"].is_null(), "{answered}");
    let listen = server.request("subscriptions/listen", json!({"notifications": {"taskIds": ["x"]}})).await;
    assert_eq!(listen["error"]["code"], -32021, "{listen}");
}

#[tokio::test]
async fn a_stateless_claude_code_client_joins_without_initialize() {
    let host = Host::start().await;
    let base_meta = json!({
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientCapabilities": {},
    });
    let client_meta = json!({
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientCapabilities": {},
        "io.modelcontextprotocol/clientInfo": {"name": "claude-code", "version": "2.1.353"},
    });

    let mut from_discover = Server::start_with_env(&host, &[("CLAUDE_CODE_SESSION_ID", "claude-2026-discover")]);
    let found = from_discover.request("server/discover", json!({"_meta": client_meta})).await;
    assert!(found["result"]["supportedVersions"].to_string().contains("2026-07-28"), "{found}");
    let who = from_discover.request("tools/call", json!({"name": "whoami", "arguments": {}, "_meta": base_meta})).await;
    let body: Value = serde_json::from_str(who["result"]["content"][0]["text"].as_str().expect("whoami text")).unwrap();
    assert_eq!(body["kind"], "claude-code", "{body}");
    assert!(body["note"].is_null(), "session should be persistent: {body}");

    let mut from_call = Server::start_with_env(&host, &[("CLAUDE_CODE_SESSION_ID", "claude-2026-call")]);
    let found = from_call.request("server/discover", json!({"_meta": base_meta})).await;
    assert!(found["result"]["supportedVersions"].to_string().contains("2026-07-28"), "{found}");
    let who = from_call.request("tools/call", json!({"name": "whoami", "arguments": {}, "_meta": client_meta})).await;
    let body: Value = serde_json::from_str(who["result"]["content"][0]["text"].as_str().expect("whoami text")).unwrap();
    assert_eq!(body["kind"], "claude-code", "{body}");
    assert!(body["note"].is_null(), "session should be persistent: {body}");
}
