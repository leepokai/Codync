//! The agent process: which commands start it, the ACP handshake, the bot's model, and how its instructions are
//! attached to a session request.

use super::{Conn, ServerWatch};
use crate::store::BotConfig;
use anyhow::Result;
use codync_agent::acp::{self, Acp, Capabilities, Incoming};
use codync_agent::backends::{self, Launch, LaunchTrail, Server};
use codync_agent::registry::{Candidate, Cmd};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

/// ACP's `systemPrompt`: the bot's instructions added to the agent's own.
pub(crate) fn system_prompt(system: &str) -> Value {
    json!({"mode": "append", "content": [{"type": "text", "text": system}]})
}

/// Claude's `_meta`: the bot's instructions appended to Claude Code's own system prompt, and its options. The
/// per-session parts of Claude Code's prompt (working directory, git status) move to the first message, so a
/// bot's chat, groups and routines share one cached system prompt.
/// Claude Code's own idle compaction stays off, whatever the user's settings say: Codync compacts the idle chat
/// itself, through its `/compact` (`agent::idle_compaction`).
/// `compact_at`: the size this session compacts at, where that isn't the bot's own (`compaction::Actor::raised_size`).
pub(super) fn claude_meta(cfg: &BotConfig, sandboxed: bool, system: &str, compact_at: Option<u64>) -> Value {
    let mut options = claude_options(cfg, sandboxed);
    if let Some(tokens) = compact_at {
        acp::claude::set_compact_window(&mut options["settings"], tokens);
    }
    codync_agent::idle_compaction::claude_settings_off(&mut options["settings"]);
    crate::agent::own_servers::claude_options(cfg, &mut options);
    acp::claude::session_meta(system, &options)
}

/// Claude Code's own memory and its auto-dream stay off, so Codync's is the bot's one memory, unless the user kept
/// them on; then Claude Code sets both itself ([design](../../../../docs/design/bot-memory.md#claude-codes-own-memory)).
/// Claude's thinking shows as summaries, which the working steps a chat unfolds show: an SDK session otherwise
/// leaves its text out. Whether Claude thinks stays the user's Claude Code setting. `sandboxed`: its process runs in
/// Codync's OS sandbox.
fn claude_options(cfg: &BotConfig, sandboxed: bool) -> Value {
    // The bot's replies, memory and team management are Codync's own tools, which follow the bot's permission inside
    // Codync: the user's Claude Code auto-mode classifier mustn't refuse them (it blocked a reply naming the user's
    // daughter), and a team change, a workflow's save or run asks on Codync's own card.
    let mut settings = json!({"permissions": {"allow": ["mcp__chat", "mcp__memory", "mcp__manage", "mcp__workflows"]}});
    if !crate::agent::own_memory::kept(cfg) {
        codync_agent::own_memory::claude_settings_off(&mut settings);
    }
    if let Some(tokens) = super::compaction::agent_compact_at(cfg) {
        acp::claude::set_compact_window(&mut settings, tokens);
    }
    // An agent in Codync's sandbox (a plan thread, always; an outside app's thread; a bot's when its user turned it
    // on) runs none of Claude Code's own sandbox (Seatbelt can't run inside Seatbelt); a plan thread keeps the bot's
    // own permission profile.
    if sandboxed {
        codync_agent::footprint::claude_sandbox_off(&mut settings);
    }
    // Bots, threads and groups talk through Codync, never behind its back through Claude Code's own session
    // messaging, unless the user allowed it in Limits (`agent::session_messaging`).
    if !crate::agent::session_messaging::open(cfg) {
        acp::claude::refuse_peer_sessions(&mut settings);
    }
    let mut options = json!({"settings": settings, "extraArgs": {"thinking-display": "summarized"}});
    if crate::agent::project_settings::linked(cfg).is_some() {
        // Claude Code says how each hook ended, so a project's that fails here is counted.
        options["extraArgs"]["include-hook-events"] = Value::Null;
    }
    options
}

/// Codex's `CODEX_CONFIG`: its `/compact` takes no instructions, so the keep-list is its config's `compact_prompt`;
/// and the size the user set, where Codex compacts on its own.
pub(super) fn codex_config(cfg: &BotConfig) -> Value {
    let mut config = json!({"compact_prompt": crate::chat::context::keep_list()});
    if let Some(tokens) = super::compaction::agent_compact_at(cfg) {
        config["model_auto_compact_token_limit"] = tokens.into();
    }
    config
}

/// Ways to start the bot's agent over ACP, best first: its own command, else its backend's.
pub(crate) async fn launch_commands(cfg: &BotConfig) -> Result<Launch> {
    Ok(match cfg.command.as_deref().map(str::trim) {
        Some(c) if !c.is_empty() => vec![Candidate::Ready(Cmd { program: c.to_owned(), args: String::new() })].into(),
        _ => backends::launch_candidates_async(&cfg.backend).await?,
    })
}

/// Resolves `candidate` to the command that starts the bot's agent on the login `env` holds, and the server it runs
/// (the bot's own command, the harness's CLI or the registry build). Fails when that server can't serve the login, and
/// in an e2e sandbox for a CLI that isn't a stand-in (`codync_agent::real_agents`).
pub(crate) async fn resolve_candidate(
    cfg: &BotConfig,
    candidate: Candidate,
    env: &[(String, String)],
    progress: impl Fn(&str),
) -> Result<(Cmd, Server)> {
    let server = Server::of(&candidate, has_own_command(cfg));
    let cmd = candidate.resolve(progress).await?;
    if server == Server::Cli {
        codync_agent::real_agents::check_cli(&cfg.backend, &cmd).await?;
    }
    Ok((backends::prepare_launch(&cfg.backend, server, cmd, env).await?, server))
}

pub(super) fn has_own_command(cfg: &BotConfig) -> bool {
    cfg.command.as_deref().is_some_and(|c| !c.trim().is_empty())
}

/// A switch can ask for permission before a turn can show the card. As for an unanswered session open,
/// stop the stuck agent so it cannot apply a late switch after the host has moved on.
async fn model_request(acp: &Acp, method: &str, params: Value) -> Result<Value> {
    const LIMIT: Duration = Duration::from_secs(30);
    if let Ok(result) = tokio::time::timeout(LIMIT, acp.request(method, params)).await {
        return result;
    }
    acp.kill().await;
    let message = format!("the agent didn't answer {method} within {}s", LIMIT.as_secs());
    Err(acp::Failure::error(acp::FailureKind::Timeout, message))
}

