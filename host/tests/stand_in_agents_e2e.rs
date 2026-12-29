//! Which agent CLI a running host starts when a stand-in takes a real one's place, as the desktop e2e sandbox's do
//! (`host/tests/fixtures/bin`). The "real" `agy` here is a second stand-in that logs how it is started: no agent of this
//! computer runs.

#![cfg(unix)]
use common::host::Host;
use serde_json::{Value, json};
use std::ffi::OsStr;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// A computer with a "real" `agy` in the folder `installed`, ahead of which the empty folder `stand_ins` is searched.
struct Computer {
    root: PathBuf,
    stand_ins: PathBuf,
    installed: PathBuf,
}

impl Computer {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("codync-stand-ins-{}", uuid::Uuid::new_v4()));
        let [home, stand_ins, installed] = ["home", "stand-ins", "installed"].map(|d| root.join(d));
        for dir in [&home, &stand_ins, &installed] {
            std::fs::create_dir_all(dir).expect("create the test folder");
        }
        let computer = Self { root, stand_ins, installed };
        Self::write_agy(&computer.installed);
        computer
    }

    /// An `agy` in `dir` that logs its arguments to `<dir>/starts.log`.
    fn write_agy(dir: &Path) {
        let log = dir.join("starts.log");
        let agent = common::fixture_command("turbo_agent.py", "\"$@\"");
        write_script(&dir.join("agy"), &format!("echo \"$*\" >> '{}'\nexec {agent}", log.display()));
    }

    /// How often the `agy` in `dir` was started as an agent (not for its version).
    fn agent_starts(dir: &Path) -> usize {
        let log = std::fs::read_to_string(dir.join("starts.log")).unwrap_or_default();
        log.lines().filter(|line| line.starts_with("acp")).count()
    }

    /// A host on this computer, whose home and login shell hold none of the real one's agents.
    async fn host(&self, extra: &[(&str, &OsStr)]) -> Host {
        let home = self.root.join("home");
        let path = std::env::join_paths([self.installed.as_path(), Path::new("/usr/bin"), Path::new("/bin")])
            .expect("test paths hold no path separator");
        let shell = self.root.join("shell");
        write_script(&shell, &format!("PATH='{}'\nexport PATH\nexec /bin/sh -c \"$2\"", path.to_string_lossy()));
        let mut env = vec![
            ("HOME", home.as_os_str()),
            ("SHELL", shell.as_os_str()),
            ("PATH", path.as_os_str()),
            (common::PATH_FIRST, self.stand_ins.as_os_str()),
        ];
        env.extend_from_slice(extra);
        Host::start_with(&env).await
    }
}

impl Drop for Computer {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// An executable shell script at `path` that runs `body`.
fn write_script(path: &Path, body: &str) {
    std::fs::write(path, format!("#!/bin/sh\n{body}\n")).expect("write the test file");
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).expect("make the script executable");
}

fn agy_path(hello: &Value) -> Value {
    let agents = hello["backends"].as_array().expect("a list of agents");
    agents.iter().find(|a| a["id"] == "antigravity").expect("Antigravity is listed")["path"].clone()
}

/// An Antigravity bot in Turbo, in which the scripted `agy` answers without asking.
async fn antigravity_bot(host: &Host) -> String {
    let made = host
        .call(
            "createBot",
            json!({"name": "Ann", "backend": "antigravity", "connectors": [], "skills": [], "notify": false}),
        )
        .await;
    let id = made["bot"]["id"].as_str().expect("the bot has an id").to_owned();
    host.call("updateBot", json!({"id": id, "mode": "bypassPermissions"})).await;
    id
}

/// Each message would cause a separate allow-once request without the launch flag.
#[tokio::test]
async fn full_access_survives_a_signed_out_handoff_for_seven_commands() {
    if common::python_missing() {
        return;
    }
    let computer = Computer::new();
    let host = computer.host(&[]).await;
    let made = host
        .call(
            "createBot",
            json!({
                "name": "Review", "backend":"codex", "command":common::fixture_command("relay_agent.py", "primary"),
                "connectors":[], "skills":[], "notify":false
            }),
        )
        .await;
    let bot = made["bot"]["id"].as_str().unwrap();
    host.call("updateBot", json!({"id":bot, "mode":"agent-full-access", "fallbacks":[{"backend":"antigravity"}]}))
        .await;
    std::fs::write(host.workspace(bot).join("primary.signedout"), "").unwrap();
    for i in 1..=7 {
        host.reply(bot, &format!("Check {i}")).await;
    }
    let history = host.call("history", json!({"botId": bot})).await;
    let answers = history["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry["kind"] == "agent" && entry["data"]["text"] == "turbo: True, asked: never")
        .count();
    assert_eq!(answers, 7);
    let starts = std::fs::read_to_string(computer.installed.join("starts.log")).unwrap();
    assert!(
        starts.lines().any(|line| line.starts_with("acp ")
            && line.split_whitespace().any(|arg| arg == "--dangerously-skip-permissions"))
    );
}

/// The host checks `agy`'s version once, as here for its model list, and keeps the answer. An `agy` put ahead of it
/// since is the one the agent list shows, and must be the one a bot talks to.
#[tokio::test]
async fn a_bot_runs_the_agy_the_agent_list_shows() {
    if common::python_missing() {
        return;
    }
    let computer = Computer::new();
    let host = computer.host(&[]).await;
    assert_eq!(agy_path(&host.call("hello", json!({})).await), json!(computer.installed.join("agy")));
    host.post("agentModels", &json!({"backend": "antigravity"})).await;
    let before = Computer::agent_starts(&computer.installed);
    assert!(before > 0, "its model list is read from the agy installed");

    Computer::write_agy(&computer.stand_ins);
    assert_eq!(agy_path(&host.call("hello", json!({})).await), json!(computer.stand_ins.join("agy")));
    let bot = antigravity_bot(&host).await;
    host.reply(&bot, "hello").await;
    let after = Computer::agent_starts(&computer.installed);
    assert_eq!(after, before, "the message went to the agy that was there before");
    assert_eq!(Computer::agent_starts(&computer.stand_ins), 1);
}

/// An e2e sandbox's host (`CODYNC_REFUSE_REAL_AGENTS`) gives a message to no agent installed on the computer, and notes
/// it for the run to fail; one on a stand-in answers.
#[tokio::test]
async fn an_e2e_sandbox_gives_no_message_to_an_agent_installed_on_the_computer() {
    if common::python_missing() {
        return;
    }
    let computer = Computer::new();
    let refusals = computer.root.join("refused.log");
    let host = computer.host(&[("CODYNC_REFUSE_REAL_AGENTS", refusals.as_os_str())]).await;
    let bot = antigravity_bot(&host).await;
    host.call("send", json!({"botId": bot, "text": "hello", "clientNonce": "first"})).await;
    common::eventually("the refusal", Duration::from_secs(30), async || {
        let noted = std::fs::read_to_string(&refusals).unwrap_or_default();
        noted.lines().any(|line| line == "antigravity\tinstalled CLI")
            && common::bot(&host.snapshot().await, &bot)["status"] != "working"
    })
    .await;
    assert_eq!(Computer::agent_starts(&computer.installed), 0, "the installed agy was started");

    Computer::write_agy(&computer.stand_ins);
    host.reply(&bot, "hello again").await;
    assert_eq!(Computer::agent_starts(&computer.installed), 0);
    assert_eq!(Computer::agent_starts(&computer.stand_ins), 1, "a stand-in works");
}
