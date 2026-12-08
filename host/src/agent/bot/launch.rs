//! The agent process: which commands start it, the ACP handshake, the bot's model, and how its instructions are
//! attached to a session request.

use super::{Conn, ServerWatch};
use crate::store::BotConfig;
use anyhow::{Result, anyhow};
use codync_agent::acp::{self, Acp, Capabilities, Incoming};
use codync_agent::backends;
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
pub(super) fn claude_meta(cfg: &BotConfig, system: &str) -> Value {
    acp::claude::session_meta(system, &claude_options(cfg))
}

/// Claude Code's own memory and its auto-dream stay off, so Codync's is the bot's one memory, unless the user kept
/// them on; then Claude Code sets both itself ([design](../../../../docs/design/bot-memory.md#claude-codes-own-memory)).
/// Claude's thinking shows as summaries, which the working steps a chat unfolds show: an SDK session otherwise
/// leaves its text out. Whether Claude thinks stays the user's Claude Code setting.
fn claude_options(cfg: &BotConfig) -> Value {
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
    // A plan thread: no writing tools, every command asked about (`chat::work::plan`).
    if cfg.plan {
        codync_agent::readonly::claude_settings(&mut settings);
    }
    json!({"settings": settings, "extraArgs": {"thinking-display": "summarized"}})
}

/// Codex's `CODEX_CONFIG`: its `/compact` takes no instructions, so the keep-list is its config's `compact_prompt`;
/// and the size the user set, where Codex compacts on its own.
pub(super) fn codex_config(cfg: &BotConfig) -> Value {
    let mut config = json!({"compact_prompt": codync_mem::compaction::KEEP});
    if cfg.plan {
        codync_agent::readonly::codex_config(&mut config);
    }
    if let Some(tokens) = super::compaction::agent_compact_at(cfg) {
        config["model_auto_compact_token_limit"] = tokens.into();
    }
    config
}

/// Ways to start the bot's agent over ACP, best first: its own command, else its backend's.
pub(crate) async fn launch_commands(cfg: &BotConfig) -> Result<Vec<Candidate>> {
    Ok(match cfg.command.as_deref().map(str::trim) {
        Some(c) if !c.is_empty() => vec![Candidate::Ready(Cmd { program: c.to_owned(), args: String::new() })],
        _ => backends::launch_candidates_async(&cfg.backend).await?,
    })
}

/// Resolves `candidate` to its command, returning whether it is the official `agy` CLI
/// (and therefore needs `--gemini-dir` rewriting and the [`backends::antigravity::ready`] handshake gate).
/// Custom bot commands and `Candidate::Build` legacy `.par` fallbacks are left untouched.
pub(crate) async fn resolve_candidate(
    backend: &str,
    custom_command: bool,
    candidate: Candidate,
    env: &[(String, String)],
    progress: impl Fn(&str),
) -> Result<(Cmd, bool)> {
    let official_agy = backend == "antigravity" && !custom_command && matches!(candidate, Candidate::Ready(_));
    let mut cmd = candidate.resolve(progress).await?;
    if official_agy {
        cmd = backends::antigravity::command_for_env(&cmd, env);
    }
    Ok((cmd, official_agy))
}

