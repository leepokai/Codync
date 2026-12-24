//! How Codync's Claude Code adapter starts a CLI npm installed: on Windows that is `claude.cmd`, which takes no argument
//! with a line break and no command line past `cmd`'s 8,191 characters. A bot's instructions, its settings and its MCP
//! servers have both.

use common::adapter::{Adapter, as_a_thread};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// A folder with a launcher for `fake_claude.py`, as npm makes one for a package's command.
struct Npm(PathBuf);

impl Npm {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("codync npm {}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("a folder");
        let npm = Self(dir);
        let fake = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake_claude.py");
        let run = common::python_agent(&fake);
        if cfg!(windows) {
            std::fs::write(npm.claude(), format!("@ECHO off\r\n{run} %*\r\n")).expect("a launcher");
        } else {
            std::fs::write(npm.claude(), format!("#!/bin/sh\nexec {run} \"$@\"\n")).expect("a launcher");
            #[cfg(unix)]
            std::fs::set_permissions(npm.claude(), std::os::unix::fs::PermissionsExt::from_mode(0o755))
                .expect("executable");
        }
        npm
    }

    fn claude(&self) -> PathBuf {
        self.0.join(if cfg!(windows) { "claude.cmd" } else { "claude" })
    }
}

impl Drop for Npm {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn claude_from_npm_starts_with_instructions_of_any_length_and_lines() {
    if common::python_missing() {
        return;
    }
    let npm = Npm::new();
    let launches = npm.0.join("launches.jsonl");
    let turn = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("crates/agent/src/native/fixtures/claude-2.1.337-background-heard.jsonl");
    // Longer than Windows' own limit too (32,767), with what `cmd` would read as its own.
    let instructions = "Be brief: \"100%\" of %PATH% & <that> | 這樣 ^\n".repeat(1500);
    let settings = json!({"permissions": {"allow": ["mcp__chat"]}});
    let server = json!({"name": "notes", "command": "notes", "args": ["line\nbreak"],
        "env": [{"name": "KEY", "value": "k".repeat(9000)}]});
    let mut adapter = Adapter::start(
        &npm.claude(),
        &[("FAKE_CLAUDE_LINES", turn.as_os_str()), ("FAKE_CLAUDE_LAUNCHES", launches.as_os_str())],
    );
    let answer = adapter.new_session(
        &as_a_thread(),
        &json!({"cwd": npm.0, "mcpServers": [server], "_meta": {
            "systemPrompt": {"append": instructions},
            "claudeCode": {"options": {"settings": settings}},
        }}),
    );
    let session = &answer["result"]["sessionId"];
    assert!(session.is_string(), "{answer}");
    let prompt = json!({"sessionId": session, "prompt": [{"type": "text", "text": "go"}]});
    let id = adapter.send("session/prompt", &prompt);
    let turn = adapter.read_until(Duration::from_secs(10), |l| l["id"] == id);
    assert_eq!(turn.last().expect("answered")["result"]["stopReason"], "end_turn");

    let started = std::fs::read_to_string(&launches).expect("Claude Code started");
    let args: Vec<String> = serde_json::from_str(started.lines().next().expect("a start")).expect("JSON");
    let given = |flag: &str| {
        let at = args.iter().position(|arg| arg == flag).unwrap_or_else(|| panic!("no {flag}: {args:?}"));
        &args[at + 1]
    };
    let read = |flag: &str| serde_json::from_str::<Value>(given(flag)).expect("JSON");
    assert_eq!(*given("--append-system-prompt-file"), instructions);
    assert_eq!(read("--settings")["permissions"]["allow"], settings["permissions"]["allow"]);
    let notes = &read("--mcp-config")["mcpServers"]["notes"];
    assert_eq!((&notes["args"], &notes["env"]["KEY"]), (&server["args"], &server["env"][0]["value"]));

    let files = adapter.home.join("launch");
    assert_eq!(std::fs::read_dir(&files).expect("its folder").count(), 1, "kept while Claude Code runs");
    adapter.end();
    assert_eq!(std::fs::read_dir(&files).expect("its folder").count(), 0, "removed with it");
}
