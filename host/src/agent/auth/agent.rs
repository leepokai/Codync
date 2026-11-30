//! Starting an agent for a check, and letting it sign itself in.

use super::{check, launch_env, probe_dir};
use crate::store::Store;
use anyhow::{Context, Result, anyhow, bail};
use codync_agent::acp::{self, Acp, Incoming};
use codync_agent::backends;
use codync_agent::registry::{Candidate, Cmd};
use serde_json::{Value, json};
use std::ffi::OsStr;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;

/// An agent past `initialize`.
pub(crate) struct Started {
    pub(crate) acp: Arc<Acp>,
    /// Must stay open: the reader stops when nobody listens, and the agent then never answers.
    pub(crate) inbox: mpsc::UnboundedReceiver<Incoming>,
    /// Its answer to `initialize`.
    pub(crate) init: Value,
    pub(crate) cmd: Cmd,
}

/// Starts `backend` and completes `initialize`, trying each way to launch it.
pub(super) async fn start(store: &Store, backend: &str) -> Result<Started> {
    start_with(store, backend, None, &[]).await
}

/// [`start`] on `login_profile` (none: the computer's own login), with `extra` added to the agent's environment.
pub(crate) async fn start_with(
    store: &Store,
    backend: &str,
    login_profile: Option<&str>,
    extra: &[(&str, &str)],
) -> Result<Started> {
    let candidates = select_auth_candidates(backend, backends::launch_candidates(backend)?);
    let (mut env, mut grants) = launch_env(store, backend, login_profile)?;
    env.extend(extra.iter().map(|(name, value)| ((*name).to_owned(), (*value).to_owned())));
    let dir = probe_dir();
    tokio::fs::create_dir_all(&dir).await?;
    let started = start_candidates(backend, candidates, &dir, &env).await?;
    std::mem::take(&mut grants).held_by(&started.acp);
    Ok(started)
}

/// Keeps the installed CLI alone for backends where falling back to a registry build
/// risks a slow download or schema migration (e.g. OpenCode 1.x -> 2.x), while allowing
/// `antigravity` to fall back to `antigravity-acp` when an older `agy` binary lacks `acp`.
fn select_auth_candidates(backend: &str, mut candidates: Vec<Candidate>) -> Vec<Candidate> {
    if backends::agent_id(backend) != "antigravity" && matches!(candidates.first(), Some(Candidate::Ready(_))) {
        candidates.truncate(1);
    }
    candidates
}

async fn start_candidates(
    backend: &str,
    candidates: Vec<Candidate>,
    dir: &std::path::Path,
    env: &[(String, String)],
) -> Result<Started> {
    let mut last = None;
    let count = candidates.len();
    for (i, candidate) in candidates.into_iter().enumerate() {
        // A first `npx` run downloads the package: give the last candidate time.
        let budget = Duration::from_secs(if i + 1 < count { 20 } else { 180 });
        let mut cmd = match candidate.resolve(|_| {}).await {
            Ok(cmd) => cmd,
            Err(e) => {
                last = Some(e);
                continue;
            }
        };
        backends::prepare_launch_command(backend, &mut cmd, env);
        let turn = acp::first_session::turn(backend).await;
        let (acp, mut rx) = match Acp::spawn(&cmd.acp(), &dir.to_string_lossy(), env) {
            Ok(v) => v,
            Err(e) => {
                last = Some(e);
                continue;
            }
        };
        acp.until_session(turn);
        let init = acp.request(
            "initialize",
            json!({
                "protocolVersion": 1,
                "clientCapabilities": {
                    "fs": {"readTextFile": false, "writeTextFile": false},
                    "terminal": false,
                    // Ask for terminal sign-in methods (spec field and the older `_meta` flag),
                    // and for plain models with options, as bot sessions do (`bot::start_agent`).
                    "auth": {"terminal": true},
                    "_meta": {"terminal-auth": true, "parameterizedModelPicker": true},
                },
                "clientInfo": {"name": "codync", "title": "Codync", "version": env!("CARGO_PKG_VERSION")},
            }),
        );
        match tokio::time::timeout(budget, init).await {
            Ok(Ok(init)) => return Ok(Started { acp, inbox: rx, init, cmd }),
            Ok(Err(e)) => last = Some(backends::explain_exit(backend, e, &mut rx).await),
            Err(_) => last = Some(anyhow!("the agent didn't start within {}s", budget.as_secs())),
        }
        acp.kill().await;
    }
    Err(last.unwrap_or_else(|| anyhow!("couldn't start the agent")))
}

