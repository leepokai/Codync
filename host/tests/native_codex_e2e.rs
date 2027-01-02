//! Codync's own Codex adapter (`codync-host agent-native codex`) on a scripted `app-server`
//! (`fixtures/fake_codex.py`), driven as the host drives it.

#![cfg(unix)]
use common::host::Host;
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
        let mut adapter = Self::new();
        if let Some(skills) = skills {
            std::fs::write(adapter.cwd.join("skills.json"), skills.to_string()).expect("the skills");
        }
        adapter.open(&Value::Null);
        adapter
    }

    /// The adapter in a folder of its own, before its first session.
    fn new() -> Self {
        let cwd = std::env::temp_dir().join(format!("codync-fake-codex-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&cwd).expect("a folder");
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
        adapter
    }

    /// Opens a session, asked with `meta`.
    fn open(&mut self, meta: &Value) {
        self.call("session/new", &json!({"cwd": self.cwd, "mcpServers": [], "_meta": meta}));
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

    /// The last line Codex logged that matches `wanted`.
    fn logged(&self, wanted: impl Fn(&Value) -> bool) -> Value {
        let log = std::fs::read_to_string(self.cwd.join("requests.jsonl")).expect("the log");
        let mut lines = log.lines().map(|l| serde_json::from_str::<Value>(l).expect("a logged line"));
        lines.rfind(wanted).expect("a line of that kind")
    }

    /// What Codex got as the last turn's input.
    fn input(&self) -> Value {
        self.logged(|l| l["method"] == "turn/start")["params"]["input"].clone()
    }

    /// Runs the turn `text`, which asks for an approval, and allows it once: the call its card is about.
    fn approve(&mut self, text: &str) -> Value {
        let turn = self.send("session/prompt", &prompt(text));
        let ask = self.read_until(|l| l["method"] == "session/request_permission");
        let picked = json!({"outcome": {"outcome": "selected", "optionId": "allow-once"}});
        writeln!(self.stdin, "{}", json!({"jsonrpc": "2.0", "id": ask["id"], "result": picked})).expect("it reads");
        assert_eq!(self.read_until(|l| l["id"] == turn)["result"]["stopReason"], "end_turn");
        assert_eq!(self.logged(|l| !l["answer"].is_null())["answer"]["action"], "accept", "Codex heard the answer");
        ask["params"]["toolCall"].clone()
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

/// Codex asks about an MCP call by its tool and arguments: a card of its own never showed what the call returned (#1123).
#[test]
fn codexs_approval_of_an_mcp_call_is_asked_on_that_call() {
    let mut adapter = Adapter::start(None);
    let call = adapter.approve("approve two");
    assert_eq!(call["toolCallId"], "call-2", "{call}");
    assert_eq!(call["_meta"], Value::Null, "nothing to say about a call that was found");
}

#[test]
fn an_approval_that_fits_no_one_call_gets_a_card_of_its_own_that_says_so() {
    let mut adapter = Adapter::start(None);
    let call = adapter.approve("approve three");
    assert!(call["toolCallId"].as_str().is_some_and(|id| id.starts_with("codex-mcp-approval-")), "{call}");
    assert_eq!(call["_meta"]["codync"]["unmatchedApproval"], "ambiguous");
}

/// What a new session's Codex summarizes with (its `compact_prompt`), where its config files hold `config` and the client
/// wants a summary to keep "the list".
fn summary_prompt(mut adapter: Adapter, config: &Value) -> Value {
    std::fs::write(adapter.cwd.join("config.json"), config.to_string()).expect("the config");
    adapter.open(&json!({"codync": {"summaryKeeps": "the list"}}));
    adapter.logged(|l| l["method"] == "thread/start")["params"]["config"]["compact_prompt"].clone()
}

#[test]
fn the_users_own_summary_prompt_comes_before_what_a_client_wants_kept() {
    let in_config = json!({"compact_prompt": " Summarize my way. \n"});
    assert_eq!(summary_prompt(Adapter::new(), &in_config), "Summarize my way.\n\nthe list");
    let adapter = Adapter::new();
    let file = adapter.cwd.join("way.md");
    std::fs::write(&file, "Summarize as written here.\n").expect("the user's file");
    let in_a_file = json!({"compact_prompt": null, "experimental_compact_prompt_file": file});
    assert_eq!(summary_prompt(adapter, &in_a_file), "Summarize as written here.\n\nthe list");
}

/// The prompt it has may be the user's, which the client's would stand in for.
#[test]
fn a_codex_that_doesnt_tell_its_config_keeps_its_own_summary_prompt() {
    assert_eq!(summary_prompt(Adapter::new(), &Value::Null), Value::Null);
}

/// Codex's `compact_prompt` stands in for the whole of its own prompt: with only what to keep in it, the model was never
/// asked for a summary, and the chat went on from whatever it answered.
#[tokio::test]
async fn a_bots_codex_is_asked_for_a_summary_before_what_it_keeps() {
    let host = Host::start().await;
    let codex = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake_codex.py");
    let command = format!("'{}' agent-native codex '{}'", env!("CARGO_BIN_EXE_codync-host"), codex.display());
    let bot = json!({"name": "Codex", "backend": "codex", "command": command, "connectors": [], "notify": false});
    let bot = host.call("createBot", bot).await["bot"]["id"].as_str().expect("its id").to_owned();
    host.call("send", json!({"botId": bot, "text": "hello"})).await;
    let mut opened = Vec::new();
    common::eventually("Codex to open a thread", Duration::from_secs(30), async || {
        opened = host.requests(&bot, "thread/start");
        !opened.is_empty()
    })
    .await;
    let prompt = opened[0]["params"]["config"]["compact_prompt"].as_str().expect("a prompt").to_owned();
    let (task, keeps) = prompt.split_once("When your context is summarized").expect("what a summary keeps");
    assert!(task.contains("summary of this conversation"), "nothing asks for a summary: {prompt}");
    assert!(keeps.contains("codync_instructions"), "what Codync gives again is left out: {prompt}");
}
