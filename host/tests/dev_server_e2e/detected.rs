//! What a bot leaves running through its shell.

use super::*;
use std::ffi::OsStr;

/// The server `bot`'s agent left listening on `port`, once it shows.
async fn left_server(host: &Host, bot: &str, port: u16) -> Value {
    let is_it = |s: &Value| s["managed"] == false && s["ports"][0]["port"] == port;
    let list = wait_for(host, bot, "the agent's server shows", |list| list.iter().any(is_it)).await;
    list.into_iter().find(is_it).expect("waited for above")
}

#[tokio::test]
async fn what_an_agent_leaves_running_shows_and_can_be_stopped() {
    let host = Host::start().await;
    let port = free_low_port();
    let bot = agent_bot(&host, port).await;
    host.reply(&bot, "run it").await;
    let found = left_server(&host, &bot, port).await;
    assert_eq!(found["status"], "running");
    assert!(found["id"].as_str().unwrap().starts_with("detected:"));

    // It can't start again, so asking leaves it running.
    let refused = host.refused("devServerRestart", json!({"botId": bot, "id": found["id"]})).await;
    assert!(refused.contains("unknown dev server"), "{refused}");
    assert!(serves(port));

    stop(&host, &bot, &found["id"], port).await;
    wait_for(&host, &bot, "it no longer shows", <[Value]>::is_empty).await;
    // An id that was never found stops nothing.
    let error = host.refused("devServerStop", json!({"botId": bot, "id": "detected:1"})).await;
    assert!(error.contains("unknown dev server"), "{error}");
}

/// A `ps` that fails once a file named `broken` sits beside it, in a folder of its own to put first on a host's PATH.
#[cfg(unix)]
fn breakable_ps() -> PathBuf {
    use std::os::unix::fs::PermissionsExt as _;
    let folder = std::env::temp_dir().join(format!("codync-ps-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&folder).expect("create the test folder");
    let script = format!("#!/bin/sh\n[ -e '{}/broken' ] && exit 1\nexec /bin/ps \"$@\"\n", folder.display());
    std::fs::write(folder.join("ps"), script).expect("write the test file");
    std::fs::set_permissions(folder.join("ps"), std::fs::Permissions::from_mode(0o755))
        .expect("make the script executable");
    folder
}

#[cfg(unix)]
#[tokio::test]
async fn stopping_what_an_agent_left_running_fails_while_its_processes_cant_be_read() {
    let folder = breakable_ps();
    let host = Host::start_with(&[(common::PATH_FIRST, folder.as_os_str())]).await;
    let port = free_low_port();
    let bot = agent_bot(&host, port).await;
    host.reply(&bot, "run it").await;
    let id = left_server(&host, &bot, port).await["id"].clone();

    std::fs::write(folder.join("broken"), "").unwrap();
    let refused = host.refused("devServerStop", json!({"botId": bot, "id": id})).await;
    assert!(refused.contains("couldn't check the agent's processes"), "{refused}");
    assert!(serves(port));
    assert!(servers(&host, &bot).await.iter().any(|s| s["id"] == id), "it still shows");

    std::fs::remove_file(folder.join("broken")).unwrap();
    stop(&host, &bot, &id, port).await;
    std::fs::remove_dir_all(&folder).unwrap();
}

/// A bot on Codex through Codync's own adapter: a Codex whose shell keeps its commands running (`codex_shell.py`, whose
/// words its messages are).
async fn codex_bot(host: &Host, name: &str) -> String {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("crates/agent/tests/fixtures/codex_shell.py");
    let codex = codync_agent::shell::python_bin(&script, &host.home);
    let words = [common::host_binary(), "agent-native".into(), "codex".into(), codex.into()];
    let command = words.map(|word| codync_agent::shell::quote(&word.to_string_lossy())).join(" ");
    let bot = json!({"name": name, "backend": "custom", "command": command, "connectors": [], "notify": false});
    host.call("createBot", bot).await["bot"]["id"].as_str().expect("id is a string").to_owned()
}

/// Waits past the idle stop of every agent that answered by now: a bot that answers after them, and leaves nothing
/// running, has its agent stopped.
async fn idle_stops_pass(host: &Host) {
    let resting = codex_bot(host, "Resting").await;
    host.reply(&resting, "hello").await;
    agent_stops(host, &resting).await;
}

/// A server Codex left running shows among its bot's servers and keeps its agent past the idle stop, which ends the
/// agent of a bot that left nothing. On Windows all that runs under Codync's adapter was taken for Codync's own, so the
/// server didn't show and ended with the idle agent.
#[tokio::test]
async fn what_codex_leaves_running_shows_and_keeps_its_agent() {
    let host = Host::start_with(&[("CODYNC_IDLE_STOP_SECS", OsStr::new("2"))]).await;
    let bot = codex_bot(&host, "Serving").await;
    let port = free_low_port();
    host.reply(&bot, &format!("run {}\nuntil {port}", server_command(port))).await;
    idle_stops_pass(&host).await;
    assert!(serves(port), "the server ended with its idle agent");

    let server = left_server(&host, &bot, port).await;
    stop(&host, &bot, &server["id"], port).await;
    agent_stops(&host, &bot).await;
}

/// A server is meant to stay, so a routine's run whose agent left one running ends with its turn.
#[tokio::test]
async fn a_routine_run_that_leaves_a_server_running_ends() {
    let host = Host::start().await;
    let bot = codex_bot(&host, "Builder").await;
    let port = free_low_port();
    run_routine(&host, &bot, &format!("run {}\nuntil {port}", server_command(port))).await;
}

/// Any other command holds the thread's task until it ends, past its agent's idle stop too: then the thread is asked for
/// its report.
#[tokio::test]
async fn a_thread_waits_for_the_command_its_codex_left_at_work() {
    let env = [("CODYNC_OWN_TURN_WAIT_SECS", OsStr::new("1")), ("CODYNC_IDLE_STOP_SECS", OsStr::new("2"))];
    let host = Host::start_with(&env).await;
    let bot = codex_bot(&host, "Builder").await;
    let gate = host.home.join("gate");
    let text = format!("run {}", common::until_there(&gate));
    host.call("startThread", json!({"botId": bot, "text": text})).await;

    let waits = |t: &Value| t["status"] == "working" && t["phase"] == "background";
    host.task(&bot, "the task waits on the command", waits).await;
    idle_stops_pass(&host).await;
    host.task(&bot, "the task still waits on it", waits).await;
    std::fs::write(&gate, "").expect("open the gate");
    host.task(&bot, "the task is reported", |t| t["status"] == "done" && t["result"] == "ok").await;
}