/// Switches a session (`session/new`, `session/load` or `session/resume` answered `res`) to the bot's
/// chosen model, then sets that model's options (effort, fast…). Returns the answer holding
/// the session's config options now: a model can change them.
pub(crate) async fn select_model(acp: &Acp, res: &Value, sid: &str, cfg: &BotConfig) -> Result<Value> {
    let selected = cfg.model.as_deref().filter(|m| !m.is_empty());
    let (model, options) = model_choice(res, selected.unwrap_or("Default"), &cfg.model_options);
    let set = |id: &str, value: &str| {
        model_request(acp, "session/set_config_option", json!({"sessionId": sid, "configId": id, "value": value}))
    };
    let mut current = res.clone();
    if selected.is_some() {
        if let Some(config_id) = acp::models::model_config(res).and_then(|c| c["id"].as_str()) {
            let answer = set(config_id, model).await.map_err(|e| model_error(model, e))?;
            if answer["configOptions"].is_array() {
                current = answer;
            }
        } else {
            model_request(acp, "session/set_model", json!({"sessionId": sid, "modelId": model}))
                .await
                .map_err(|e| model_error(model, e))?;
        }
    }
    let mut effort_skipped = false;
    for (id, value) in options {
        let answer = set(id, value).await.map_err(|e| option_error(model, id, value, e))?;
        effort_skipped |= answer["codyncEffortSkipped"] == true;
        if answer["configOptions"].is_array() {
            current = answer;
        }
    }
    // A later option (for instance speed) replaces the full answer.
    if effort_skipped {
        current["codyncEffortSkipped"] = true.into();
    }
    // The older `modes` field comes only with the session (`codync_agent::modes`).
    if current.get("modes").is_none()
        && let Some(modes) = res.get("modes")
    {
        current["modes"] = modes.clone();
    }
    Ok(current)
}

/// The model to select and the options to set on it: the model id's variant, then the bot's own. How the agent
/// approves tools is the bot's Approvals, never a model option (`opus[mode=acceptEdits]`).
fn model_choice<'a>(
    res: &Value,
    model: &'a str,
    own: &'a BTreeMap<String, String>,
) -> (&'a str, Vec<(&'a str, &'a str)>) {
    let (model, mut options) = split_variant(res, model);
    options.extend(own.iter().map(|(k, v)| (k.as_str(), v.as_str())));
    let mode = res["configOptions"].as_array().into_iter().flatten().find(|o| o["category"] == "mode");
    options.retain(|(id, _)| mode.is_none_or(|m| m["id"] != *id));
    (model, options)
}

/// The agent didn't take `model`: refused (an error answer), `NoModel`; any other failure (it timed out or quit, as an
/// adapter says of the agent behind it with [`acp::NO_ANSWER`]) stays what it was, so a session that never answered
/// isn't read as a model the agent dropped (`model_refused`).
fn model_error(model: &str, e: anyhow::Error) -> anyhow::Error {
    tracing::warn!(model, error = format!("{e:#}"), "couldn't set model");
    let message = format!("Couldn't select model {model}");
    let Some(answer) = e.chain().find_map(|cause| cause.downcast_ref::<acp::RpcError>()) else {
        return e.context(message);
    };
    let unanswered = answer.kind.as_deref() == Some(acp::NO_ANSWER);
    let kind = if unanswered { acp::FailureKind::Timeout } else { acp::FailureKind::NoModel };
    acp::Failure::error(kind, format!("{message}: {e:#}"))
}

/// The agent refused option `id`=`value` of `model` (an effort level that model doesn't have).
fn option_error(model: &str, id: &str, value: &str, e: anyhow::Error) -> anyhow::Error {
    tracing::warn!(model, option = id, error = format!("{e:#}"), "couldn't set a model option");
    let message = format!("Couldn't select model {model} with {id}={value}");
    if e.downcast_ref::<acp::RpcError>().is_some_and(|rpc| rpc.kind.as_deref() == Some(acp::NO_ANSWER)) {
        return acp::Failure::error(acp::FailureKind::Timeout, format!("{message}: {e:#}"));
    }
    // Keep transport failures and typed provider errors (sign-in, quota, overload) intact.
    if e.downcast_ref::<acp::RpcError>().is_none() || crate::agent::fallback::reason::of(&e).is_some() {
        return e.context(message);
    }
    super::StartFailure::error(super::StartKind::OptionRefused, format!("{message}: {e:#}"))
}

/// A Cursor model variant ([`cursor_variant`](acp::models::cursor_variant)): when the agent lists plain
/// models instead, the bracket becomes options of the plain model.
fn split_variant<'a>(res: &Value, model: &'a str) -> (&'a str, Vec<(&'a str, &'a str)>) {
    let listed = |id: &str| acp::models::model_ids(res).iter().any(|m| m == id);
    if let Some((name, params)) = acp::models::cursor_variant(model)
        && !listed(model)
        && listed(name)
    {
        return (name, params);
    }
    (model, Vec::new())
}

