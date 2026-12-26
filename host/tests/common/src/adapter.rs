//! Codync's own Claude Code adapter (`codync-host agent-native claude`), driven over its stdio as the host drives it.

use serde_json::{Value, json};
use std::ffi::OsStr;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

/// How long an answer may take.
const ANSWER: Duration = Duration::from_secs(10);

/// What the host's `initialize` asks for a thread's agent.
pub fn as_a_thread() -> Value {
    json!({"jetbrains": {"air": {"capabilities": ["asyncTasks"]}}})
}

/// A running adapter.
pub struct Adapter {
    child: Child,
    /// None once closed.
    stdin: Option<ChildStdin>,
    lines: mpsc::Receiver<Value>,
    next: u64,
    /// Codync's data folder for this adapter, removed with it.
    pub home: PathBuf,
}

impl Adapter {
    /// The adapter for Claude Code, which it starts as `cli`, with `env` (the adapter's settings and Claude Code's).
    pub fn start(cli: &Path, env: &[(&str, &OsStr)]) -> Self {
        let home = std::env::temp_dir().join(format!("codync adapter {}", uuid::Uuid::new_v4()));
        let mut child = Command::new(crate::host_binary())
            .args(["agent-native", "claude"])
            .arg(cli)
            .env("CODYNC_HOME", &home)
            .envs(env.iter().copied())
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
        Self { child, stdin: Some(stdin), lines, next: 0, home }
    }

    pub fn send(&mut self, method: &str, params: &Value) -> u64 {
        self.next += 1;
        let line = json!({"jsonrpc": "2.0", "id": self.next, "method": method, "params": params});
        writeln!(self.stdin.as_mut().expect("open"), "{line}").expect("the adapter reads");
        self.next
    }

    pub fn notify(&mut self, method: &str, params: &Value) {
        let line = json!({"jsonrpc": "2.0", "method": method, "params": params});
        writeln!(self.stdin.as_mut().expect("open"), "{line}").expect("the adapter reads");
    }

    /// Lines until one matches `until` (included), within `within`.
    pub fn read_until(&self, within: Duration, until: impl Fn(&Value) -> bool) -> Vec<Value> {
        let mut seen = Vec::new();
        loop {
            let line =
                self.lines.recv_timeout(within).unwrap_or_else(|_| panic!("nothing more within {within:?}: {seen:#?}"));
            let done = until(&line);
            seen.push(line);
            if done {
                return seen;
            }
        }
    }

    /// Lines for `within`.
    pub fn read_for(&self, within: Duration) -> Vec<Value> {
        let end = std::time::Instant::now() + within;
        let mut seen = Vec::new();
        while let Some(left) = end.checked_duration_since(std::time::Instant::now()) {
            match self.lines.recv_timeout(left) {
                Ok(line) => seen.push(line),
                Err(_) => break,
            }
        }
        seen
    }

    /// `initialize` asking for tasks, a session, and one prompt: every line up to the prompt's answer.
    pub fn prompt(&mut self) -> Vec<Value> {
        let (_, id) = self.send_prompt();
        self.read_until(ANSWER, |l| l["id"] == id)
    }

    /// `initialize` asking for tasks, a session, and one prompt sent: the session's id and the prompt's request id.
    pub fn send_prompt(&mut self) -> (Value, u64) {
        self.send_prompt_asking(&as_a_thread(), "go")
    }

    /// [`send_prompt`](Self::send_prompt) of `text`, with an `initialize` whose `_meta` is `asks`.
    pub fn send_prompt_asking(&mut self, asks: &Value, text: &str) -> (Value, u64) {
        let session = self.open_session(asks);
        let id = self.send_text(&session, text);
        (session, id)
    }

    /// `text` sent to `session`: the prompt's request id.
    pub fn send_text(&mut self, session: &Value, text: &str) -> u64 {
        self.send("session/prompt", &json!({"sessionId": session, "prompt": [{"type": "text", "text": text}]}))
    }

    /// `initialize` with `asks` as its `_meta`, then a session: the session's id.
    pub fn open_session(&mut self, asks: &Value) -> Value {
        let answer = self.new_session(asks, &json!({"cwd": std::env::temp_dir(), "mcpServers": []}));
        answer["result"]["sessionId"].clone()
    }

    /// `initialize` with `asks` as its `_meta`, then `session/new` with `params`: its answer.
    pub fn new_session(&mut self, asks: &Value, params: &Value) -> Value {
        let id = self.send("initialize", &json!({"protocolVersion": 1, "clientCapabilities": {"_meta": asks}}));
        self.read_until(ANSWER, |l| l["id"] == id);
        let id = self.send("session/new", params);
        self.read_until(ANSWER, |l| l["id"] == id).pop().expect("answered")
    }

    /// `session/set_config_option` `model` = `model`: its answer.
    pub fn set_model(&mut self, session: &Value, model: &str) -> Value {
        let params = json!({"sessionId": session, "configId": "model", "value": model});
        let id = self.send("session/set_config_option", &params);
        self.read_until(ANSWER, |l| l["id"] == id).pop().expect("answered")
    }

    /// Closes its stdin, as the host does to end it, and waits until it ended.
    pub fn end(&mut self) {
        self.stdin.take();
        self.child.wait().expect("the adapter ends");
    }
}

impl Drop for Adapter {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.home);
    }
}
