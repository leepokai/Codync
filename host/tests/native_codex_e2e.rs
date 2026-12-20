//! Codync's own Codex adapter (`codync-host agent-native codex`) on a scripted `app-server`
//! (`fixtures/fake_codex.py`), driven as the host drives it.

#![cfg(unix)]
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

struct Adapter {
    child: Child,
    stdin: ChildStdin,
    lines: mpsc::Receiver<Value>,
    next: u64,
    cwd: PathBuf,
}

impl Adapter {
    /// The adapter with a session open in a folder of its own, where `skills` is what Codex lists (none: it can't).
    fn start(skills: Option<&Value>) -> Self {
        let cwd = std::env::temp_dir().join(format!("codync-fake-codex-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&cwd).expect("a folder");
        if let Some(skills) = skills {
            std::fs::write(cwd.join("skills.json"), skills.to_string()).expect("the skills");
        }
        let mut child = Command::new(env!("CARGO_BIN_EXE_codync-host"))
            .args(["agent-native", "codex"])
            .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake_codex.py"))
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
        let mut adapter = Self { child, stdin, lines, next: 0, cwd };
        adapter.call("initialize", &json!({"protocolVersion": 1}));
        let open = json!({"cwd": adapter.cwd, "mcpServers": []});
        adapter.call("session/new", &open);
        adapter
    }

    /// Sends a request; its id.
    fn send(&mut self, method: &str, params: &Value) -> u64 {
        self.next += 1;
        let id = self.next;
        writeln!(self.stdin, "{}", json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))
            .expect("the adapter reads");
        id
    }

    /// Sends a request and waits for its answer.
    fn call(&mut self, method: &str, params: &Value) -> Value {
        let id = self.send(method, params);
        self.read_until(|l| l["id"] == id)
    }

    /// The first line that matches `until`.
    fn read_until(&self, until: impl Fn(&Value) -> bool) -> Value {
        loop {
            let line = self.lines.recv_timeout(Duration::from_secs(20)).expect("the line in time");
            if until(&line) {
                return line;
            }
        }
    }

    /// The names in the next command list.
    fn commands(&self) -> Vec<String> {
        let line = self.read_until(|l| l["params"]["update"]["sessionUpdate"] == "available_commands_update");
        let listed = line["params"]["update"]["availableCommands"].as_array().expect("a list");
        listed.iter().map(|c| c["name"].as_str().expect("a name").to_owned()).collect()
    }

    /// Runs a turn on `text` to its end.
    fn prompt(&mut self, text: &str) {
        assert_eq!(self.call("session/prompt", &prompt(text))["result"]["stopReason"], "end_turn");
    }

    /// What Codex got as the last turn's input.
    fn input(&self) -> Value {
        let log = std::fs::read_to_string(self.cwd.join("requests.jsonl")).expect("the log");
        let requests = log.lines().map(|l| serde_json::from_str::<Value>(l).expect("a request"));
        requests.filter(|r| r["method"] == "turn/start").next_back().expect("a turn")["params"]["input"].clone()
    }
}

impl Drop for Adapter {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.cwd);
    }
}

/// `session/prompt`'s params for `text`.
fn prompt(text: &str) -> Value {
    json!({"sessionId": "t1", "prompt": [{"type": "text", "text": text}]})
}

fn skill(name: &str) -> Value {
    json!({"name": name, "description": name, "path": format!("/skills/{name}/SKILL.md"), "scope": "user", "enabled": true})
}

#[test]
fn codexs_skills_are_commands_and_one_that_opens_a_message_reaches_codex_as_its_skill() {
    let mut adapter = Adapter::start(Some(&json!([skill("tidy"), skill("tools:lint")])));
    assert_eq!(adapter.commands(), ["compact", "tidy", "tools:lint"]);

    adapter.prompt("/tidy the notes");
    let picked = json!({"type": "skill", "name": "tidy", "path": "/skills/tidy/SKILL.md"});
    assert_eq!(adapter.input()[1], picked, "{}", adapter.input());
    assert_eq!(adapter.input()[0]["text"], "/tidy the notes", "the words as typed");

    adapter.prompt("fix /tidy");
    assert_eq!(adapter.input().as_array().map(Vec::len), Some(1), "later in the text it is the host's to hand over");
}

#[test]
fn skills_that_change_while_codex_runs_are_listed_again() {
    let mut adapter = Adapter::start(Some(&json!([skill("tidy")])));
    assert_eq!(adapter.commands(), ["compact", "tidy"]);
    std::fs::write(adapter.cwd.join("changed.json"), json!([skill("notes")]).to_string()).expect("the change");
    // Not `Adapter::prompt`, which would read past the new list on the way to the turn's answer.
    adapter.send("session/prompt", &prompt("change skills"));
    assert_eq!(adapter.commands(), ["compact", "notes"]);
}

#[test]
fn a_codex_that_lists_no_skills_still_offers_compact() {
    let adapter = Adapter::start(None);
    assert_eq!(adapter.commands(), ["compact"]);
}
