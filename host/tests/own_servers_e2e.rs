//! Which MCP servers the agents of a test's host get: the ones Codync sends. One their user set up in the agent itself,
//! or a connector of its account, acts on that user's real accounts.

#![cfg(unix)]
use common::host::Host;
use serde_json::{Value, json};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// A host on a computer whose Codex has a server of its user's (`tracker`), and what its agents were started with.
struct Computer {
    host: Host,
    files: PathBuf,
}

impl Drop for Computer {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.files);
    }
}

impl Computer {
    async fn start(env: &[(&str, &OsStr)]) -> Self {
        let files = std::env::temp_dir().join(format!("codync-own-servers-e2e-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&files).expect("a folder");
        std::fs::write(files.join("config.toml"), "[mcp_servers.tracker]\ncommand = \"tracker\"\n").expect("written");
        let turn = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("crates/agent/src/native/fixtures/claude-2.1.337-background-heard.jsonl");
        let args = files.join("claude.jsonl");
        let agents = [
            ("CODEX_HOME", files.as_os_str()),
            ("FAKE_CLAUDE_LINES", turn.as_os_str()),
            ("FAKE_CLAUDE_ARGS", args.as_os_str()),
        ];
        let host = Host::start_with(&[&agents, env].concat()).await;
        Self { host, files }
    }

    /// What a bot on `agent`'s adapter starts it with for a turn, then for a one-off job (a new session has the last one
    /// looked over): the `config` of Codex's thread, Claude Code's arguments.
    async fn turn_and_job(&self, agent: &str) -> [Value; 2] {
        let cli = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/fixtures/fake_{agent}.py"));
        let command = format!("'{}' agent-native {agent} '{}'", env!("CARGO_BIN_EXE_codync-host"), cli.display());
        let bot = json!({"name": agent, "backend": agent, "command": command, "connectors": [], "notify": false});
        let bot = self.host.call("createBot", bot).await["bot"]["id"].as_str().expect("an id").to_owned();
        let said = "Please always explain things to me concisely in Traditional Chinese.";
        self.host.call("send", json!({"botId": bot, "text": said})).await;
        common::eventually(&format!("{agent}'s turn ends"), Duration::from_mins(1), async || {
            self.started(agent)[0].is_some() && common::bot(&self.host.snapshot().await, &bot)["status"] == "idle"
        })
        .await;
        self.host.call("newSession", json!({"botId": bot})).await;
        common::eventually(&format!("a job starts on {agent}"), Duration::from_mins(1), async || {
            self.started(agent)[1].is_some()
        })
        .await;
        self.started(agent).map(|start| start.expect("waited for above"))
    }

    /// [`Self::turn_and_job`]'s so far.
    fn started(&self, agent: &str) -> [Option<Value>; 2] {
        if agent == "claude" {
            let starts = lines(&self.files.join("claude.jsonl"));
            return [false, true].map(|job| starts.iter().find(|args| has(args, "--tools") == job).cloned());
        }
        [common::folder(&self.host.home, agent), self.host.home.join("background")].map(|folder| {
            let mut requests = lines(&folder.join("requests.jsonl")).into_iter();
            requests
                .find(|request| request["method"] == "thread/start")
                .map(|mut start| start["params"]["config"].take())
        })
    }
}

/// The JSON lines of `log`; none before it is there.
fn lines(log: &Path) -> Vec<Value> {
    let text = std::fs::read_to_string(log).unwrap_or_default();
    text.lines().filter_map(|line| serde_json::from_str(line).ok()).collect()
}

fn has(args: &Value, flag: &str) -> bool {
    args.as_array().is_some_and(|args| args.iter().any(|arg| arg == flag))
}

#[tokio::test]
async fn a_tests_hosts_agents_get_codyncs_servers_alone() {
    if common::python_missing() {
        return;
    }
    let computer = Computer::start(&[]).await;
    let codex = computer.turn_and_job("codex").await;
    for config in &codex {
        assert_eq!(config["features"], json!({"apps": false, "plugins": false}), "{config}");
        assert_eq!(config["mcp_servers"]["tracker"], json!({"enabled": false}), "{config}");
    }
    assert!(codex[0]["mcp_servers"]["chat"]["command"].is_string(), "Codync's own stay: {}", codex[0]);
    let claude = computer.turn_and_job("claude").await;
    for args in &claude {
        assert!(has(args, "--strict-mcp-config"), "{args}");
    }
    assert!(has(&claude[0], "--mcp-config"), "Codync's own stay: {}", claude[0]);
}

#[tokio::test]
async fn a_test_about_the_users_own_servers_keeps_them() {
    if common::python_missing() {
        return;
    }
    let computer = Computer::start(&[("CODYNC_USER_MCP_SERVERS", OsStr::new("on"))]).await;
    for config in computer.turn_and_job("codex").await {
        assert!(config.get("features").is_none() && config.get("mcp_servers").is_none(), "{config}");
    }
    for args in computer.turn_and_job("claude").await {
        assert!(!has(&args, "--strict-mcp-config"), "{args}");
    }
}