/// Lets the agent sign itself in (it usually opens a browser on this computer).
pub async fn authenticate(store: &Store, backend: &str, method: &str) -> Result<Value> {
    // A saved session makes WorkBuddy log out first, and that logout cancels the login.
    if backend == "workbuddy" {
        tokio::task::spawn_blocking(|| backends::move_saved_session_aside("workbuddy"))
            .await
            .context("couldn't prepare WorkBuddy sign-in")?;
    }
    let Started { acp, inbox, .. } = start(store, backend).await?;
    finish_sign_in(acp, inbox, method).await?;
    // The browser flow finished. Ask the account again; a prompt refusal no longer overrides it.
    // Completing `authenticate` is not itself proof: WorkBuddy still answers the next prompt
    // with "Authentication required" when the account isn't usable.
    backends::clear_prompt_refused(backend);
    check(store, backend).await
}

/// Signs account login profile `id` in the way its agent does itself: the first sign-in it offers that it runs on its
/// own (a browser on this computer). The caller checks what came of it.
pub(crate) async fn authenticate_account(store: &Store, backend: &str, id: &str) -> Result<()> {
    let Started { acp, inbox, init, cmd } = start_with(store, backend, Some(id), &[]).await?;
    let own = |m: &super::Method| matches!(m.kind, super::MethodKind::Agent);
    let Some(method) = acp::auth::methods(backend, &init, &cmd.program).into_iter().find(own) else {
        acp.kill().await;
        bail!("the agent offers no sign-in of its own");
    };
    finish_sign_in(acp, inbox, &method.id).await
}

/// Waits for the agent to finish sign-in `method`, then stops it.
async fn finish_sign_in(acp: Arc<Acp>, mut inbox: mpsc::UnboundedReceiver<Incoming>, method: &str) -> Result<()> {
    let res = tokio::time::timeout(Duration::from_mins(10), sign_in(&acp, &mut inbox, method)).await;
    acp.kill().await;
    match res {
        Ok(r) => r.map(drop).context("signing in"),
        Err(_) => bail!("Sign-in didn't finish within 10 minutes."),
    }
}

/// The agent's answer to `authenticate`. A headless CLI that only posts its sign-in page (`WorkBuddy`'s) gets it
/// opened here, once; what it asks of us meanwhile is refused.
async fn sign_in(acp: &Acp, inbox: &mut mpsc::UnboundedReceiver<Incoming>, method: &str) -> Result<Value> {
    let request = acp.request("authenticate", json!({"methodId": method}));
    tokio::pin!(request);
    let mut opened = false;
    loop {
        tokio::select! {
            result = &mut request => return result,
            incoming = inbox.recv() => match incoming {
                Some(Incoming::Request(request)) => {
                    request.refuse(acp::METHOD_NOT_FOUND, "not supported during sign-in").await?;
                }
                Some(Incoming::Closed { .. }) | None => bail!("the agent closed during sign-in"),
                Some(notification) => {
                    if !opened && let Some(url) = acp::codebuddy::sign_in_url(&notification) {
                        opened = true;
                        if !crate::service::open(OsStr::new(&url)) {
                            tracing::warn!("couldn't open the sign-in page");
                        }
                    }
                }
            }
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use codync_agent::registry::Cmd;

    #[test]
    fn select_auth_candidates_only_keeps_registry_fallback_for_antigravity() {
        let opencode = select_auth_candidates(
            "opencode",
            vec![
                Candidate::Ready(Cmd { program: "opencode".to_owned(), args: String::new() }),
                Candidate::Ready(Cmd { program: "npx".to_owned(), args: "opencode-ai".to_owned() }),
            ],
        );
        assert_eq!(opencode.len(), 1);
        assert!(matches!(opencode.first(), Some(Candidate::Ready(c)) if c.program == "opencode"));

        let agy = select_auth_candidates(
            "antigravity",
            vec![
                Candidate::Ready(Cmd { program: "agy".to_owned(), args: String::new() }),
                Candidate::Ready(Cmd { program: "antigravity-acp".to_owned(), args: String::new() }),
            ],
        );
        assert_eq!(agy.len(), 2);
    }

    #[tokio::test]
    async fn start_candidates_falls_back_after_local_startup_failure() {
        crate::agent::init_runtime();
        let script = r#"
import json, sys
msg = json.loads(sys.stdin.readline())
print(json.dumps({"jsonrpc": "2.0", "id": msg["id"], "result": {"agentInfo": {"name": "Antigravity ACP Server", "version": "1.5.2"}}}), flush=True)
"#;
        let broken = Candidate::Ready(Cmd {
            program: r#"python3 -c "import sys; sys.stderr.write('unknown command acp\n'); sys.exit(1)""#.to_owned(),
            args: String::new(),
        });
        let fallback = Candidate::Ready(Cmd {
            program: format!("python3 -c {}", codync_agent::shell::quote(script)),
            args: String::new(),
        });
        let dir = std::env::temp_dir();
        let started = start_candidates("antigravity", vec![broken, fallback], &dir, &[]).await.unwrap();
        assert_eq!(started.init["agentInfo"]["name"], "Antigravity ACP Server");
        started.acp.kill().await;
    }
}
