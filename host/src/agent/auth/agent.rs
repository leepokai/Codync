//! Starting an agent for a check, and letting it sign itself in.

use super::{check, launch_env, probe_dir, used};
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

/// The agent runs on a registry build that isn't on this computer yet: a bot's first start on it installs it, a check
/// the user didn't ask for doesn't.
#[derive(Debug)]
pub(super) struct NotDownloaded(String);

impl std::fmt::Display for NotDownloaded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} isn't installed yet. Codync downloads it the first time a bot starts on it.", self.0)
    }
}

impl std::error::Error for NotDownloaded {}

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

/// `candidates` whose start downloads nothing first.
pub(crate) async fn on_computer(candidates: Vec<Candidate>) -> Vec<Candidate> {
    let mut here = Vec::with_capacity(candidates.len());
    for candidate in candidates {
        if candidate.on_computer().await {
            here.push(candidate);
        }
    }
    here
}

/// A past launch doesn't guarantee the current build is still on disk.
pub(super) async fn start_downloaded(store: &Store, backend: &str, login_profile: Option<&str>) -> Result<Started> {
    let launch = backends::launch_candidates_async(backend).await?;
    start_local(store, backend, login_profile, launch).await
}

/// Model lists may refresh a registry build that a bot uses when there's no CLI.
pub(super) async fn start_for_models(store: &Store, backend: &str, login_profile: Option<&str>) -> Result<Started> {
    let launch = backends::launch_candidates_async(backend).await?;
    if used::only_builds(&launch.candidates) && used::by_a_bot(store, backend) {
        return start_launch(store, backend, login_profile, &[], launch).await;
    }
    start_local(store, backend, login_profile, launch).await
}

async fn start_local(
    store: &Store,
    backend: &str,
    login_profile: Option<&str>,
    mut launch: backends::Launch,
) -> Result<Started> {
    launch.candidates = on_computer(launch.candidates).await;
    if launch.candidates.is_empty() {
        return Err(NotDownloaded(crate::agent::fallback::name(backend)).into());
    }
    start_launch(store, backend, login_profile, &[], launch).await
}

/// [`start`] on `login_profile` (none: the computer's own login), with `extra` added to the agent's environment.
pub(crate) async fn start_with(
    store: &Store,
    backend: &str,
    login_profile: Option<&str>,
    extra: &[(&str, &str)],
) -> Result<Started> {
    let launch = backends::launch_candidates_async(backend).await?;
    start_launch(store, backend, login_profile, extra, launch).await
}

async fn start_launch(
    store: &Store,
    backend: &str,
    login_profile: Option<&str>,
    extra: &[(&str, &str)],
    launch: backends::Launch,
) -> Result<Started> {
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
        // Allow a slow handshake on the last candidate after trying alternatives briefly.
        let budget = Duration::from_secs(if i + 1 < count { 20 } else { 180 });
        let server = Server::of(&candidate, false);
        let failed = |e: anyhow::Error, trail: &mut LaunchTrail| {
            trail.failed(server, &e);
            Some(e)
        };
        let prepared = match candidate.resolve(|_| {}).await {
            Ok(cmd) => backends::prepare_launch(backend, server, cmd, env).await,
            Err(e) => Err(e),
        };
        let mut cmd = match prepared {
            Ok(cmd) => cmd,
            Err(e) => {
                last = failed(e, &mut trail);
                continue;
            }
        };
        // The probe folder is Codync's own and empty: an agent's folder trust guards against a folder's own config,
        // and there is none here to load, so Cursor gets its trust flag without a card (`folder_trust::codync_owned`).
        if crate::agent::folder_trust::codync_owned(dir) {
            codync_agent::trust::add_flag(backend, &mut cmd);
        }
        let turn = acp::first_session::turn(backend).await;
        let (acp, mut rx) = match Acp::spawn(&cmd.acp(), &dir.to_string_lossy(), env) {
            Ok(v) => v,
            Err(e) => {
                last = failed(e, &mut trail);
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
                if let Err(e) = backends::check_start(backend, server, &acp, &init, env).await {
                    last = failed(e, &mut trail);
                    acp.kill().await;
                    continue;
                }
                std::mem::take(&mut grants).held_by(&acp);
                let report = trail.started(server);
                return Ok(Started { acp, inbox: rx, init, cmd, report });
            }
            Ok(Err(e)) => last = failed(backends::explain_exit(backend, e, &mut rx).await, &mut trail),
            Err(_) => last = failed(anyhow!("the agent didn't start within {}s", budget.as_secs()), &mut trail),
        }
        acp.kill().await;
    }
    Err(last.unwrap_or_else(|| anyhow!("couldn't start the agent")))
}

/// Lets the agent sign itself in (it usually opens a browser on this computer).
pub async fn authenticate(hub: &crate::hub::Hub, backend: &str, method: &str) -> Result<Value> {
    let store = &hub.store;
    // A saved session makes WorkBuddy log out first, and that logout cancels the login.
    let aside = if backend == "workbuddy" {
        tokio::task::spawn_blocking(|| backends::move_saved_session_aside("workbuddy"))
            .await
            .context("couldn't prepare WorkBuddy sign-in")?
    } else {
        None
    };
    let signed_in = run_sign_in(hub, backend, method).await;
    if let Some(aside) = aside {
        let settled = tokio::task::spawn_blocking(|| aside.settle())
            .await
            .context("couldn't tidy up after WorkBuddy's sign-in")?;
        crate::analytics::saved_login_settled(hub, backend, settled);
    }
    signed_in?;
    // The browser flow finished. Ask the account again; a prompt refusal no longer overrides it.
    // Completing `authenticate` is not itself proof: WorkBuddy still answers the next prompt
    // with "Authentication required" when the account isn't usable.
    backends::clear_prompt_refused(backend);
    check(store, backend).await
}

async fn run_sign_in(hub: &crate::hub::Hub, backend: &str, method: &str) -> Result<()> {
    let Started { acp, inbox, report, .. } = start(&hub.store, backend).await?;
    crate::analytics::agent_server_started(hub, backend, report);
    finish_sign_in(acp, inbox, method).await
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

    /// An installed `agy` that can't serve the login falls back to the registry build only when that is here already.
    #[tokio::test]
    async fn a_check_drops_the_fallback_it_would_download() {
        crate::agent::init_runtime();
        let platform = codync_agent::registry::platform().expect("platform");
        let build = json!({
            "id": format!("not-here-{}", uuid::Uuid::new_v4().simple()), "version": "1.0.0",
            "distribution": {"binary": {platform: {"archive": "x", "cmd": "./x"}}},
        });
        let cli = Candidate::Ready(Cmd { program: "/bin/agy".into(), args: String::new() });
        let left = on_computer(vec![cli, Candidate::Build(build)]).await;
        assert!(matches!(&left[..], [Candidate::Ready(_)]));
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
