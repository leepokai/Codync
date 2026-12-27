//! A sign-in done in a terminal outside Codync, after an agent refused a prompt for auth (#1635). The host has a home of
//! its own and a stand-in Claude Code (`fixtures/sign_in_claude.py`): the computer's agents and logins stay out.

#![cfg(unix)]
use common::host::Host;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// A host whose `claude` is the stand-in, and that Claude Code's home.
async fn host() -> (Host, PathBuf) {
    let data = std::env::temp_dir().join(format!("codync-sign-in-{}", uuid::Uuid::new_v4()));
    let home = data.join("home");
    std::fs::create_dir_all(home.join(".claude")).expect("create Claude Code's folder");
    let bin = data.join("bin");
    std::fs::create_dir_all(&bin).expect("create the test folder");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/sign_in_claude.py");
    std::os::unix::fs::symlink(fixture, bin.join("claude")).expect("link the stand-in");
    let env = [
        (common::PATH_FIRST, bin.as_os_str()),
        ("PATH", "/usr/bin:/bin".as_ref()),
        ("HOME", home.as_os_str()),
        ("ZDOTDIR", home.as_os_str()),
        // The tests can run in a Claude Code whose login is in a folder of its own.
        ("CLAUDE_CONFIG_DIR", "".as_ref()),
        ("CODYNC_AGENT_CHECKS", "on".as_ref()),
    ];
    (Host::start_in(data, &env).await, home)
}

/// Saves `login` as Claude Code's in `folder`, as `claude auth login` in a terminal does.
fn sign_in(folder: &Path, login: &str) {
    std::fs::write(folder.join(".credentials.json"), login).expect("save the login");
}

/// What *Check again* reads.
async fn check_again(host: &Host) -> Value {
    host.call("agentAuth", json!({"backend": "claude"})).await["signedIn"].clone()
}

async fn new_bot(host: &Host) -> String {
    let bot = json!({"name": "Claude", "backend": "claude", "connectors": [], "notify": false});
    host.call("createBot", bot).await["bot"]["id"].as_str().expect("createBot returns an id").to_owned()
}

/// Waits until `bot`'s chat has an entry as `is` says (`what`, in words).
async fn entry(host: &Host, bot: &str, what: &str, is: impl Fn(&Value) -> bool) {
    common::eventually(what, Duration::from_secs(30), async || {
        host.call("history", json!({"botId": bot})).await["entries"]
            .as_array()
            .expect("history lists entries")
            .iter()
            .any(&is)
    })
    .await;
}

/// `bot`'s sign-in card that holds its message, with `status`.
fn card(status: &str) -> impl Fn(&Value) -> bool + '_ {
    move |entry| {
        let request = &entry["data"]["connectionRequest"];
        request["status"] == status && request["entryIds"].as_array().is_some_and(|held| !held.is_empty())
    }
}

#[tokio::test]
async fn a_revoked_login_reads_signed_out_until_another_is_saved_in_a_terminal() {
    if common::python_missing() {
        return;
    }
    let (host, home) = host().await;
    sign_in(&home.join(".claude"), "a revoked login");
    std::fs::write(home.join("revoked"), "a revoked login").unwrap();
    assert_eq!(check_again(&host).await, true, "its check can't tell the token was revoked");
    let bot = new_bot(&host).await;
    host.call("send", json!({"botId": bot, "text": "Hello", "clientNonce": "n1"})).await;
    entry(&host, &bot, "the sign-in card", card("pending")).await;
    assert_eq!(check_again(&host).await, false, "the refused login");
    assert_eq!(check_again(&host).await, false, "however often it is checked");

    sign_in(&home.join(".claude"), "a login that works");
    assert_eq!(check_again(&host).await, true, "the login saved since");
    entry(&host, &bot, "the completed card", card("ready")).await;
    entry(&host, &bot, "the held message's answer", |e| e["data"]["text"] == "claude answered").await;
}

#[tokio::test]
async fn a_first_sign_in_in_a_terminal_counts_after_a_refused_message() {
    if common::python_missing() {
        return;
    }
    let (host, home) = host().await;
    let bot = new_bot(&host).await;
    host.call("send", json!({"botId": bot, "text": "Hello", "clientNonce": "n1"})).await;
    entry(&host, &bot, "the sign-in card", card("pending")).await;

    sign_in(&home.join(".claude"), "a login that works");
    assert_eq!(check_again(&host).await, true);
    entry(&host, &bot, "the completed card", card("ready")).await;
}

