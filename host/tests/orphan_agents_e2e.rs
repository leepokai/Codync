//! Claude Code and Codex run in a session of their own under Codync's adapter, under the agent's shim: whichever of the
//! three above them is killed, they stop with everything they run, and no new one starts on the turn before that.

#![cfg(unix)]
use common::host::Host;
use serde_json::json;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

/// The longest a late adapter keeps its agent: its own 10 s, then the tree's unwinding.
const STOPPED: Duration = Duration::from_secs(40);

/// A bot mid-turn on `harness`'s adapter (`claude`, `codex`), its CLI `fixtures/orphan_cli.py`.
struct Working {
    host: Host,
    folder: PathBuf,
}

impl Working {
    async fn start(harness: &str) -> Self {
        let host = Host::start_with(&[("CODYNC_AGENT_SHIMS", OsStr::new("on"))]).await;
        let cli = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/orphan_cli.py");
        let command = format!("'{}' agent-native {harness} '{}'", env!("CARGO_BIN_EXE_codync-host"), cli.display());
        let bot = json!({"name": "Busy", "backend": "custom", "command": command, "connectors": [], "notify": false});
        let id = host.call("createBot", bot).await["bot"]["id"].as_str().expect("an id").to_owned();
        let folder = common::folder(&host.home, "Busy");
        host.call("send", json!({"botId": id, "text": "go"})).await;
        common::eventually("the turn starts", Duration::from_mins(1), async || folder.join("turn").exists()).await;
        Self { host, folder }
    }

    /// The pids in the `name`d file, `field` of each line.
    fn pids(&self, name: &str, field: usize) -> Vec<String> {
        let noted = std::fs::read_to_string(self.folder.join(name)).unwrap_or_default();
        noted.lines().filter_map(|line| Some(line.split(' ').nth(field)?.to_owned())).collect()
    }

    /// The first CLI started and the command it runs.
    fn agent(&self) -> [String; 2] {
        [self.pids("cli.pid", 0)[0].clone(), self.pids("command.pid", 0)[0].clone()]
    }

    fn adapter(&self) -> String {
        self.pids("cli.pid", 1)[0].clone()
    }

    async fn agent_stops(&self) {
        let agent = self.agent();
        common::eventually("the agent and its command stop", STOPPED, async || {
            !agent.iter().any(|pid| common::alive(pid))
        })
        .await;
    }

    /// The next host resumes the turn on a new agent, once nothing of the first one runs.
    async fn resumes_alone(&mut self) {
        self.host.restart(|_| {}).await;
        common::eventually("the turn resumes", Duration::from_mins(2), async || self.pids("cli.pid", 0).len() > 1)
            .await;
        assert!(!self.agent().iter().any(|pid| common::alive(pid)));
        assert_eq!(self.pids("overlap", 0), Vec::<String>::new(), "an earlier agent still ran as another started");
    }
}

fn signal(name: &str, pid: &str) {
    assert!(Command::new("kill").args([name, pid]).status().expect("kill runs").success());
}

fn parent(pid: &str) -> String {
    let out = Command::new("ps").args(["-o", "ppid=", "-p", pid]).output().expect("ps runs");
    String::from_utf8(out.stdout).expect("a number").trim().to_owned()
}

#[tokio::test]
async fn a_killed_adapters_agent_stops() {
    if common::python_missing() {
        return;
    }
    for harness in ["claude", "codex"] {
        let working = Working::start(harness).await;
        signal("-KILL", &working.adapter());
        working.agent_stops().await;
    }
}

#[tokio::test]
async fn an_adapter_too_slow_to_stop_its_agent_leaves_none_behind() {
    if common::python_missing() {
        return;
    }
    for harness in ["claude", "codex"] {
        let mut working = Working::start(harness).await;
        // It never gets to stopping its agent, as on a computer too busy to run it in time. The host crashed, and its
        // agent's shim is told to stop it (as the next host does with one it doesn't take over).
        signal("-STOP", &working.adapter());
        working.host.crash();
        common::host::stop_shims(&working.host.home);
        working.agent_stops().await;
        working.resumes_alone().await;
    }
}

#[tokio::test]
async fn a_crashed_hosts_turn_resumes_once_its_agent_is_gone() {
    if common::python_missing() {
        return;
    }
    let mut working = Working::start("claude").await;
    working.host.crash();
    common::host::stop_shims(&working.host.home);
    working.resumes_alone().await;
}

#[tokio::test]
async fn an_agent_that_outlived_its_host_shim_and_adapter_stops_before_its_turn_resumes() {
    if common::python_missing() {
        return;
    }
    for harness in ["claude", "codex"] {
        let mut working = Working::start(harness).await;
        let adapter = working.adapter();
        let shim = parent(&adapter);
        working.host.crash();
        signal("-KILL", &shim);
        signal("-KILL", &adapter);
        assert!(working.agent().iter().all(|pid| common::alive(pid)), "nothing above it is left to stop it");
        working.resumes_alone().await;
    }
}
