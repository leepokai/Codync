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
    /// Whether the official `agy` CLI (not the registry `.par` fallback) wrote the login.
    pub(crate) official_agy: bool,
}

/// Starts `backend` and completes `initialize`, trying each way to launch it.
pub(super) async fn start(store: &Store, backend: &str) -> Result<Started> {
    start_with(store, backend, None, &[]).await
}

/// An installed CLI alone when there is one: resolving the registry build can mean a long download.
/// Antigravity keeps the registry `.par` build in reserve so an unready or broken `agy` falls back cleanly.
fn auth_candidates(backend: &str, mut candidates: Vec<Candidate>) -> Vec<Candidate> {
    if backend != "antigravity" && matches!(candidates.first(), Some(Candidate::Ready(_))) {
        candidates.truncate(1);
    }
    candidates
}

/// [`start`] on `login_profile` (none: the computer's own login), with `extra` added to the agent's environment.
pub(crate) async fn start_with(
    store: &Store,
    backend: &str,
    login_profile: Option<&str>,
    extra: &[(&str, &str)],
) -> Result<Started> {
    let candidates = auth_candidates(backend, backends::launch_candidates_async(backend).await?);
    let (mut env, grants) = launch_env(store, backend, login_profile)?;
    env.extend(extra.iter().map(|(name, value)| ((*name).to_owned(), (*value).to_owned())));
    let dir = probe_dir();
    tokio::fs::create_dir_all(&dir).await?;
    start_candidates(backend, candidates, &env, grants, &dir).await
}

