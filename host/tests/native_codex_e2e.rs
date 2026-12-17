//! Codync's own Codex adapter (`codync-host agent-native codex`) on a fake `codex app-server`
//! (`fixtures/fake_codex.py`), driven as the host drives a bot's agent.

#![cfg(unix)]
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

const WAIT: Duration = Duration::from_secs(10);

struct Adapter {
    child: Child,
    stdin: ChildStdin,
    lines: mpsc::Receiver<Value>,
    next: u64,
    /// Where the fake writes what Codex got back, one JSON line per answer.
    answers: PathBuf,
}

impl Adapter {
    fn start() -> Self {
        let fake = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake_codex.py");
        let answers = std::env::temp_dir().join(format!("codync-fake-codex-{}.jsonl", uuid::Uuid::new_v4()));
        let mut child = Command::new(env!("CARGO_BIN_EXE_codync-host"))
            .args(["agent-native", "codex"])
            .arg(fake)
            .env("FAKE_CODEX_ANSWERS", &answers)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("the adapter starts");
        let stdin = child.stdin.take().expect("piped");
        let stdout = child.stdout.take().expect("piped");
        let (tx, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if let Ok(value) = serde_json::from_str(&line)
                    && tx.send(value).is_err()
                {
                    break;
                }
            }
        });
        Self { child, stdin, lines, next: 0, answers }
    }

    fn write(&mut self, line: &Value) {
        writeln!(self.stdin, "{line}").expect("the adapter reads");
    }

    fn send(&mut self, method: &str, params: &Value) -> u64 {
        self.next += 1;
        let line = json!({"jsonrpc": "2.0", "id": self.next, "method": method, "params": params});
        self.write(&line);
        self.next
    }

    /// Lines until one matches `until` (included).
    fn read_until(&self, until: impl Fn(&Value) -> bool) -> Vec<Value> {
        let mut seen = Vec::new();
        loop {
            let line =
                self.lines.recv_timeout(WAIT).unwrap_or_else(|_| panic!("nothing more within {WAIT:?}: {seen:#?}"));
            let done = until(&line);
            seen.push(line);
            if done {
                return seen;
            }
        }
    }

    /// The next request the adapter sends the client (`session/request_permission`, `elicitation/create`).
    fn asked(&self) -> Value {
        self.read_until(|l| l["method"].is_string() && l.get("id").is_some()).pop().expect("a request")
    }

    /// A session, and one prompt sent: the prompt's request id.
    fn send_prompt(&mut self) -> u64 {
        let id = self.send("initialize", &json!({"protocolVersion": 1, "clientCapabilities": {}}));
        self.read_until(|l| l["id"] == id);
        let id = self.send("session/new", &json!({"cwd": std::env::temp_dir(), "mcpServers": []}));
        let session = self.read_until(|l| l["id"] == id).pop().expect("answered");
        let session = session["result"]["sessionId"].clone();
        self.send("session/prompt", &json!({"sessionId": session, "prompt": [{"type": "text", "text": "go"}]}))
    }

    /// Answers the client's request `asked` with `outcome`.
    fn answer(&mut self, asked: &Value, outcome: &Value) {
        self.write(&json!({"jsonrpc": "2.0", "id": asked["id"], "result": {"outcome": outcome}}));
    }

    /// What Codex got back for each of its asks, by its request id.
    fn codex_got(&self) -> Vec<(u64, Value)> {
        let text = std::fs::read_to_string(&self.answers).expect("the fake wrote its answers");
        let answers = text.lines().map(|l| serde_json::from_str::<Value>(l).expect("a JSON line"));
        answers.map(|a| (a["id"].as_u64().expect("an id"), a["result"].clone())).collect()
    }
}

impl Drop for Adapter {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_file(&self.answers);
    }
}

fn picked(option: &str) -> Value {
    json!({"outcome": "selected", "optionId": option})
}

/// #822: Codex asks to approve an MCP tool call with an empty form marked `codex_approval_kind: mcp_tool_call`. It
/// reaches the client as a permission card, not a form with no field (which the host declined before any card
/// showed), on the running call it is about: identical calls each get their own, and an approval no running call
/// matches gets a card of its own. Each answer goes back to Codex as its own accept, decline or cancel.
#[test]
fn codexs_mcp_tool_approval_is_a_card_on_the_call_it_is_about() {
    if common::python_missing() {
        return;
    }
    let mut adapter = Adapter::start();
    let prompt = adapter.send_prompt();

    let mut asks = Vec::new();
    for answer in [picked("allow-always"), picked("reject"), json!({"outcome": "cancelled"})] {
        let asked = adapter.asked();
        assert_eq!(asked["method"], "session/request_permission", "{asked:#}");
        adapter.answer(&asked, &answer);
        asks.push(asked["params"].clone());
    }
    let ids: Vec<&str> = asks.iter().map(|a| a["toolCall"]["toolCallId"].as_str().expect("a call id")).collect();
    assert_eq!(&ids[..2], ["call_1", "call_2"], "each identical call gets its own card, by its arguments");
    assert!(ids[2].starts_with("codex-mcp-approval-"), "no running call to ping: a card of its own, {ids:?}");
    assert_eq!(asks[0]["toolCall"]["title"], "echo (demo MCP Server)");
    let options = asks[0]["options"].as_array().into_iter().flatten();
    let options: Vec<&str> = options.filter_map(|o| o["optionId"].as_str()).collect();
    assert_eq!(options, ["allow-once", "allow-always", "reject"], "Codex offers the session");

    adapter.read_until(|l| l["id"] == prompt);
    let got = adapter.codex_got();
    let actions: Vec<(u64, &Value, &Value)> = got.iter().map(|(id, r)| (*id, &r["action"], &r["_meta"])).collect();
    assert_eq!(
        actions,
        [
            (900, &json!("accept"), &json!({"persist": "session"})),
            (901, &json!("decline"), &Value::Null),
            (902, &json!("cancel"), &Value::Null),
        ]
    );
}
