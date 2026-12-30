//! Signing in to several logins of `OpenCode` 2 (#1690), whose commands share one background service per computer
//! (docs/upstream-agents/opencode.md), with a stand-in for its CLI (`fixtures/sign_in_opencode.py`) and a home of the
//! test's own.
#![cfg(unix)]

use common::host::Host;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// A host whose `opencode` is the stand-in, and that `OpenCode`'s home.
async fn host() -> (Host, PathBuf) {
    let data = std::env::temp_dir().join(format!("codync-sign-in-{}", uuid::Uuid::new_v4()));
    let (home, bin) = (data.join("home"), data.join("bin"));
    std::fs::create_dir_all(&home).expect("create the test home");
    std::fs::create_dir_all(&bin).expect("create the test folder");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/sign_in_opencode.py");
    std::os::unix::fs::symlink(fixture, bin.join("opencode")).expect("link the stand-in");
    let refused = data.join("refused.txt");
    let env = [
        (common::PATH_FIRST, bin.as_os_str()),
        ("PATH", "/usr/bin:/bin".as_ref()),
        ("HOME", home.as_os_str()),
        ("ZDOTDIR", home.as_os_str()),
        ("XDG_DATA_HOME", "".as_ref()),
        ("XDG_STATE_HOME", "".as_ref()),
        ("CODYNC_AGENT_CHECKS", "on".as_ref()),
        // The stand-in runs no bot, and nothing real is downloaded in its place.
        ("CODYNC_REFUSE_REAL_AGENTS", refused.as_os_str()),
    ];
    (Host::start_in(data.clone(), &env).await, home)
}

async fn add_account(host: &Host) -> String {
    let added = host.call("addLoginProfile", json!({"backend": "opencode", "kind": "account"})).await;
    added["loginProfile"]["id"].as_str().expect("id is a string").to_owned()
}

async fn signed_in(host: &Host, id: &str) -> Value {
    host.call("agentAuth", json!({"loginProfile": id})).await["signedIn"].clone()
}

/// The user's own `OpenCode` is open: its service holds the computer's port.
fn open_own_opencode(home: &Path) -> String {
    let state = home.join(".local/state/opencode").to_string_lossy().into_owned();
    std::fs::write(home.join("port"), &state).expect("write the test file");
    state
}

#[tokio::test]
async fn every_login_signs_in_while_the_users_own_opencode_is_open() {
    if common::python_missing() {
        return;
    }
    let (host, home) = host().await;
    let own = open_own_opencode(&home);
    let logins = [add_account(&host).await, add_account(&host).await, add_account(&host).await];
    for id in &logins {
        assert_eq!(signed_in(&host, id).await, false, "nobody signed in to it yet");
        host.call("agentSetup", json!({"step": "login", "backend": "opencode", "loginProfile": id})).await;
        common::eventually("the login is signed in", Duration::from_secs(20), async || {
            signed_in(&host, id).await == true
        })
        .await;
    }
    for id in &logins {
        assert_eq!(signed_in(&host, id).await, true, "each stays signed in beside the others");
    }
    assert_eq!(std::fs::read_to_string(home.join("port")).unwrap(), own, "the user's own OpenCode keeps its service");
}

#[tokio::test]
async fn checking_a_login_leaves_the_users_own_opencode_free_to_start() {
    if common::python_missing() {
        return;
    }
    let (host, home) = host().await;
    let id = add_account(&host).await;
    assert_eq!(signed_in(&host, &id).await, false, "nobody signed in to it yet");
    assert!(!home.join("port").exists(), "no background service holds the computer's port");
}

/// Twenty accounts signed in to with an `OpenCode` 1, whose `auth list` ends in "20 credentials".
#[tokio::test]
async fn a_login_with_twenty_accounts_is_signed_in() {
    if common::python_missing() {
        return;
    }
    let (host, _) = host().await;
    let id = add_account(&host).await;
    let folder = host.home.join("login-profiles/opencode").join(&id).join("data/opencode");
    std::fs::create_dir_all(&folder).expect("create the login's folder");
    let accounts: serde_json::Map<String, Value> =
        (1..=20).map(|n| (format!("account{n}"), json!({"type": "api", "key": "k"}))).collect();
    std::fs::write(folder.join("auth.json"), Value::Object(accounts).to_string()).expect("write the test file");
    assert_eq!(signed_in(&host, &id).await, true);
}

#[tokio::test]
async fn a_service_left_in_a_logins_folder_ends_with_the_next_start() {
    if common::python_missing() {
        return;
    }
    let (mut host, _) = host().await;
    let id = add_account(&host).await;
    let service = host.home.join("login-profiles/opencode").join(&id).join("state/opencode/service.json");
    host.restart(|_| {
        std::fs::create_dir_all(service.parent().expect("a folder")).expect("create the login's folder");
        std::fs::write(&service, "{}").expect("write the test file");
    })
    .await;
    // OpenCode's service leaves once its registration is gone.
    common::eventually("its registration is gone", Duration::from_secs(20), async || !service.exists()).await;
}
