//! Starting an agent for a check, and letting it sign itself in.

use super::{check, launch_env, probe_dir};
use crate::store::Store;
use anyhow::{Context, Result, anyhow, bail};
use codync_agent::acp::{self, Acp, Incoming};
use codync_agent::backends::{self, LaunchReport, LaunchTrail, Server};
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
    /// Which server it runs, and why not its own CLI, where that matters ([`LaunchTrail`]).
    pub(crate) report: Option<LaunchReport>,
}

/// Starts `backend` and completes `initialize`, trying each way to launch it.
pub(super) async fn start(store: &Store, backend: &str) -> Result<Started> {
    start_with(store, backend, None, &[]).await
}

/// An installed CLI alone when there is one, unless the harness keeps its registry build behind it
/// (`backends::checks_fall_back`): resolving the registry build can mean a long download.
fn auth_candidates(backend: &str, mut candidates: Vec<Candidate>) -> Vec<Candidate> {
    if !backends::checks_fall_back(backend) && matches!(candidates.first(), Some(Candidate::Ready(_))) {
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
    let launch = backends::launch_candidates_async(backend).await?;
    let trail = LaunchTrail::new(backend, launch.cli_skipped);
    let candidates = auth_candidates(backend, launch.candidates);
    let (mut env, grants) = launch_env(store, backend, login_profile)?;
    env.extend(extra.iter().map(|(name, value)| ((*name).to_owned(), (*value).to_owned())));
    let dir = probe_dir();
    tokio::fs::create_dir_all(&dir).await?;
    let started = start_candidates(backend, candidates, trail, &env, grants, &dir).await?;
    if backend == "antigravity" {
        backends::antigravity::note_launch(login_profile, started.report.as_ref());
    }
    Ok(started)
}

/// Starts `backend` with one explicit `cmd` (such as a cached legacy `.par` Antigravity server) on `login_profile`.
pub(crate) async fn start_command_with(
    store: &Store,
    backend: &str,
    login_profile: Option<&str>,
    server: Server,
    cmd: Cmd,
    extra: &[(&str, &str)],
) -> Result<Started> {
    let (mut env, grants) = launch_env(store, backend, login_profile)?;
    env.extend(extra.iter().map(|(name, value)| ((*name).to_owned(), (*value).to_owned())));
    let dir = probe_dir();
    tokio::fs::create_dir_all(&dir).await?;
    let cmd = backends::prepare_launch(backend, server, cmd, &env).await?;
    start_one_candidate(
        backend,
        (server, cmd),
        LaunchTrail::new(backend, None),
        &env,
        grants,
        &dir,
        Duration::from_secs(30),
    )
    .await
}

async fn start_candidates(
    backend: &str,
    candidates: Vec<Candidate>,
    mut trail: LaunchTrail,
    env: &[(String, String)],
    mut grants: crate::keeper::client::Grants,
    dir: &std::path::Path,
) -> Result<Started> {
    let mut last = None;
    let count = candidates.len();
    for (i, candidate) in candidates.into_iter().enumerate() {
        // A first `npx` run downloads the package: give the last candidate time.
        let budget = Duration::from_secs(if i + 1 < count { 20 } else { 180 });
        let server = Server::of(&candidate, false);
        let prepared = match candidate.resolve(|_| {}).await {
            Ok(cmd) => backends::prepare_launch(backend, server, cmd, env).await,
            Err(e) => Err(e),
        };
        let cmd = match prepared {
            Ok(cmd) => cmd,
            Err(e) => {
                trail.failed(server, &e);
                last = Some(e);
                continue;
            }
        };
        let step_grants = crate::keeper::client::Grants::default();
        match start_one_candidate(backend, (server, cmd), trail, env, step_grants, dir, budget).await {
            Ok(started) => {
                std::mem::take(&mut grants).held_by(&started.acp);
                return Ok(started);
            }
            Err(e) => {
                trail = LaunchTrail::new(backend, None);
                trail.failed(server, &e);
                last = Some(e);
            }
        }
    }
    Err(last.unwrap_or_else(|| anyhow!("couldn't start the agent")))
}

async fn start_one_candidate(
    backend: &str,
    (server, cmd): (Server, Cmd),
    trail: LaunchTrail,
    env: &[(String, String)],
    mut grants: crate::keeper::client::Grants,
    dir: &std::path::Path,
    budget: Duration,
) -> Result<Started> {
    let turn = acp::first_session::turn(backend).await;
    let (acp, mut rx) = Acp::spawn(&cmd.acp(), &dir.to_string_lossy(), env)?;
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
            if let Err(e) = backends::check_start(backend, server, &acp, &init, env).await {
                acp.kill().await;
                return Err(e);
            }
            std::mem::take(&mut grants).held_by(&acp);
            Ok(Started { acp, inbox: rx, init, cmd, report: trail.started(server) })
        }
        Ok(Err(e)) => {
            let err = backends::explain_exit(backend, e, &mut rx).await;
            acp.kill().await;
            Err(err)
        }
        Err(_) => {
            acp.kill().await;
            Err(anyhow!("the agent didn't start within {}s", budget.as_secs()))
        }
    }
}