/// Switches a session (`session/new`, `session/load` or `session/resume` answered `res`) to the bot's
/// chosen model, then sets that model's options (effort, fast…). Returns the answer holding
/// the session's config options now: a model can change them.
pub(crate) async fn select_model(acp: &Acp, res: &Value, sid: &str, cfg: &BotConfig) -> Result<Value> {
    let selected = cfg.model.as_deref().filter(|m| !m.is_empty());
    let (model, options) = model_choice(res, selected.unwrap_or("Default"), &cfg.model_options);
    let set = |id: &str, value: &str| {
        acp.request("session/set_config_option", json!({"sessionId": sid, "configId": id, "value": value}))
    };
    let mut current = res.clone();
    if selected.is_some() {
        if let Some(config_id) = acp::models::model_config(res).and_then(|c| c["id"].as_str()) {
            let answer = set(config_id, model).await.map_err(|e| model_error(model, &e))?;
            if answer["configOptions"].is_array() {
                current = answer;
            }
        } else {
            acp.request("session/set_model", json!({"sessionId": sid, "modelId": model}))
                .await
                .map_err(|e| model_error(model, &e))?;
        }
    }
    for (id, value) in options {
        let answer = set(id, value).await.map_err(|e| model_error(&format!("{model} with {id}={value}"), &e))?;
        if answer["configOptions"].is_array() {
            current = answer;
        }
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

fn model_error(model: &str, e: &anyhow::Error) -> anyhow::Error {
    tracing::warn!(model, error = format!("{e:#}"), "couldn't set model");
    acp::Failure::error(acp::FailureKind::NoModel, format!("Couldn't select model {model}: {e:#}"))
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
    candidates: Vec<Candidate>,
    env: &[(String, String)],
    mut start: impl FnMut(Candidate, Vec<(String, String)>, bool) -> F,
) -> Result<Conn> {
    let mut env = env.to_vec();
    let (mut last_err, mut superseded, mut importing) = (None, None::<Conn>, None);
    let count = candidates.len();
    for (i, candidate) in candidates.into_iter().enumerate() {
        let fallback_left = i + 1 < count;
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
                let db = dir.join("opencode.db");
                importing = Some(super::opencode_logins::import_new(hub, &db, &env).await);
                env.push(("OPENCODE_DB".into(), db.to_string_lossy().into_owned()));
                superseded = Some(conn);
            }
            Ok(conn) => {
                if let Some(old) = superseded {
                    old.acp.kill().await;
                }
                return Ok(conn);
            }
            Err(e) => last_err = Some(e),
        }
    }
    if let Some(conn) = superseded {
        let error = last_err.map(|e| format!("{e:#}")).unwrap_or_default();
        tracing::warn!(error, "OpenCode 1.x: the registry build didn't start, so the installed one runs");
        return Ok(conn);
    }
    Err(last_err.unwrap_or_else(|| anyhow!("agent failed to start")))
}

/// Whether an agent is asked to report the work it runs apart from its turn ([`Event::Task`](codync_agent::events::Event::Task)).
/// A thread's is: its task waits on that work, and the user follows it there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Background {
    Reported,
    Unreported,
}

/// Test convenience wrapper around [`start_checked_agent`] without the official `agy` readiness gate.
#[cfg(test)]
pub(crate) async fn start_agent(
    backend: &str,
    command: &str,
    cwd: &str,
    env: &[(String, String)],
    budget: Duration,
    background: Background,
) -> Result<Conn> {
    start_checked_agent(backend, false, command, cwd, env, budget, background).await
}

