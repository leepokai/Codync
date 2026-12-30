//! Which MCP servers the agents of a test's host get: the ones Codync sends. One their user set up in the agent itself,
//! or a connector of its account, acts on that user's real accounts.

#![cfg(unix)]
use common::host::Host;
use serde_json::{Value, json};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// A host on a computer whose Codex has a server of its user's (`tracker`), and what its agents were started with. Its
/// bots have a connector added in Codync, and a project whose `.mcp.json` has a server (`docs`, for Claude Code alone).
struct Computer {
    host: Host,
    files: PathBuf,
    connector: String,
}

impl Drop for Computer {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.files);
    }
}

impl Computer {
    async fn start(env: &[(&str, &OsStr)]) -> Self {
        let files = std::env::temp_dir().join(format!("codync-own-servers-e2e-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(files.join("project")).expect("a folder");
        std::fs::write(files.join("config.toml"), "[mcp_servers.tracker]\ncommand = \"tracker\"\n").expect("written");
        std::fs::write(files.join("project/.mcp.json"), r#"{"mcpServers": {"docs": {"command": "docs"}}}"#)
            .expect("written");
        let turn = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("crates/agent/src/native/fixtures/claude-2.1.337-background-heard.jsonl");
        let launches = files.join("claude.jsonl");
        let agents = [
            ("CODEX_HOME", files.as_os_str()),
            ("FAKE_CLAUDE_LINES", turn.as_os_str()),
            ("FAKE_CLAUDE_LAUNCHES", launches.as_os_str()),
        ];
        let host = Host::start_with(&[&agents, env].concat()).await;
        let added =
            host.call("installConnector", json!({"name": "Notes", "command": common::python(), "args": []})).await;
        let connector = added["connector"]["id"].as_str().expect("the added connector's id").to_owned();
        Self { host, files, connector }
    }

    /// What a bot on `agent`'s adapter starts it with for a turn, then for a one-off job (a new session has the last one
    /// looked over): the `config` of Codex's thread, Claude Code's arguments.
    async fn turn_and_job(&self, agent: &str, disable: bool) -> [Value; 2] {
        let cli = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/fixtures/fake_{agent}.py"));
        let command = format!("'{}' agent-native {agent} '{}'", env!("CARGO_BIN_EXE_codync-host"), cli.display());
        let bot = json!({"name": agent, "backend": agent, "command": command, "notify": false,
            "connectors": [self.connector], "projects": [self.files.join("project")]});
        let bot = self.host.call("createBot", bot).await["bot"]["id"].as_str().expect("an id").to_owned();
        if disable {
            self.host.call("updateBot", json!({"id": bot, "harnessMcp": false})).await;
        }
        self.host.call("setProjectSettings", json!({"botId": bot, "on": true})).await;
        let said = "Please always explain things to me concisely in Traditional Chinese.";
        self.host.call("send", json!({"botId": bot, "text": said})).await;
        common::eventually(&format!("{agent}'s turn ends"), Duration::from_mins(1), async || {
            self.started(agent)[0].is_some() && common::steer::idle(&self.host, &bot).await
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

/// What Codync sends stays: each of `names` is one of the `servers` a session got.
fn assert_sent(servers: &Value, names: &[&str]) {
    for name in names {
        assert!(servers[name]["command"].is_string(), "no {name} in {servers}");
    }
}

#[tokio::test]
async fn a_tests_hosts_agents_get_codyncs_servers_alone() {
    if common::python_missing() {
        return;
    }
    let computer = Computer::start(&[]).await;
    check_off(&computer, false).await;
}

#[tokio::test]
async fn bots_may_drop_the_agents_servers_without_losing_codyncs() {
    if common::python_missing() {
        return;
    }
    let computer = Computer::start(&[("CODYNC_USER_MCP_SERVERS", OsStr::new("on"))]).await;
    check_off(&computer, true).await;
}

async fn check_off(computer: &Computer, disable: bool) {
    let codex = computer.turn_and_job("codex", disable).await;
    for config in &codex {
        assert_eq!(config["features"], json!({"apps": false, "plugins": false}), "{config}");
        assert_eq!(config["mcp_servers"]["tracker"], json!({"enabled": false, "command": "true"}), "{config}");
    }
    assert_sent(&codex[0]["mcp_servers"], &["chat", &computer.connector]);
    let claude = computer.turn_and_job("claude", disable).await;
    for args in &claude {
        assert!(has(args, "--strict-mcp-config"), "{args}");
    }
    let args = claude[0].as_array().expect("arguments");
    let config = args.iter().position(|arg| arg == "--mcp-config").and_then(|at| args[at + 1].as_str());
    let config: Value = serde_json::from_str(config.expect("servers")).expect("JSON");
    assert_sent(&config["mcpServers"], &["chat", &computer.connector, "docs"]);
}

#[tokio::test]
async fn a_test_about_the_users_own_servers_keeps_them() {
    if common::python_missing() {
        return;
    }
    let computer = Computer::start(&[("CODYNC_USER_MCP_SERVERS", OsStr::new("on"))]).await;
    for config in computer.turn_and_job("codex", false).await {
        assert!(config.get("features").is_none() && config.get("mcp_servers").is_none(), "{config}");
    }
    for args in computer.turn_and_job("claude", false).await {
        assert!(!has(&args, "--strict-mcp-config"), "{args}");
    }
}