#[tokio::test]
async fn a_sign_in_in_a_terminal_counts_in_the_config_folder_saved_for_the_agent() {
    if common::python_missing() {
        return;
    }
    let (host, home) = host().await;
    let folder = home.join("work");
    std::fs::create_dir_all(&folder).expect("create the config folder");
    sign_in(&folder, "a revoked login");
    std::fs::write(home.join("revoked"), "a revoked login").expect("revoke the login");
    let vars = json!({"backend": "claude", "vars": {"CLAUDE_CONFIG_DIR": folder}});
    assert_eq!(host.call("setAgentEnv", vars).await["signedIn"], true, "its check can't tell the token was revoked");
    let bot = new_bot(&host).await;
    host.call("send", json!({"botId": bot, "text": "Hello", "clientNonce": "n1"})).await;
    entry(&host, &bot, "the sign-in card", card("pending")).await;
    // Every agent's check, which reads the same login: the computer's own `~/.claude` has none.
    host.call("refreshBackends", json!({})).await;
    assert_eq!(check_again(&host).await, false, "the refused login");

    sign_in(&folder, "a login that works");
    assert_eq!(check_again(&host).await, true, "the login saved since");
    entry(&host, &bot, "the completed card", card("ready")).await;
}

/// A host whose bot has a turn waiting on a revoked login in the config folder saved for Claude Code, restarted. Also the
/// bot and the folder.
async fn restarted_with_a_turn_waiting() -> (Host, String, PathBuf) {
    let (mut host, home) = host().await;
    let folder = home.join("work");
    std::fs::create_dir_all(&folder).expect("create the config folder");
    sign_in(&folder, "a revoked login");
    std::fs::write(home.join("revoked"), "a revoked login").expect("revoke the login");
    host.call("setAgentEnv", json!({"backend": "claude", "vars": {"CLAUDE_CONFIG_DIR": folder}})).await;
    let bot = json!({"name": "Relay", "backend": "custom", "command": common::fixture_command("relay_agent.py", "primary"),
        "connectors": [], "notify": false, "fallbacks": [{"backend": "claude"}]});
    let bot = host.call("createBot", bot).await["bot"]["id"].as_str().expect("createBot returns an id").to_owned();
    std::fs::write(host.workspace(&bot).join("primary.limit"), "").expect("use up the primary");
    host.call("send", json!({"botId": bot, "text": "Hello", "clientNonce": "n1"})).await;
    entry(&host, &bot, "the waiting notice", |e| e["data"]["resend"]["state"] == "pending").await;
    assert_eq!(check_again(&host).await, false, "the refused login");
    host.restart(|_| ()).await;
    (host, bot, folder)
}

/// A restarted host notes the refusal again before its vault is open, so before it knows the config folder: reading that
/// folder later is no new login.
#[tokio::test]
async fn a_restart_is_no_new_login_in_the_config_folder_saved_for_the_agent() {
    if common::python_missing() {
        return;
    }
    let (host, bot, folder) = restarted_with_a_turn_waiting().await;
    assert_eq!(check_again(&host).await, false, "the same login after a restart");
    entry(&host, &bot, "the turn still waiting", |e| e["data"]["resend"]["state"] == "pending").await;

    sign_in(&folder, "a login that works");
    assert_eq!(check_again(&host).await, true, "the login saved since");
    entry(&host, &bot, "the waiting turn's answer", |e| e["data"]["text"] == "claude answered").await;
}

#[tokio::test]
async fn a_sign_in_before_the_first_check_after_a_restart_counts_in_the_saved_config_folder() {
    if common::python_missing() {
        return;
    }
    let (host, bot, folder) = restarted_with_a_turn_waiting().await;
    sign_in(&folder, "a login that works");
    assert_eq!(check_again(&host).await, true, "the login saved since it was refused");
    entry(&host, &bot, "the waiting turn's answer", |e| e["data"]["text"] == "claude answered").await;
}