/// Starts the first of `candidates` (best first) that `start` gets running; `start` gets each with its environment
/// and whether another is left after it. An OpenCode older than 2 never ends a turn its model refused
/// ([OpenCode](../../../../docs/upstream-agents/opencode.md)): it runs only when nothing after it starts, and the
/// registry build standing in for it keeps a database of its own, since on the user's its first start would migrate
/// their 1.x sessions one way; logins added to `auth.json` since that database was made are imported into it again
/// ([`opencode_logins`](super::opencode_logins)).
pub(crate) async fn start_first<F: Future<Output = Result<Conn>>>(
    hub: &crate::hub::Hub,
    cfg: &BotConfig,
    launch: impl Into<Launch>,
    env: &[(String, String)],
    mut start: impl FnMut(Candidate, Vec<(String, String)>, bool) -> F,
) -> Result<Conn> {
    let Launch { candidates, cli_skipped } = launch.into();
    let mut env = env.to_vec();
    let (mut last_err, mut superseded, mut importing) = (None, None::<Conn>, None);
    let mut trail = LaunchTrail::new(&cfg.backend, cli_skipped);
    let count = candidates.len();
    for (i, candidate) in candidates.into_iter().enumerate() {
        let fallback_left = i + 1 < count;
        let server = Server::of(&candidate, has_own_command(cfg));
        let started = start(candidate, env.clone(), fallback_left).await;
        drop(importing.take());
        match started {
            Ok(conn) if conn.superseded() && fallback_left => {
                // A login profile keeps that database with its login: the shared one would sign every one of them in
                // as whoever signed in last (OpenCode 2 keeps its logins there).
                let own = env.iter().any(|(name, _)| name == crate::agent::login_profiles::PROFILE_VAR);
                let slot = env.iter().find(|(name, _)| own && name == "XDG_DATA_HOME").map(|(_, folder)| folder);
                let dir = slot.map_or_else(crate::service::data_dir, std::path::PathBuf::from).join("opencode");
                let dir = if slot.is_some() { dir.join("registry") } else { dir };
                if let Err(e) = tokio::fs::create_dir_all(&dir).await {
                    tracing::warn!(
                        error = format!("{e:#}"),
                        "OpenCode 1.x: no folder for the registry build's database"
                    );
                    return Ok(conn);
                }
                tracing::info!("OpenCode 1.x: starting the registry build");
                trail = LaunchTrail::new(&cfg.backend, Some(backends::antigravity::Fallback::TooOld));
                let db = dir.join("opencode.db");
                importing = Some(super::opencode_logins::import_new(hub, &db, &env).await);
                env.push(("OPENCODE_DB".into(), db.to_string_lossy().into_owned()));
                superseded = Some(conn);
            }
            Ok(conn) => {
                if let Some(old) = superseded {
                    old.acp.kill().await;
                }
                if server == Server::Registry {
                    crate::agent::auth::note_used(&hub.store, &cfg.backend);
                }
                let report = trail.started(server);
                if cfg.backend == "antigravity" {
                    backends::antigravity::note_launch(cfg.login_profile.as_deref(), report.as_ref());
                }
                crate::analytics::agent_server_started(hub, &cfg.backend, report);
                return Ok(conn);
            }
            Err(e) => {
                trail.failed(server, &e);
                last_err = Some(e);
            }
        }
    }
    if let Some(conn) = superseded {
        let error = last_err.map(|e| format!("{e:#}")).unwrap_or_default();
        tracing::warn!(error, "OpenCode 1.x: the registry build didn't start, so the installed one runs");
        crate::analytics::agent_server_started(hub, &cfg.backend, trail.started(Server::Cli));
        return Ok(conn);
    }
    crate::analytics::agent_server_started(hub, &cfg.backend, trail.gave_up());
    Err(last_err.unwrap_or_else(|| super::StartFailure::error(super::StartKind::NoneStarted, "agent failed to start")))
}

/// Whether an agent is asked to report the work it runs apart from its turn ([`Event::Task`](codync_agent::events::Event::Task)).
/// A thread's is: its task waits on that work, and the user follows it there. A bot's own chat asks for the turns its
/// agent begins by itself (after such work, or a message from another of the user's sessions), to show them, and hears
/// of the work itself with them where the adapter tells it apart from those turns (Codync's own for Claude Code, and for
/// Codex on Windows), so that the host never stops an agent under it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Background {
    Reported,
    OwnTurns,
    Unreported,
}

/// Spawns `backend`'s ACP agent on `server` and completes the `initialize` handshake. An agent that quits during it
/// fails with what it printed on the way out (`backends::exit_reason`), one whose answer `server` can't use fails too
/// (`backends::check_start`).
pub(crate) async fn start_agent(
    backend: &str,
    server: Server,
    command: &str,
    cwd: &str,
    env: &[(String, String)],
    budget: Duration,
    background: Background,
) -> Result<Conn> {
    crate::agent::shim::cleared().await;
    if !cwd.is_empty() && !tokio::fs::metadata(cwd).await.is_ok_and(|meta| meta.is_dir()) {
        return Err(super::StartFailure::error(
            super::StartKind::MissingFolder,
            format!("folder {cwd} does not exist"),
        ));
    }
    let turn = acp::first_session::turn(backend).await;
    let (acp, mut rx) = match crate::agent::shim::shim() {
        Some(shim) => Acp::spawn_shimmed(command, cwd, env, shim).await?,
        None => Acp::spawn(command, cwd, env)?,
    };
    acp.until_session(turn);
    let mut meta = serde_json::Map::from_iter([("parameterizedModelPicker".to_owned(), true.into())]);
    // Codync's adapters read the first, Copilot the second; every other agent passes over a `_meta` key it doesn't know.
    let asks = match background {
        Background::Reported => acp::claude::background_tasks_meta(),
        Background::OwnTurns => acp::claude::own_turns_meta(),
        Background::Unreported => Value::Null,
    };
    for asks in [asks, acp::copilot::events_meta()] {
        if let Value::Object(asks) = asks {
            meta.extend(asks);
        }
    }
    let init = tokio::time::timeout(
        budget,
        acp.request(
            "initialize",
            json!({
                "protocolVersion": 1,
                // `session.compaction`: tell us when the agent summarizes its context.
                // `elicitation`: the agent's own questions come as forms the user answers on a card.
                // `parameterizedModelPicker`: Cursor lists plain models with their options
                // (effort, fast…) instead of one fixed variant each; model discovery asks the same.
                "clientCapabilities": {
                    "fs": {"readTextFile": false, "writeTextFile": false},
                    "terminal": false,
                    "session": {"compaction": {}},
                    "elicitation": crate::agent::elicitation::capability(),
                    "_meta": meta,
                },
                "clientInfo": {"name": "codync", "title": "Codync", "version": env!("CARGO_PKG_VERSION")},
            }),
        ),
    )
    .await;
    let init = match init {
        Ok(Ok(v)) => v,
        Ok(Err(e)) => {
            let e = backends::explain_exit(backend, e, &mut rx).await;
            acp.kill().await;
            return Err(e);
        }
        Err(_) => {
            acp.kill().await;
            let message = format!("the agent didn't answer the ACP handshake within {}s", budget.as_secs());
            return Err(acp::Failure::error(acp::FailureKind::Timeout, message));
        }
    };
    if let Err(e) = backends::check_start(backend, server, &acp, &init, env).await {
        acp.kill().await;
        return Err(e);
    }
    Ok(Conn::new(acp, rx, init, command))
}

