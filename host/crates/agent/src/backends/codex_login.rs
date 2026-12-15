//! How Codex is signed in, as its `app-server` says (`account/read`). `codex login status` knows only the account
//! in `auth.json`: Codex also runs with none on a provider that needs no ChatGPT or key sign-in (a local model, a
//! gateway keyed by its `env_key`), which it calls "Not logged in".

use crate::acp::Acp;
use serde_json::{Value, json};
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

/// How long each way of asking gets.
const TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodexLogin {
    /// A ChatGPT account or a saved API key.
    Account,
    /// Its provider needs no ChatGPT or key sign-in.
    NoneNeeded,
    SignedOut,
}

impl CodexLogin {
    /// `authStatus.kind` on `_auth/status_update`.
    pub fn kind(self) -> &'static str {
        match self {
            Self::Account => "account",
            Self::NoneNeeded => "apiKey",
            Self::SignedOut => "none",
        }
    }

    pub fn signed_in(self) -> bool {
        self != Self::SignedOut
    }

    /// What `account/read` answered.
    fn read(answer: &Value) -> Self {
        if !answer["account"].is_null() {
            Self::Account
        } else if answer["requiresOpenaiAuth"] == false {
            Self::NoneNeeded
        } else {
            Self::SignedOut
        }
    }
}

/// Asks `bin app-server`, run with `env`, then `bin login status` when that can't tell (a Codex without
/// `account/read`). `None`: neither answered.
pub async fn codex_login(bin: &Path, env: &[(String, String)]) -> Option<CodexLogin> {
    match account_read(bin, env).await {
        Ok(answer) => Some(CodexLogin::read(&answer)),
        Err(e) => {
            tracing::info!(error = format!("{e:#}"), "Codex's account/read didn't answer, asking `login status`");
            login_status(bin, env).await
        }
    }
}

async fn account_read(bin: &Path, env: &[(String, String)]) -> anyhow::Result<Value> {
    let command = format!("{} app-server", crate::shell::quote(&bin.to_string_lossy()));
    let (acp, _inbox) = Acp::spawn(&command, &std::env::temp_dir().to_string_lossy(), env)?;
    let read = tokio::time::timeout(TIMEOUT, async {
        let info = json!({"name": "codync", "title": "Codync", "version": env!("CARGO_PKG_VERSION")});
        acp.request("initialize", json!({"clientInfo": info})).await?;
        acp.notify("initialized", json!({})).await?;
        acp.request("account/read", json!({"refreshToken": false})).await
    })
    .await;
    // The adapter asks too (`initialize`).
    acp.kill_nested().await;
    read?
}

async fn login_status(bin: &Path, env: &[(String, String)]) -> Option<CodexLogin> {
    let mut command = tokio::process::Command::new(bin);
    crate::shell::apply_env(command.as_std_mut(), env);
    let status = command
        .args(["login", "status"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .status();
    let ok = tokio::time::timeout(TIMEOUT, status).await.ok()?.ok()?.success();
    Some(if ok { CodexLogin::Account } else { CodexLogin::SignedOut })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The host kills Codync's adapter `EXIT_GRACE` after it closes its stdin, and can't reach what Codex left running.
    #[cfg(unix)]
    #[tokio::test]
    async fn what_a_stopped_codex_left_running_ends_before_the_host_kills_the_adapter() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("codync-codex-left-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (bin, left) = (dir.join("codex"), dir.join("left"));
        // Codex's `git ls-remote` on a server that doesn't answer: it outlives its app-server.
        let script = format!(
            r#"#!/bin/sh
sleep 60 </dev/null >/dev/null 2>&1 &
echo $! > '{}'
while read -r line; do
  id=$(echo "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  [ -n "$id" ] && echo "{{\"id\":$id,\"result\":{{\"account\":null,\"requiresOpenaiAuth\":false}}}}"
done
"#,
            left.display()
        );
        std::fs::write(&bin, script).unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(codex_login(&bin, &[]).await, Some(CodexLogin::NoneNeeded));
        let pid: u32 = std::fs::read_to_string(&left).unwrap().trim().parse().unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        let before_the_kill = crate::acp::EXIT_GRACE.saturating_sub(Duration::from_secs(1));
        let ended = async {
            while crate::process::list_processes().await.unwrap().iter().any(|p| p.pid == pid) {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        };
        tokio::time::timeout(before_the_kill, ended).await.expect("it ended in time");
    }

    #[test]
    fn an_account_or_a_provider_that_needs_none_signs_codex_in() {
        // What codex-cli 0.167.0 answered: a ChatGPT login, `ollama` or a keyed gateway, and nothing.
        let read = |answer: Value| CodexLogin::read(&answer);
        let chatgpt = json!({"account": {"type": "chatgpt"}, "requiresOpenaiAuth": true});
        assert_eq!(read(chatgpt), CodexLogin::Account);
        assert_eq!(read(json!({"account": null, "requiresOpenaiAuth": false})), CodexLogin::NoneNeeded);
        assert_eq!(read(json!({"account": null, "requiresOpenaiAuth": true})), CodexLogin::SignedOut);
    }
}