async fn start_candidates(
    backend: &str,
    candidates: Vec<Candidate>,
    env: &[(String, String)],
    mut grants: crate::keeper::client::Grants,
    dir: &std::path::Path,
) -> Result<Started> {
    let mut last = None;
    let count = candidates.len();
    for (i, candidate) in candidates.into_iter().enumerate() {
        // A first `npx` run downloads the package: give the last candidate time.
        let budget = Duration::from_secs(if i + 1 < count { 20 } else { 180 });
        let official_agy = backend == "antigravity" && matches!(candidate, Candidate::Ready(_));
        let mut cmd = match candidate.resolve(|_| {}).await {
            Ok(cmd) => cmd,
            Err(e) => {
                last = Some(e);
                continue;
            }
        };
        if official_agy {
            cmd = backends::antigravity::command_for_env(&cmd, env);
        }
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
            Ok(Ok(init)) => {
                if official_agy && !backends::antigravity::ready(&init) {
                    last = Some(anyhow!("Antigravity ACP server is not ready"));
                    acp.kill().await;
                    continue;
                }
                std::mem::take(&mut grants).held_by(&acp);
                return Ok(Started { acp, inbox: rx, init, cmd, official_agy });
            }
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
    let Started { acp, inbox, init, cmd, official_agy } = start_with(store, backend, Some(id), &[]).await?;
    let own = |m: &super::Method| matches!(m.kind, super::MethodKind::Agent);
    let Some(method) = acp::auth::methods(backend, &init, &cmd.program).into_iter().find(own) else {
        acp.kill().await;
        bail!("the agent offers no sign-in of its own");
    };
    finish_sign_in(acp, inbox, &method.id).await?;
    // Remember which server stored the token: `agy` and the legacy `.par` build
    // write different files, and the CLI's presence alone cannot tell them apart.
    if backend == "antigravity" {
        let dir = crate::service::data_dir().join("login-profiles").join("antigravity").join(id);
        let marker = dir.join("antigravity-acp/codync-token-reader.json");
        if let Err(error) = std::fs::create_dir_all(marker.parent().expect("the marker has a folder")) {
            tracing::warn!(error = format!("{error:#}"), "couldn't record which Antigravity server signed in");
        } else if let Err(error) = tokio::fs::write(
            &marker,
            format!("{{\"reader\":\"{}\"}}\n", if official_agy { "agy-cli" } else { "legacy-acp" }),
        )
        .await
        {
            tracing::warn!(error = format!("{error:#}"), "couldn't record which Antigravity server signed in");
        }
    }
    Ok(())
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
    use super::*;

    #[test]
    fn antigravity_auth_keeps_the_registry_fallback() {
        let cmd = |program: &str| Candidate::Ready(Cmd { program: program.into(), args: String::new() });
        let build = || Candidate::Build(json!({"id": "antigravity-acp"}));
        let candidates = auth_candidates("antigravity", vec![cmd("/bin/agy"), build()]);
        assert_eq!(candidates.len(), 2, "an old agy can still fall back to the registry build");
        let candidates = auth_candidates("codex", vec![cmd("/bin/codex"), build()]);
        assert_eq!(candidates.len(), 1, "other backends avoid the registry download");
    }

    #[tokio::test]
    async fn antigravity_auth_start_rewrites_cli_args_and_falls_back_to_build() {
        crate::agent::init_runtime();
        let temp = std::env::temp_dir().join(format!("codync-auth-agy-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&temp).expect("temp dir");

        // Mock `agy` CLI script: echoes argv and answers initialize without required capabilities,
        // so `ready(&init)` fails and forces fallback to Candidate::Build.
        let cli_bin = temp.join("mock-agy");
        std::fs::write(
            &cli_bin,
            concat!(
                "#!/bin/sh\n",
                "echo \"$*\" > \"$MOCK_ARGS_LOG\"\n",
                "read l\n",
                "id=$(echo \"$l\" | sed 's/.*\"id\":\\([0-9]*\\).*/\\1/')\n",
                "printf '{\"jsonrpc\":\"2.0\",\"id\":%s,\"result\":{\"protocolVersion\":1,\"agentInfo\":{\"name\":\"Antigravity ACP Server\",\"version\":\"1.5.25\"},\"agentCapabilities\":{}}}\\n' \"$id\"\n",
            ),
        )
        .expect("write mock cli");

        let platform = codync_agent::registry::platform().expect("platform");
        let agent_id = format!("agy-auth-par-{}", uuid::Uuid::new_v4().simple());
        let install_dir = crate::service::data_dir().join("agents").join(&agent_id).join("1.0.0");
        std::fs::create_dir_all(&install_dir).expect("mkdir");
        let par_bin = install_dir.join("par-server");
        std::fs::write(
            &par_bin,
            concat!(
                "#!/bin/sh\n",
                "read l\n",
                "id=$(echo \"$l\" | sed 's/.*\"id\":\\([0-9]*\\).*/\\1/')\n",
                "printf '{\"jsonrpc\":\"2.0\",\"id\":%s,\"result\":{\"protocolVersion\":1,\"agentInfo\":{\"name\":\"legacy-par\",\"version\":\"0.1.0\"}}}\\n' \"$id\"\n",
            ),
        )
        .expect("write mock par");
        std::fs::write(install_dir.join(".installed"), "").expect("marker");
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&cli_bin, std::fs::Permissions::from_mode(0o755)).expect("chmod cli");
            std::fs::set_permissions(&par_bin, std::fs::Permissions::from_mode(0o755)).expect("chmod par");
        }

        let mut binary_map = serde_json::Map::new();
        binary_map
            .insert(platform.to_owned(), json!({"cmd": "par-server", "archive": "https://example.invalid/a.tgz"}));
        let build_agent = json!({
            "id": agent_id,
            "name": "Antigravity Auth Par",
            "version": "1.0.0",
            "distribution": {"binary": binary_map},
        });
        let args_log = temp.join("cli-args.txt");
        let env = vec![
            ("GEMINI_HOME".to_owned(), "/tmp/agy-auth-slot".to_owned()),
            ("MOCK_ARGS_LOG".to_owned(), args_log.to_string_lossy().into_owned()),
        ];
        let candidates = vec![
            Candidate::Ready(Cmd { program: cli_bin.to_string_lossy().into_owned(), args: "acp".into() }),
            Candidate::Build(build_agent),
        ];

        let started =
            start_candidates("antigravity", candidates, &env, crate::keeper::client::Grants::default(), &temp)
                .await
                .expect("should fall back from unready Ready candidate to Build candidate");

        assert_eq!(started.init["agentInfo"]["name"].as_str(), Some("legacy-par"));
        let logged_args = std::fs::read_to_string(&args_log).expect("args log");
        assert_eq!(logged_args.trim(), "acp --gemini-dir /tmp/agy-auth-slot --app-data-dir antigravity-acp");
        started.acp.kill().await;
        let _ = std::fs::remove_dir_all(&temp);
        let _ = std::fs::remove_dir_all(crate::service::data_dir().join("agents").join(&agent_id));
    }
}