/// Lets the agent sign itself in (it usually opens a browser on this computer).
pub async fn authenticate(hub: &crate::hub::Hub, backend: &str, method: &str) -> Result<Value> {
    let store = &hub.store;
    // A saved session makes WorkBuddy log out first, and that logout cancels the login.
    if backend == "workbuddy" {
        tokio::task::spawn_blocking(|| backends::move_saved_session_aside("workbuddy"))
            .await
            .context("couldn't prepare WorkBuddy sign-in")?;
    }
    let Started { acp, inbox, report, .. } = start(store, backend).await?;
    crate::analytics::agent_server_started(hub, backend, report);
    finish_sign_in(acp, inbox, method).await?;
    // The browser flow finished. Ask the account again; a prompt refusal no longer overrides it.
    // Completing `authenticate` is not itself proof: WorkBuddy still answers the next prompt
    // with "Authentication required" when the account isn't usable.
    backends::clear_prompt_refused(backend);
    check(store, backend).await
}

/// Signs account login profile `id` in the way its agent does itself: the first sign-in it offers that it runs on its
/// own (a browser on this computer). The caller checks what came of it.
pub(crate) async fn authenticate_account(hub: &crate::hub::Hub, backend: &str, id: &str) -> Result<()> {
    let Started { acp, inbox, init, cmd, report } = start_with(&hub.store, backend, Some(id), &[]).await?;
    crate::analytics::agent_server_started(hub, backend, report);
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
    use super::*;
    use codync_agent::backends::antigravity::Fallback;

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
            Candidate::Ready(Cmd { program: cli_bin.to_string_lossy().into_owned(), args: String::new() }),
            Candidate::Build(build_agent),
        ];

        let trail = LaunchTrail::new("antigravity", None);
        let started =
            start_candidates("antigravity", candidates, trail, &env, crate::keeper::client::Grants::default(), &temp)
                .await
                .expect("should fall back from unready Ready candidate to Build candidate");

        assert_eq!(started.init["agentInfo"]["name"].as_str(), Some("legacy-par"));
        let report = LaunchReport { server: Some(Server::Registry), fallback: Some(Fallback::LaunchFailed) };
        assert_eq!(started.report, Some(report), "why agy wasn't used");
        let logged_args = std::fs::read_to_string(&args_log).expect("args log");
        assert_eq!(logged_args.trim(), "acp --gemini-dir /tmp/agy-auth-slot --app-data-dir antigravity-acp");
        started.acp.kill().await;
        let _ = std::fs::remove_dir_all(&temp);
        let _ = std::fs::remove_dir_all(crate::service::data_dir().join("agents").join(&agent_id));
    }
}