impl Conn {
    /// The agent `acp` runs as `command`, which answered `initialize` with `init`. `turbo` records the actual
    /// launch flag, so a later mode or ceiling change knows this process must be retired.
    pub(crate) fn new(acp: Arc<Acp>, rx: mpsc::UnboundedReceiver<Incoming>, init: Value, command: &str) -> Self {
        let sessions = Capabilities::from_initialize(&init);
        Self {
            acp,
            rx,
            init,
            command: command.to_owned(),
            turbo: command.split_whitespace().any(|part| part == codync_agent::turbo::SKIP_PERMISSIONS),
            trusted: codync_agent::trust::in_command(command),
            servers: if sessions.drops_servers() { ServerWatch::Unseen } else { ServerWatch::Off },
            sessions,
            loaded: HashMap::new(),
            spent: false,
            idle_held: false,
            stopped_last: false,
            started: Instant::now(),
            opening: false,
            fast_options: HashMap::new(),
            current_model: HashMap::new(),
            modes: HashMap::new(),
            mode_set: HashSet::new(),
            reports_compaction: false,
            own_compaction: None,
            sources: codync_agent::native::codex::citations::Sources::default(),
            usage: HashMap::new(),
            renamed: HashMap::new(),
            on_profile: None,
            codex_home: None,
            locks: None,
            proxy: None,
            under: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_model_switch_waiting_for_permission_before_the_turn_cannot_block_the_bot() {
        use crate::agent::bot::select_or_default;
        use codync_agent::acp::{Failure, FailureKind};
        use tokio::time::{pause, resume, timeout};

        crate::agent::init_runtime();
        let root = env!("CARGO_MANIFEST_DIR");
        let fixture = std::path::Path::new(root).join("tests/fixtures/model_permission_agent.py");
        let mut cfg = crate::chat::calls::context::tests::bot("switch", "Switch", root);
        cfg.model = Some("wanted".into());
        let listed =
            json!({"configOptions": [{"id":"model","category":"model","type":"select","options":[{"value":"old"}]}]});
        for (session, method) in [(json!({}), "session/set_model"), (listed, "session/set_config_option")] {
            let (acp, mut inbox) = Acp::spawn(&codync_agent::shell::python(&fixture), root, &[]).unwrap();
            let select = select_or_default(&acp, &session, "s1", &cfg, true);
            tokio::pin!(select);
            let asked = tokio::select! {
                result = &mut select => panic!("selection ended before the question: {result:?}"),
                request = inbox.recv() => request,
            };
            let Some(Incoming::Request(question)) = asked else { panic!("expected a permission request") };
            assert_eq!(question.id(), method);
            assert!(question.permission().is_some());
            // No turn can show this card until selection finishes.
            pause();
            let result = timeout(Duration::from_secs(60), select).await;
            resume();
            acp.kill().await;
            let error = result.expect("model selection still blocked").expect_err("must not switch to the default");
            assert_eq!(error.downcast_ref::<Failure>().unwrap().kind, FailureKind::Timeout);
        }
    }

    /// Only the agent's own refusal is a model it won't take: a request that timed out or whose agent quit keeps its
    /// kind, so the model isn't read as one the agent dropped.
    #[test]
    fn only_a_refusal_is_a_refused_model() {
        let refused = anyhow::Error::new(acp::RpcError { code: -32602, message: "invalid model".into(), kind: None });
        let kind = |e: &anyhow::Error| e.downcast_ref::<acp::Failure>().map(|f| f.kind);
        assert_eq!(kind(&model_error("gpt-old", refused)), Some(acp::FailureKind::NoModel));
        let hung = model_error("gpt-old", acp::Failure::error(acp::FailureKind::Timeout, "no answer"));
        assert_eq!(kind(&hung), Some(acp::FailureKind::Timeout));
        assert_eq!(format!("{hung:#}"), "Couldn't select model gpt-old: no answer");
        let quiet = acp::RpcError {
            code: acp::INTERNAL_ERROR,
            message: "Claude Code didn't answer set_model within 30s".into(),
            kind: Some(acp::NO_ANSWER.into()),
        };
        let behind_adapter = model_error("fable", quiet.into());
        assert_eq!(kind(&behind_adapter), Some(acp::FailureKind::Timeout), "the agent behind its adapter hung");
    }

    #[tokio::test]
    async fn an_outdated_agent_that_quits_at_start_is_told_to_update() {
        crate::agent::init_runtime();
        let python = if cfg!(windows) { "python" } else { "python3" };
        let command = format!(
            r#"{python} -c "import sys; sys.stderr.write('Error: profile acp does not exist\n'); sys.exit(1)""#
        );
        let Err(e) = start_agent(
            "dsh",
            Server::Custom,
            &command,
            env!("CARGO_MANIFEST_DIR"),
            &[],
            Duration::from_secs(10),
            Background::Unreported,
        )
        .await
        else {
            panic!("the agent quit, so it can't start");
        };
        assert!(format!("{e:#}").contains("too old to run in Codync"), "{e:#}");
    }

    /// Starts each candidate as an agent answering `initialize` as the OpenCode version its command names ("broken"
    /// doesn't start). Returns whether the agent that runs is superseded, and whether each start got its own database.
    #[cfg(unix)]
    async fn first_of(versions: &[&str], env: &[(String, String)]) -> (bool, Vec<bool>) {
        const AGENT: &str = r#"read l; id=$(echo "$l" | sed 's/.*"id":\([0-9]*\).*/\1/'); printf '{"jsonrpc":"2.0","id":%s,"result":{"agentInfo":{"name":"OpenCode","version":"%s"}}}\n' "$id" "$0""#;
        let candidates: Vec<_> =
            versions.iter().map(|v| Candidate::Ready(Cmd { program: (*v).to_owned(), args: String::new() })).collect();
        let hub = crate::chat::calls::context::tests::hub();
        let mut own_db = Vec::new();
        let conn = start_first(&hub, &bot("opencode", None), candidates, env, |candidate, env, _| {
            own_db.push(env.iter().any(|(k, _)| k == "OPENCODE_DB"));
            async move {
                let Candidate::Ready(Cmd { program: version, .. }) = candidate else { unreachable!() };
                anyhow::ensure!(version != "broken", "didn't start");
                let command = format!("sh -c '{}' {version}", AGENT.replace('\'', "'\\''"));
                let (budget, background) = (Duration::from_secs(10), Background::Unreported);
                start_agent("opencode", Server::Cli, &command, "/tmp", &env, budget, background).await
            }
        })
        .await
        .unwrap();
        (conn.superseded(), own_db)
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn an_opencode_before_2_runs_only_when_nothing_after_it_starts() {
        assert_eq!(
            first_of(&["1.19.5", "2.2.6"], &[]).await,
            (false, vec![false, true]),
            "the registry build, on its own database"
        );
        assert!(first_of(&["1.19.5", "broken"], &[]).await.0, "the registry build didn't start");
        assert!(first_of(&["1.19.5"], &[]).await.0, "a custom command, or no registry build");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_login_profiles_registry_build_imports_the_logins_added_since() {
        let slot = std::env::temp_dir().join(format!("codync-start-first-{}", uuid::Uuid::new_v4()));
        let data = slot.join("opencode");
        std::fs::create_dir_all(data.join("registry")).unwrap();
        std::fs::write(
            data.join("auth.json"),
            r#"{"a": {"type": "api", "key": "1"}, "b": {"type": "api", "key": "2"}}"#,
        )
        .unwrap();
        let db = rusqlite::Connection::open(data.join("registry/opencode.db")).unwrap();
        db.execute_batch(
            "CREATE TABLE migration (id TEXT PRIMARY KEY, time_completed INTEGER NOT NULL);
             CREATE TABLE credential (id TEXT PRIMARY KEY, integration_id TEXT);
             INSERT INTO credential VALUES ('a', 'a');",
        )
        .unwrap();
        db.execute("INSERT INTO migration VALUES (?1, 1)", [codync_agent::opencode::IMPORT]).unwrap();
        let env = [
            (crate::agent::login_profiles::PROFILE_VAR.to_owned(), "p".to_owned()),
            ("XDG_DATA_HOME".to_owned(), slot.to_string_lossy().into_owned()),
        ];

        assert_eq!(first_of(&["1.19.5", "2.2.6"], &env).await, (false, vec![false, true]));
        let left: i64 = db.query_row("SELECT COUNT(*) FROM migration", [], |row| row.get(0)).unwrap();
        assert_eq!(left, 0, "the registry build imports `b` on its start");
        let _ = std::fs::remove_dir_all(&slot);
    }

    #[cfg(unix)]
    fn bot(backend: &str, command: Option<&str>) -> BotConfig {
        serde_json::from_value(json!({
            "id": "5f0c7a52-0000-4000-8000-000000000002", "name": "Bot", "backend": backend, "cwd": "/tmp",
            "command": command,
        }))
        .expect("valid bot")
    }

    /// An executable `sh` script that answers `initialize` with `result`; it logs its arguments to `MOCK_ARGS_LOG`.
    #[cfg(unix)]
    fn mock_agent(path: &std::path::Path, result: &Value) {
        use std::os::unix::fs::PermissionsExt as _;
        let script = format!(
            "#!/bin/sh\n[ -n \"$MOCK_ARGS_LOG\" ] && echo \"$*\" > \"$MOCK_ARGS_LOG\"\nread l\nid=$(echo \"$l\" | sed 's/.*\"id\":\\([0-9]*\\).*/\\1/')\nprintf '{{\"jsonrpc\":\"2.0\",\"id\":%s,\"result\":%s}}\\n' \"$id\" '{result}'\n"
        );
        std::fs::write(path, script).expect("write mock");
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).expect("chmod mock");
    }

    /// A registry build installed under the data folder, so resolving it needs no download.
    #[cfg(unix)]
    fn installed_build(answer: &Value) -> (Value, std::path::PathBuf) {
        let agent_id = format!("agy-test-par-{}", uuid::Uuid::new_v4().simple());
        let root = crate::service::data_dir().join("agents").join(&agent_id);
        let install_dir = root.join("1.0.0");
        std::fs::create_dir_all(&install_dir).expect("mkdir");
        mock_agent(&install_dir.join("par-server"), answer);
        std::fs::write(install_dir.join(".installed"), "").expect("marker");
        let platform = codync_agent::registry::platform().expect("platform");
        let mut binary = serde_json::Map::new();
        binary.insert(platform.to_owned(), json!({"cmd": "par-server", "archive": "https://example.invalid/a.tgz"}));
        let build = json!({"id": agent_id, "name": "Antigravity Test Par", "version": "1.0.0",
            "distribution": {"binary": binary}});
        (build, root)
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn antigravity_resolve_and_fallback_keep_custom_and_build_candidates_intact() {
        crate::agent::init_runtime();
        let env = vec![
            ("GEMINI_HOME".to_owned(), "/tmp/agy-slot".to_owned()),
            ("AGY_CLI_FORCE_FILE_TOKEN_STORAGE".to_owned(), "1".to_owned()),
        ];
        let agy_bot = bot("antigravity", None);
        let (cli_cmd, server) = resolve_candidate(
            &agy_bot,
            Candidate::Ready(Cmd { program: "/bin/agy".into(), args: String::new() }),
            &env,
            |_| {},
        )
        .await
        .expect("resolve cli");
        assert_eq!(server, Server::Cli);
        assert_eq!(cli_cmd.program, "/bin/agy acp --gemini-dir /tmp/agy-slot --app-data-dir antigravity-acp");
        assert_eq!(cli_cmd.args, "");

        // Real resolver chain: `launch_candidates` gives the bare `agy`, `resolve_candidate` adds the ACP flags once.
        {
            use std::os::unix::fs::PermissionsExt as _;
            let dir = std::env::temp_dir().join(format!("codync-launch-agy-{}", uuid::Uuid::new_v4().simple()));
            std::fs::create_dir_all(&dir).expect("temp dir");
            let agy = dir.join("agy");
            std::fs::write(&agy, "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo \"1.5.25\"; fi\n")
                .expect("write mock agy");
            std::fs::set_permissions(&agy, std::fs::Permissions::from_mode(0o755)).expect("chmod mock agy");
            let candidates = {
                let _path = backends::TestSearchPath::set(dir.clone());
                backends::launch_candidates("antigravity").expect("launch candidates")
            };
            let first = candidates.into_iter().next().expect("Ready candidate");
            assert!(matches!(first, Candidate::Ready(_)));
            let (resolved, server) = resolve_candidate(&agy_bot, first, &env, |_| {}).await.expect("resolve");
            assert_eq!(server, Server::Cli);
            assert_eq!(
                resolved.acp(),
                format!("{} acp --gemini-dir /tmp/agy-slot --app-data-dir antigravity-acp", agy.to_string_lossy())
            );
            assert_eq!(resolved.program.matches(" acp").count(), 1);
            assert_eq!(resolved.program.matches("--app-data-dir antigravity-acp").count(), 1);
            let _ = std::fs::remove_dir_all(&dir);
        }

        let custom = bot("antigravity", Some("/custom/my-agy acp"));
        let own = Candidate::Ready(Cmd { program: "/custom/my-agy acp".into(), args: String::new() });
        let (custom_cmd, server) = resolve_candidate(&custom, own, &env, |_| {}).await.expect("resolve custom");
        assert_eq!(server, Server::Custom);
        assert_eq!(custom_cmd.program, "/custom/my-agy acp");
        assert_eq!(custom_cmd.args, "");

        let par = json!({"protocolVersion": 1, "agentInfo": {"name": "legacy-par", "version": "0.1.0"}});
        let (build_agent, build_root) = installed_build(&par);
        let (build_cmd, server) =
            resolve_candidate(&agy_bot, Candidate::Build(build_agent.clone()), &env, |_| {}).await.expect("build");
        assert_eq!(server, Server::Registry);
        assert!(!build_cmd.acp().contains("--gemini-dir"), "build fallback must not receive agy-only flags");

        // An `agy` that answers without the session operations Codync needs falls back to the registry build.
        let unready = json!({"protocolVersion": 1, "agentInfo": {"name": "Antigravity ACP Server", "version": "1.5.25"},
            "agentCapabilities": {}});
        let dir = std::env::temp_dir().join(format!("codync-unready-agy-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        mock_agent(&dir.join("agy"), &unready);
        let unready_cmd = Cmd { program: dir.join("agy").to_string_lossy().into_owned(), args: String::new() };
        let candidates = vec![Candidate::Ready(unready_cmd), Candidate::Build(build_agent)];
        let hub = crate::chat::calls::context::tests::hub();
        let conn = start_first(&hub, &agy_bot, candidates, &env, |candidate, env, _| {
            let agy_bot = &agy_bot;
            async move {
                let (cmd, server) = resolve_candidate(agy_bot, candidate, &env, |_| {}).await?;
                let (budget, background) = (Duration::from_secs(10), Background::Unreported);
                start_agent("antigravity", server, &cmd.acp(), "/tmp", &env, budget, background).await
            }
        })
        .await
        .expect("should fall back to legacy Build candidate");
        assert_eq!(conn.init["agentInfo"]["name"].as_str(), Some("legacy-par"));
        conn.acp.kill().await;
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(build_root);
    }

    /// A login profile signed in through the registry build skips `agy`, which can't read its token, and starts on
    /// the registry build without spawning `agy`.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_profile_signed_in_through_the_registry_build_starts_on_it() {
        crate::agent::init_runtime();
        let root = std::env::temp_dir().join(format!("codync-agy-registry-slot-{}", uuid::Uuid::new_v4().simple()));
        let slot = root.join("slot");
        std::fs::create_dir_all(slot.join("antigravity-acp")).expect("slot");
        std::fs::write(slot.join("antigravity-acp/acp_token.json"), "{}").expect("registry token");
        let ready = json!({"protocolVersion": 1, "agentInfo": {"name": "Antigravity ACP Server", "version": "1.5.25"},
            "agentCapabilities": {"loadSession": true, "sessionCapabilities": {"resume": {}, "list": {}}}});
        mock_agent(&root.join("agy"), &ready);
        let par = json!({"protocolVersion": 1, "agentInfo": {"name": "antigravity-acp", "version": "1.5.2"}});
        let (build_agent, build_root) = installed_build(&par);
        let args_log = root.join("agy-args");
        let env = vec![
            ("GEMINI_HOME".to_owned(), slot.to_string_lossy().into_owned()),
            ("AGY_CLI_FORCE_FILE_TOKEN_STORAGE".to_owned(), "1".to_owned()),
            ("MOCK_ARGS_LOG".to_owned(), args_log.to_string_lossy().into_owned()),
        ];
        let agy = Cmd { program: format!("{} acp", root.join("agy").to_string_lossy()), args: String::new() };
        let agy_bot = bot("antigravity", None);
        let candidates = vec![Candidate::Ready(agy.clone()), Candidate::Build(build_agent.clone())];
        let hub = crate::chat::calls::context::tests::hub();
        let start = |candidates| {
            start_first(&hub, &agy_bot, candidates, &env, |candidate, env, _| {
                let agy_bot = &agy_bot;
                async move {
                    let (cmd, server) = resolve_candidate(agy_bot, candidate, &env, |_| {}).await?;
                    let (budget, background) = (Duration::from_secs(10), Background::Unreported);
                    start_agent("antigravity", server, &cmd.acp(), "/tmp", &env, budget, background).await
                }
            })
        };
        let conn = start(candidates).await.expect("the registry build starts");
        assert_eq!(conn.init["agentInfo"]["name"].as_str(), Some("antigravity-acp"));
        let ran = std::fs::read_to_string(&args_log).unwrap_or_default();
        assert!(!ran.contains("--app-data-dir"), "agy never ran for a login it can't read: {ran}");
        assert!(hub.store.kv_get("agent.used.antigravity").is_some(), "a bot ran on the registry build");
        conn.acp.kill().await;
        // Once signed in through agy, agy serves it.
        std::fs::write(slot.join("antigravity-acp/antigravity-oauth-token"), "tok").expect("agy token");
        let conn = start(vec![Candidate::Ready(agy), Candidate::Build(build_agent)]).await.expect("agy starts");
        assert_eq!(conn.init["agentInfo"]["name"].as_str(), Some("Antigravity ACP Server"));
        conn.acp.kill().await;
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(build_root);
    }

    /// A default login (its `agy` sign-in in the Keychain, nothing on disk to tell) that only the registry build signed
    /// in: `agy` says it isn't signed in, so the registry build serves it; once `agy` is signed in, it does.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_default_login_agy_cant_read_starts_on_the_registry_build() {
        use std::os::unix::fs::PermissionsExt as _;
        crate::agent::init_runtime();
        let root = std::env::temp_dir().join(format!("codync-agy-default-{}", uuid::Uuid::new_v4().simple()));
        let home = root.join("gemini");
        std::fs::create_dir_all(home.join("antigravity-acp")).expect("home");
        std::fs::write(home.join("antigravity-acp/acp_token.json"), "{}").expect("registry token");
        // Answers `initialize` as the official server, then `session/list` signed out unless `$SIGNED_IN` is set.
        let agy = root.join("agy");
        let init = r#"{"protocolVersion":1,"agentInfo":{"name":"Antigravity ACP Server","version":"1.5.25"},"agentCapabilities":{"loadSession":true,"sessionCapabilities":{"resume":{},"list":{}}}}"#;
        let script = format!(
            "#!/bin/sh\nid() {{ echo \"$1\" | sed 's/.*\"id\":\\([0-9]*\\).*/\\1/'; }}\nread l\nprintf '{{\"jsonrpc\":\"2.0\",\"id\":%s,\"result\":%s}}\\n' \"$(id \"$l\")\" '{init}'\nread l\nif [ -n \"$SIGNED_IN\" ]; then printf '{{\"jsonrpc\":\"2.0\",\"id\":%s,\"result\":{{\"sessions\":[]}}}}\\n' \"$(id \"$l\")\"; else printf '{{\"jsonrpc\":\"2.0\",\"id\":%s,\"error\":{{\"code\":-32000,\"message\":\"Authentication required\"}}}}\\n' \"$(id \"$l\")\"; fi\nsleep 30\n"
        );
        std::fs::write(&agy, script).expect("mock agy");
        std::fs::set_permissions(&agy, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        let par = json!({"protocolVersion": 1, "agentInfo": {"name": "antigravity-acp", "version": "1.5.2"}});
        let (build_agent, build_root) = installed_build(&par);
        let agy_bot = bot("antigravity", None);
        let hub = crate::chat::calls::context::tests::hub();
        let agy_cmd = Cmd { program: format!("{} acp", agy.to_string_lossy()), args: String::new() };
        for (signed_in, expected) in [(false, "antigravity-acp"), (true, "Antigravity ACP Server")] {
            let mut env = vec![("GEMINI_HOME".to_owned(), home.to_string_lossy().into_owned())];
            if signed_in {
                env.push(("SIGNED_IN".to_owned(), "1".to_owned()));
            }
            let candidates = vec![Candidate::Ready(agy_cmd.clone()), Candidate::Build(build_agent.clone())];
            let conn = start_first(&hub, &agy_bot, candidates, &env, |candidate, env, _| {
                let agy_bot = &agy_bot;
                async move {
                    let (cmd, server) = resolve_candidate(agy_bot, candidate, &env, |_| {}).await?;
                    let (budget, background) = (Duration::from_secs(10), Background::Unreported);
                    start_agent("antigravity", server, &cmd.acp(), "/tmp", &env, budget, background).await
                }
            })
            .await
            .expect("an agent starts");
            assert_eq!(conn.init["agentInfo"]["name"].as_str(), Some(expected), "signed in to agy: {signed_in}");
            conn.acp.kill().await;
        }
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(build_root);
    }

    #[test]
    fn variant_ids_become_options_only_when_the_agent_lists_plain_models() {
        let plain = json!({"configOptions": [{"id": "model", "category": "model", "type": "select",
            "options": [{"value": "grok-4.7"}]}]});
        let variant = "grok-4.7[context=256k,reasoning_effort=medium,fast=false]";
        assert_eq!(
            split_variant(&plain, variant),
            ("grok-4.7", vec![("context", "256k"), ("reasoning_effort", "medium"), ("fast", "false")])
        );
        assert_eq!(split_variant(&plain, "grok-4.7"), ("grok-4.7", vec![]));
        let variants = json!({"configOptions": [{"id": "model", "category": "model", "type": "select",
            "options": [{"value": variant}]}]});
        assert_eq!(split_variant(&variants, variant), (variant, vec![]));
        assert_eq!(split_variant(&plain, "other[x=1]"), ("other[x=1]", vec![]));
        // Claude's `opus[1m]` is a model id of its own, not a variant.
        assert_eq!(split_variant(&json!({"models": {"availableModels": [{"modelId": "opus"}]}}), "opus[1m]").1, vec![]);
        // Cursor's Auto: `default[]` with variants, `default` without.
        let auto = json!({"models": {"availableModels": [{"modelId": "default"}]}});
        assert_eq!(split_variant(&auto, "default[]"), ("default", vec![]));
    }

    #[test]
    fn no_model_option_sets_how_the_agent_approves_tools() {
        let res = json!({"configOptions": [
            {"id": "model", "category": "model", "type": "select", "options": [{"value": "opus"}]},
            {"id": "mode", "category": "mode", "type": "select", "options": [{"value": "default"}, {"value": "auto"}]},
        ]});
        let own = [("mode", "auto"), ("effort", "high")].map(|(k, v)| (k.to_owned(), v.to_owned())).into();
        assert_eq!(model_choice(&res, "opus[mode=acceptEdits]", &own), ("opus", vec![("effort", "high")]));
    }

    #[test]
    fn claude_codes_memory_is_off_in_any_folder_unless_the_user_kept_it() {
        let bot = |kept: Value| -> BotConfig {
            serde_json::from_value(
                json!({"id": "a", "name": "B", "backend": "claude", "cwd": "/work/app", "harnessMemory": kept}),
            )
            .unwrap()
        };
        let settings = |cfg: &BotConfig| claude_options(cfg, false)["settings"].clone();
        // `null`: a client sending back a bot that had no switch.
        for off in [json!(false), Value::Null] {
            let off = settings(&bot(off));
            assert_eq!(off["autoMemoryEnabled"], false, "a project folder too");
            assert_eq!(off["autoDreamEnabled"], false);
        }
        let kept = settings(&bot(json!(true)));
        assert!(
            kept.get("autoMemoryEnabled").is_none() && kept.get("autoDreamEnabled").is_none(),
            "Claude Code decides"
        );
    }

    #[test]
    fn a_size_the_user_set_is_where_claude_code_compacts() {
        let bot = |compaction: Value| -> BotConfig {
            serde_json::from_value(
                json!({"id": "a", "name": "B", "backend": "claude", "cwd": "/w", "compaction": compaction}),
            )
            .unwrap()
        };
        let window = |c: Value| claude_options(&bot(c), false)["settings"]["autoCompactWindow"].clone();
        assert_eq!(window(json!(300_000)), 300_000);
        for agents_own in [json!("off"), json!("early"), json!("nearLimit"), json!(60_000)] {
            assert_eq!(window(agents_own.clone()), Value::Null, "{agents_own}: the user's Claude Code setting");
        }
    }

    #[test]
    fn a_size_the_user_set_is_where_codex_compacts() {
        let bot = |compaction: Value| -> BotConfig {
            serde_json::from_value(
                json!({"id": "a", "name": "B", "backend": "codex", "cwd": "/w", "compaction": compaction}),
            )
            .unwrap()
        };
        let limit = |c: Value| codex_config(&bot(c))["model_auto_compact_token_limit"].clone();
        assert_eq!(limit(json!(300_000)), 300_000);
        assert_eq!(codex_config(&bot(json!("off")))["compact_prompt"], crate::chat::context::keep_list());
        for agents_own in [json!("off"), json!("early"), json!("nearLimit")] {
            assert_eq!(limit(agents_own.clone()), Value::Null, "{agents_own}: the user's Codex setting");
        }
    }

    #[test]
    fn every_bot_session_refuses_claude_codes_own_session_messaging_unless_the_user_allows_it() {
        let settings = |more: Value| {
            let mut cfg = json!({"id": "a", "name": "B", "backend": "claude", "cwd": "/work/app"});
            cfg.as_object_mut().expect("an object").extend(more.as_object().cloned().unwrap_or_default());
            claude_options(&serde_json::from_value(cfg).unwrap(), false)["settings"].clone()
        };
        // The bot's chat, a thread, a group chat; `null`: a client sending back a bot that had no switch.
        for closed in [json!({}), json!({"threadOf": "b"}), json!({"threadOf": "b", "agentMessaging": null})] {
            let closed = settings(closed);
            assert_eq!(closed["crossSessionInbound"], "refuse", "{closed}");
            assert_eq!(closed["permissions"]["deny"], json!(["ListAgents"]), "{closed}");
        }
        // Turned on in Limits, or a thread without a bot (the agent on its own).
        for kept in [json!({"agentMessaging": true}), json!({"threadOf": "b", "plain": true})] {
            let kept = settings(kept);
            assert!(kept.get("crossSessionInbound").is_none(), "{kept}");
            assert!(kept["permissions"].get("deny").is_none(), "{kept}");
        }
    }

    #[test]
    fn claude_codes_own_sandbox_is_off_inside_codyncs() {
        let cfg: BotConfig =
            serde_json::from_value(json!({"id": "a", "name": "B", "backend": "claude", "cwd": "/w", "threadOf": "b"}))
                .unwrap();
        assert_eq!(claude_options(&cfg, true)["settings"]["sandbox"]["enabled"], false, "an app's thread too");
        assert!(claude_options(&cfg, false)["settings"].get("sandbox").is_none(), "the user's setting outside");
    }

    #[test]
    fn claude_codes_own_idle_compaction_is_always_off_in_codyncs_launch() {
        // Even where the user's own settings turn it on: Codync runs its `/compact` for them instead.
        let cfg: BotConfig = serde_json::from_value(
            json!({"id": "a", "name": "B", "backend": "claude", "cwd": "/work/app", "idleCompaction": true}),
        )
        .unwrap();
        let meta = claude_meta(&cfg, false, "system", None);
        assert_eq!(meta["claudeCode"]["options"]["settings"]["idleCompaction"], false);
    }

    #[test]
    fn claude_streams_thinking_summaries() {
        let cfg: BotConfig =
            serde_json::from_value(json!({"id": "a", "name": "B", "backend": "claude", "cwd": "/work/app"})).unwrap();
        let options = &claude_options(&cfg, false);
        assert_eq!(options["extraArgs"]["thinking-display"], "summarized");
        assert!(options.get("thinking").is_none(), "whether Claude thinks stays Claude Code's");
    }

    #[test]
    fn claude_reports_its_hooks_where_the_projects_settings_are_used() {
        let mut cfg: BotConfig = serde_json::from_value(
            json!({"id": "a", "name": "B", "backend": "claude", "cwd": "/bots/a", "projects": ["/code/app"]}),
        )
        .unwrap();
        assert!(claude_options(&cfg, false)["extraArgs"].get("include-hook-events").is_none());
        cfg.project_settings = Some(crate::store::ProjectChoice { project: "/code/app".into(), on: true });
        assert_eq!(claude_options(&cfg, false)["extraArgs"].get("include-hook-events"), Some(&Value::Null));
    }

    #[tokio::test]
    async fn start_agent_reports_a_missing_folder_in_plain_words() {
        let missing = std::env::temp_dir().join(format!("codync-missing-{}", uuid::Uuid::new_v4()));
        let missing_str = missing.to_string_lossy().into_owned();
        let Err(err) = start_agent(
            "claude",
            Server::Custom,
            "echo hi",
            &missing_str,
            &[],
            Duration::from_secs(5),
            Background::Unreported,
        )
        .await
        else {
            panic!("missing folder must fail to start");
        };
        let failure = err.downcast_ref::<super::super::StartFailure>().expect("StartFailure");
        assert_eq!(failure.kind, super::super::StartKind::MissingFolder);
        assert_eq!(failure.kind.category(), "missing_folder");
        assert!(format!("{err:#}").contains(&missing_str), "{err:#}");
    }
}
