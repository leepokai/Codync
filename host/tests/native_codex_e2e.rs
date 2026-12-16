//! Codync's native Codex adapter (`codync-host agent-native codex`) against a minimal fake `codex app-server`:
//! announces enabled Codex skills (repo, user, plugin) in `available_commands_update`, refreshes on `skills/changed`,
//! attaches `UserInput::Skill` on leading `/<skill>` prompts and steers, and keeps `/compact` and fallback working.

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
    root: PathBuf,
    log: PathBuf,
    skills_file: PathBuf,
}

impl Adapter {
    fn start(skills: &Value, extra_env: &[(&str, &str)]) -> Self {
        let root = std::env::temp_dir().join(format!("codync-native-codex-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).expect("temp dir");
        let log = root.join("requests.jsonl");
        let skills_file = root.join("skills.json");
        std::fs::write(&skills_file, skills.to_string()).expect("write skills");
        let launcher = fake_launcher(&root);

        let mut child = Command::new(common::host_binary())
            .args(["agent-native", "codex"])
            .arg(&launcher)
            .env("FAKE_CODEX_LOG", &log)
            .env("FAKE_CODEX_SKILLS_FILE", &skills_file)
            .envs(extra_env.iter().copied())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("start codex adapter");
        let stdin = child.stdin.take().expect("piped stdin");
        let stdout = child.stdout.take().expect("piped stdout");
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
        Self { child, stdin, lines, next: 0, root, log, skills_file }
    }

    fn send(&mut self, method: &str, params: &Value) -> u64 {
        self.next += 1;
        let line = json!({"jsonrpc": "2.0", "id": self.next, "method": method, "params": params});
        writeln!(self.stdin, "{line}").expect("write request");
        self.stdin.flush().expect("flush request");
        self.next
    }

    fn read_until(&self, within: Duration, until: impl Fn(&Value) -> bool) -> Vec<Value> {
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

    fn open_session(&mut self) -> (String, Value) {
        let id = self.send("initialize", &json!({"protocolVersion": 1}));
        self.read_until(Duration::from_secs(10), |l| l["id"] == id);
        let id = self.send("session/new", &json!({"cwd": self.root, "mcpServers": []}));
        let opened = self.read_until(Duration::from_secs(10), |l| l["id"] == id).pop().expect("session/new answer");
        let sid = opened["result"]["sessionId"].as_str().expect("sessionId").to_owned();
        let update = self
            .read_until(Duration::from_secs(10), |l| {
                l["method"] == "session/update" && l["params"]["update"]["sessionUpdate"] == "available_commands_update"
            })
            .pop()
            .expect("available_commands_update");
        (sid, update["params"]["update"]["availableCommands"].clone())
    }

    fn prompt(&mut self, sid: &str, text: &str) -> Value {
        let id = self.send("session/prompt", &json!({"sessionId": sid, "prompt": [{"type": "text", "text": text}]}));
        self.read_until(Duration::from_secs(10), |l| l["id"] == id).pop().expect("prompt answer")
    }

    fn requests(&self) -> Vec<Value> {
        std::fs::read_to_string(&self.log)
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect()
    }
}

impl Drop for Adapter {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn fake_launcher(dir: &Path) -> PathBuf {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake_codex.py");
    #[cfg(windows)]
    {
        let cmd = dir.join("fake_codex.cmd");
        std::fs::write(&cmd, format!("@echo off\r\npython -u \"{}\" %*\r\n", script.display())).expect("write cmd");
        cmd
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let sh = dir.join("fake_codex.sh");
        let quoted = script.to_string_lossy().replace('\'', "'\\''");
        std::fs::write(&sh, format!("#!/bin/sh\nexec python3 -u '{quoted}' \"$@\"\n")).expect("write sh");
        std::fs::set_permissions(&sh, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        sh
    }
}

#[test]
fn announces_enabled_codex_skills_and_attaches_skill_input_on_leading_slash() {
    if common::python_missing() {
        return;
    }
    let skills = json!([
        {"name": "review-diff", "description": "Full review desc", "interface": {"shortDescription": "Review diff"},
         "path": "/repo/.agents/skills/review-diff/SKILL.md", "scope": "repo", "enabled": true},
        {"name": "tools:lint", "description": "Lint the project",
         "path": "/codex/plugins/cache/market/tools/1.0.0/skills/lint/SKILL.md", "scope": "user", "enabled": true},
        {"name": "disabled-skill", "description": "Should be omitted",
         "path": "/repo/.agents/skills/disabled-skill/SKILL.md", "scope": "repo", "enabled": false},
        {"name": "compact", "description": "Must not shadow compact",
         "path": "/repo/.agents/skills/compact/SKILL.md", "scope": "repo", "enabled": true},
    ]);
    let mut adapter = Adapter::start(&skills, &[]);
    let (sid, commands) = adapter.open_session();

    assert_eq!(
        commands,
        json!([
            {"name": "compact", "description": "Summarize the conversation so far to free up context"},
            {"name": "review-diff", "description": "Review diff"},
            {"name": "tools:lint", "description": "Lint the project"},
        ])
    );

    assert_eq!(adapter.prompt(&sid, "/review-diff check src")["result"]["stopReason"], "end_turn");
    assert_eq!(adapter.prompt(&sid, "/tools:lint")["result"]["stopReason"], "end_turn");
    assert_eq!(adapter.prompt(&sid, "please use /review-diff here")["result"]["stopReason"], "end_turn");
    assert_eq!(adapter.prompt(&sid, "/unknown arg")["result"]["stopReason"], "end_turn");
    assert_eq!(adapter.prompt(&sid, "/compact")["result"]["stopReason"], "end_turn");

    let reqs = adapter.requests();
    let turns: Vec<&Value> = reqs.iter().filter(|r| r["method"] == "turn/start").collect();
    assert_eq!(turns.len(), 4, "{turns:#?}");
    assert_eq!(
        turns[0]["params"]["input"],
        json!([
            {"type": "text", "text": "/review-diff check src", "text_elements": []},
            {"type": "skill", "name": "review-diff", "path": "/repo/.agents/skills/review-diff/SKILL.md"},
        ])
    );
    assert_eq!(
        turns[1]["params"]["input"],
        json!([
            {"type": "text", "text": "/tools:lint", "text_elements": []},
            {"type": "skill", "name": "tools:lint", "path": "/codex/plugins/cache/market/tools/1.0.0/skills/lint/SKILL.md"},
        ])
    );
    assert_eq!(
        turns[2]["params"]["input"],
        json!([{"type": "text", "text": "please use /review-diff here", "text_elements": []}]),
        "mid-text skill mentions stay plain text; the host expands them with a skill note"
    );
    assert_eq!(
        turns[3]["params"]["input"],
        json!([{"type": "text", "text": "/unknown arg", "text_elements": []}]),
        "unknown slash commands stay plain text"
    );
    let compacts: Vec<&Value> = reqs.iter().filter(|r| r["method"] == "thread/compact/start").collect();
    assert_eq!(compacts.len(), 1, "/compact still compacts the thread");

    // Steering a running turn with a leading skill attaches the skill item to `turn/steer` too.
    let held_id = adapter
        .send("session/prompt", &json!({"sessionId": sid, "prompt": [{"type": "text", "text": "hold-for-steer"}]}));
    // Wait for the streamed chunk that follows `turn/started`, so `Session` has recorded the active turn id.
    adapter.read_until(Duration::from_secs(10), |l| {
        l["method"] == "session/update" && l["params"]["update"]["sessionUpdate"] == "agent_message_chunk"
    });
    let steer_id = adapter.send(
        "_session/steering",
        &json!({"sessionId": sid, "prompt": [{"type": "text", "text": "/review-diff focus on tests"}]}),
    );
    let mut got_steer = false;
    let mut got_held = false;
    while !(got_steer && got_held) {
        let lines = adapter.read_until(Duration::from_secs(10), |l| l["id"] == steer_id || l["id"] == held_id);
        for line in lines {
            if line["id"] == steer_id {
                assert_eq!(line["result"]["outcome"], "injected");
                got_steer = true;
            }
            if line["id"] == held_id {
                assert_eq!(line["result"]["stopReason"], "end_turn");
                got_held = true;
            }
        }
    }
    let reqs = adapter.requests();
    let steers: Vec<&Value> = reqs.iter().filter(|r| r["method"] == "turn/steer").collect();
    assert_eq!(steers.len(), 1);
    assert_eq!(
        steers[0]["params"]["input"],
        json!([
            {"type": "text", "text": "/review-diff focus on tests", "text_elements": []},
            {"type": "skill", "name": "review-diff", "path": "/repo/.agents/skills/review-diff/SKILL.md"},
        ])
    );
}

#[test]
fn refreshes_available_commands_on_skills_changed_notification() {
    if common::python_missing() {
        return;
    }
    let initial = json!([
        {"name": "review-diff", "description": "Review diff",
         "path": "/repo/.agents/skills/review-diff/SKILL.md", "scope": "repo", "enabled": true},
    ]);
    let mut adapter = Adapter::start(&initial, &[]);
    let (sid, commands) = adapter.open_session();
    assert_eq!(commands.as_array().unwrap().len(), 2);

    let updated = json!([
        {"name": "review-diff", "description": "Review diff",
         "path": "/repo/.agents/skills/review-diff/SKILL.md", "scope": "repo", "enabled": true},
        {"name": "added-skill", "description": "Fresh skill",
         "path": "/repo/.agents/skills/added-skill/SKILL.md", "scope": "repo", "enabled": true},
    ]);
    std::fs::write(&adapter.skills_file, updated.to_string()).expect("update skills");
    assert_eq!(adapter.prompt(&sid, "trigger-skills-changed")["result"]["stopReason"], "end_turn");

    let refreshed = adapter
        .read_until(Duration::from_secs(10), |l| {
            l["method"] == "session/update" && l["params"]["update"]["sessionUpdate"] == "available_commands_update"
        })
        .pop()
        .expect("refreshed commands");
    assert_eq!(
        refreshed["params"]["update"]["availableCommands"],
        json!([
            {"name": "compact", "description": "Summarize the conversation so far to free up context"},
            {"name": "review-diff", "description": "Review diff"},
            {"name": "added-skill", "description": "Fresh skill"},
        ])
    );
    assert_eq!(adapter.prompt(&sid, "/added-skill run")["result"]["stopReason"], "end_turn");
    let last_turn = adapter.requests().into_iter().rfind(|r| r["method"] == "turn/start").expect("turn/start");
    assert_eq!(
        last_turn["params"]["input"][1],
        json!({"type": "skill", "name": "added-skill", "path": "/repo/.agents/skills/added-skill/SKILL.md"})
    );
}

#[test]
fn falls_back_to_compact_when_skills_list_is_unsupported() {
    if common::python_missing() {
        return;
    }
    let mut adapter = Adapter::start(&json!([]), &[("FAKE_CODEX_NO_SKILLS_LIST", "1")]);
    let (_sid, commands) = adapter.open_session();
    assert_eq!(
        commands,
        json!([{"name": "compact", "description": "Summarize the conversation so far to free up context"}])
    );
}