/// [`start_agent`], additionally enforcing [`backends::antigravity::ready`] when `official_agy` is true.
pub(crate) async fn start_checked_agent(
    backend: &str,
    official_agy: bool,
    command: &str,
    cwd: &str,
    env: &[(String, String)],
    budget: Duration,
    background: Background,
) -> Result<Conn> {
    let turn = acp::first_session::turn(backend).await;
    let (acp, mut rx) = match crate::agent::shim::shim() {
        Some(shim) => Acp::spawn_shimmed(command, cwd, env, shim).await?,
        None => Acp::spawn(command, cwd, env)?,
    };
    acp.until_session(turn);
    let mut meta = serde_json::Map::from_iter([("parameterizedModelPicker".to_owned(), true.into())]);
    // Claude's adapter reads it; every other agent passes over a `_meta` key it doesn't know.
    if background == Background::Reported
        && let Value::Object(asks) = acp::claude::background_tasks_meta()
    {
        meta.extend(asks);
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
    if official_agy && !backends::antigravity::ready(&init) {
        acp.kill().await;
        return Err(anyhow::anyhow!("Antigravity ACP server is not ready"));
    }
    Ok(Conn::new(acp, rx, init, command))
}

impl Conn {
    /// The agent `acp` runs as `command`, which answered `initialize` with `init`.
    pub(crate) fn new(acp: Arc<Acp>, rx: mpsc::UnboundedReceiver<Incoming>, init: Value, command: &str) -> Self {
        let sessions = Capabilities::from_initialize(&init);
        Self {
            acp,
            rx,
            init,
            command: command.to_owned(),
            servers: if sessions.drops_servers() { ServerWatch::Unseen } else { ServerWatch::Off },
            sessions,
            loaded: HashMap::new(),
            spent: false,
            started: Instant::now(),
            opening: false,
            fast_options: HashMap::new(),
            modes: HashMap::new(),
            mode_set: HashSet::new(),
            reports_compaction: false,
            usage: HashMap::new(),
            renamed: HashMap::new(),
            on_profile: None,
            codex_home: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn an_outdated_agent_that_quits_at_start_is_told_to_update() {
        crate::agent::init_runtime();
        let python = if cfg!(windows) { "python" } else { "python3" };
        let command = format!(
            r#"{python} -c "import sys; sys.stderr.write('Error: profile acp does not exist\n'); sys.exit(1)""#
        );
        let Err(e) = start_agent(
            "dsh",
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
        let candidates =
            versions.iter().map(|v| Candidate::Ready(Cmd { program: (*v).to_owned(), args: String::new() })).collect();
        let hub = crate::chat::calls::context::tests::hub();
        let mut own_db = Vec::new();
        let conn = start_first(&hub, candidates, env, |candidate, env, _| {
            own_db.push(env.iter().any(|(k, _)| k == "OPENCODE_DB"));
            async move {
                let Candidate::Ready(Cmd { program: version, .. }) = candidate else { unreachable!() };
                anyhow::ensure!(version != "broken", "didn't start");
                let command = format!("sh -c '{}' {version}", AGENT.replace('\'', "'\\''"));
                start_agent("opencode", &command, "/tmp", &env, Duration::from_secs(10), Background::Unreported).await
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
    #[tokio::test]
    async fn antigravity_resolve_and_fallback_keep_custom_and_build_candidates_intact() {
        crate::agent::init_runtime();
        let env = vec![("GEMINI_HOME".to_owned(), "/tmp/agy-slot".to_owned())];
        let (cli_cmd, official) = resolve_candidate(
            "antigravity",
            false,
            Candidate::Ready(Cmd { program: "/bin/agy".into(), args: "acp".into() }),
            &env,
            |_| {},
        )
        .await
        .expect("resolve cli");
        assert!(official);
        assert_eq!(cli_cmd.program, "/bin/agy acp --gemini-dir /tmp/agy-slot --app-data-dir antigravity-acp");
        assert_eq!(cli_cmd.args, "");

        // Real resolver chain: `antigravity_candidates()` already emits `acp --app-data-dir antigravity-acp`,
        // and `resolve_candidate` -> `command_for_env` must not duplicate those flags.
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
            let (resolved, is_official) =
                resolve_candidate("antigravity", false, first, &env, |_| {}).await.expect("resolve real candidate");
            assert!(is_official);
            assert_eq!(
                resolved.acp(),
                format!("{} acp --gemini-dir /tmp/agy-slot --app-data-dir antigravity-acp", agy.to_string_lossy())
            );
            assert_eq!(resolved.program.matches(" acp").count(), 1);
            assert_eq!(resolved.program.matches("--app-data-dir antigravity-acp").count(), 1);
            let _ = std::fs::remove_dir_all(&dir);
        }

        let (custom_cmd, custom_official) = resolve_candidate(
            "antigravity",
            true,
            Candidate::Ready(Cmd { program: "/custom/my-agy acp".into(), args: String::new() }),
            &env,
            |_| {},
        )
        .await
        .expect("resolve custom");
        assert!(!custom_official);
        assert_eq!(custom_cmd.program, "/custom/my-agy acp");
        assert_eq!(custom_cmd.args, "");

        // Offline Build candidate using pre-populated agents/<id>/<ver>/.installed
        let platform = codync_agent::registry::platform().expect("platform");
        let agent_id = format!("agy-test-par-{}", uuid::Uuid::new_v4().simple());
        let install_dir = crate::service::data_dir().join("agents").join(&agent_id).join("1.0.0");
        std::fs::create_dir_all(&install_dir).expect("mkdir");
        let bin = install_dir.join("par-server");
        std::fs::write(
            &bin,
            concat!(
                "#!/bin/sh\n",
                "read l\n",
                "id=$(echo \"$l\" | sed 's/.*\"id\":\\([0-9]*\\).*/\\1/')\n",
                "printf '{\"jsonrpc\":\"2.0\",\"id\":%s,\"result\":{\"protocolVersion\":1,\"agentInfo\":{\"name\":\"legacy-par\",\"version\":\"0.1.0\"}}}\\n' \"$id\"\n",
            ),
        )
        .expect("write mock par");
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        }
        std::fs::write(install_dir.join(".installed"), "").expect("marker");
        let mut binary_map = serde_json::Map::new();
        binary_map
            .insert(platform.to_owned(), json!({"cmd": "par-server", "archive": "https://example.invalid/a.tgz"}));
        let build_agent = json!({
            "id": agent_id,
            "name": "Antigravity Test Par",
            "version": "1.0.0",
            "distribution": {"binary": binary_map},
        });
        let (build_cmd, build_official) =
            resolve_candidate("antigravity", false, Candidate::Build(build_agent.clone()), &env, |_| {})
                .await
                .expect("resolve build");
        assert!(!build_official);
        assert!(!build_cmd.args.contains("--gemini-dir"), "build fallback must not receive agy-only flags");

        // Now verify start_first falls back from an unready Ready candidate to the Build candidate.
        let unready_cli = r#"read l; id=$(echo "$l" | sed 's/.*"id":\([0-9]*\).*/\1/'); printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":1,"agentInfo":{"name":"Antigravity ACP Server","version":"1.5.25"},"agentCapabilities":{}}}\n' "$id""#;
        let ready_cmd = Cmd { program: format!("sh -c '{}'", unready_cli.replace('\'', "'\\''")), args: String::new() };
        let candidates = vec![Candidate::Ready(ready_cmd), Candidate::Build(build_agent)];
        let hub = crate::chat::calls::context::tests::hub();
        let conn = start_first(&hub, candidates, &env, |candidate, env, _| async move {
            let (cmd, official_agy) = if matches!(candidate, Candidate::Ready(_)) {
                let c = candidate.resolve(|_| {}).await?;
                (c, true)
            } else {
                resolve_candidate("antigravity", false, candidate, &env, |_| {}).await?
            };
            start_checked_agent(
                "antigravity",
                official_agy,
                &cmd.acp(),
                "/tmp",
                &env,
                Duration::from_secs(10),
                Background::Unreported,
            )
            .await
        })
        .await
        .expect("should fall back to legacy Build candidate");
        assert_eq!(conn.init["agentInfo"]["name"].as_str(), Some("legacy-par"));
        conn.acp.kill().await;
        let _ = std::fs::remove_dir_all(crate::service::data_dir().join("agents").join(&agent_id));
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
        let settings = |cfg: &BotConfig| claude_options(cfg)["settings"].clone();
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
        let window = |c: Value| claude_options(&bot(c))["settings"]["autoCompactWindow"].clone();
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
        assert_eq!(codex_config(&bot(json!("off")))["compact_prompt"], codync_mem::compaction::KEEP);
        for agents_own in [json!("off"), json!("early"), json!("nearLimit")] {
            assert_eq!(limit(agents_own.clone()), Value::Null, "{agents_own}: the user's Codex setting");
        }
    }

    #[test]
    fn claude_streams_thinking_summaries() {
        let cfg: BotConfig =
            serde_json::from_value(json!({"id": "a", "name": "B", "backend": "claude", "cwd": "/work/app"})).unwrap();
        let options = &claude_options(&cfg);
        assert_eq!(options["extraArgs"]["thinking-display"], "summarized");
        assert!(options.get("thinking").is_none(), "whether Claude thinks stays Claude Code's");
    }
}
