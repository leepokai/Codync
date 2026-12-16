//! End-to-end checks for Codex sign-in command selection in `agentSetup`:
//! local desktop callers run browser OAuth (`codex login`) for both default and login-profile
//! sign-in, while SSH/headless sessions and explicit `loginMode: "device"` keep `--device-auth`.

use common::host::Host;
use serde_json::json;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Debug, PartialEq, Eq)]
struct Invocation {
    args: String,
    codex_home: String,
}

fn write_codex_stub(dir: &Path) {
    std::fs::create_dir_all(dir).expect("create stub bin directory");
    #[cfg(windows)]
    {
        let script =
            "@echo off\r\n(\r\necho ARGS=%*\r\necho HOME=%CODEX_HOME%\r\necho ---\r\n)>>\"%CODEX_TEST_LOG%\"\r\n";
        std::fs::write(dir.join("codex.cmd"), script).expect("write windows codex stub");
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let path = dir.join("codex");
        let script = "#!/bin/sh\n{\n  printf 'ARGS=%s\\n' \"$*\"\n  printf 'HOME=%s\\n' \"${CODEX_HOME:-}\"\n  printf -- '---\\n'\n} >> \"$CODEX_TEST_LOG\"\n";
        std::fs::write(&path, script).expect("write unix codex stub");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("chmod codex stub");
    }
}

fn parse_invocations(log: &Path) -> Vec<Invocation> {
    let Ok(raw) = std::fs::read_to_string(log) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let (mut args, mut codex_home) = (String::new(), String::new());
    for line in raw.lines() {
        let trimmed = line.trim_end_matches('\r');
        if let Some(rest) = trimmed.strip_prefix("ARGS=") {
            rest.trim().clone_into(&mut args);
        } else if let Some(rest) = trimmed.strip_prefix("HOME=") {
            rest.trim().clone_into(&mut codex_home);
        } else if trimmed == "---" {
            out.push(Invocation { args: std::mem::take(&mut args), codex_home: std::mem::take(&mut codex_home) });
        }
    }
    out
}

async fn wait_for_invocations(log: &Path, count: usize) -> Vec<Invocation> {
    common::eventually(&format!("{count} codex stub invocation(s)"), Duration::from_secs(15), || async {
        parse_invocations(log).len() >= count
    })
    .await;
    parse_invocations(log)
}

fn seed_codex_profile(home: &Path, id: &str) {
    let db = rusqlite::Connection::open(home.join("codync.db")).expect("open test host db");
    let profiles = json!([{
        "id": id,
        "backend": "codex",
        "number": 2,
        "signedIn": false,
        "kind": "account"
    }])
    .to_string();
    db.execute("INSERT OR REPLACE INTO kv (k, v) VALUES ('login-profiles', ?1)", [profiles])
        .expect("seed codex login profile");
}

struct Scratch(PathBuf);

impl Scratch {
    fn new(prefix: &str) -> Self {
        let path = std::env::temp_dir().join(format!("{prefix}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&path).expect("create scratch dir");
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[tokio::test]
async fn local_desktop_codex_sign_in_uses_browser_oauth_for_default_and_login_profile() {
    let scratch = Scratch::new("codync-codex-oauth-local");
    let bin_dir = scratch.0.join("bin");
    let log = scratch.0.join("invocations.log");
    write_codex_stub(&bin_dir);

    let host = Host::start_with(&[
        (common::PATH_FIRST, bin_dir.as_os_str()),
        ("CODEX_TEST_LOG", log.as_os_str()),
        ("DISPLAY", OsStr::new(":0")),
        ("SSH_CONNECTION", OsStr::new("")),
        ("SSH_CLIENT", OsStr::new("")),
        ("SSH_TTY", OsStr::new("")),
        ("CODYNC_HEADLESS", OsStr::new("")),
        ("NO_BROWSER", OsStr::new("")),
    ])
    .await;

    // 1. Default local desktop Codex sign-in runs `codex login` (no `--device-auth`).
    let first = host.call("agentSetup", json!({"backend": "codex", "step": "login"})).await;
    let first_term = first["term"].as_str().expect("first term id").to_owned();
    let calls = wait_for_invocations(&log, 1).await;
    assert_eq!(calls[0].args, "login", "local desktop sign-in should use browser OAuth");
    host.call("termClose", json!({"term": first_term})).await;

    // 2. Codex account login profile sign-in also runs `codex login` with `CODEX_HOME` set to its slot.
    let profile_id = "11111111-2222-3333-4444-555555555555";
    seed_codex_profile(&host.home, profile_id);
    let second =
        host.call("agentSetup", json!({"backend": "codex", "step": "login", "loginProfile": profile_id})).await;
    let second_term = second["term"].as_str().expect("second term id").to_owned();
    let calls = wait_for_invocations(&log, 2).await;
    assert_eq!(calls[1].args, "login", "local Codex login profile should use browser OAuth");
    let expected_slot = host.home.join("login-profiles").join("codex").join(profile_id);
    assert_eq!(
        Path::new(&calls[1].codex_home),
        expected_slot.as_path(),
        "login profile sign-in must target the profile slot"
    );
    host.call("termClose", json!({"term": second_term})).await;

    // 3. Explicit `loginMode: "device"` opts back into `--device-auth` even on a local desktop (e.g. SSH tunnel).
    let third = host.call("agentSetup", json!({"backend": "codex", "step": "login", "loginMode": "device"})).await;
    let third_term = third["term"].as_str().expect("third term id").to_owned();
    let calls = wait_for_invocations(&log, 3).await;
    assert_eq!(calls[2].args, "login --device-auth", "explicit device mode keeps --device-auth");
    host.call("termClose", json!({"term": third_term})).await;

    // 4. Explicit `loginMode: "device"` on a Codex login profile preserves `CODEX_HOME` and `--device-auth`.
    let fourth = host
        .call(
            "agentSetup",
            json!({"backend": "codex", "step": "login", "loginProfile": profile_id, "loginMode": "device"}),
        )
        .await;
    let fourth_term = fourth["term"].as_str().expect("fourth term id").to_owned();
    let calls = wait_for_invocations(&log, 4).await;
    assert_eq!(calls[3].args, "login --device-auth", "explicit device mode keeps --device-auth on login profiles");
    assert_eq!(
        Path::new(&calls[3].codex_home),
        expected_slot.as_path(),
        "device-mode login profile sign-in must still target the profile slot"
    );
    host.call("termClose", json!({"term": fourth_term})).await;
}

#[tokio::test]
async fn ssh_session_codex_sign_in_falls_back_to_device_auth() {
    let scratch = Scratch::new("codync-codex-oauth-ssh");
    let bin_dir = scratch.0.join("bin");
    let log = scratch.0.join("invocations.log");
    write_codex_stub(&bin_dir);

    let host = Host::start_with(&[
        (common::PATH_FIRST, bin_dir.as_os_str()),
        ("CODEX_TEST_LOG", log.as_os_str()),
        ("DISPLAY", OsStr::new(":0")),
        ("SSH_CONNECTION", OsStr::new("192.0.2.1 50000 192.0.2.2 22")),
    ])
    .await;

    let setup = host.call("agentSetup", json!({"backend": "codex", "step": "login"})).await;
    let term = setup["term"].as_str().expect("ssh term id").to_owned();
    let calls = wait_for_invocations(&log, 1).await;
    assert_eq!(calls[0].args, "login --device-auth", "SSH sessions must fall back to --device-auth");
    host.call("termClose", json!({"term": term})).await;
}
