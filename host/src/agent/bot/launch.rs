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
    json!({"settings": settings, "extraArgs": {"thinking-display": "summarized"}})
}

/// Codex's `CODEX_CONFIG`: its `/compact` takes no instructions, so the keep-list is its config's `compact_prompt`;
/// and the size the user set, where Codex compacts on its own.
pub(super) fn codex_config(cfg: &BotConfig) -> Value {
    let mut config = json!({"compact_prompt": codync_mem::compaction::KEEP});
    if let Some(tokens) = super::compaction::agent_compact_at(cfg) {
        config["model_auto_compact_token_limit"] = tokens.into();
    }
    config
}

/// Ways to start the bot's agent over ACP, best first: its own command, else its backend's.
pub(crate) fn launch_commands(cfg: &BotConfig) -> Result<Vec<Candidate>> {
    Ok(match cfg.command.as_deref().map(str::trim) {
        Some(c) if !c.is_empty() => vec![Candidate::Ready(Cmd { program: c.to_owned(), args: String::new() })],
        _ => backends::launch_candidates(&cfg.backend)?,
    })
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
/// their 1.x sessions one way.
pub(crate) async fn start_first<F: Future<Output = Result<Conn>>>(
    candidates: Vec<Candidate>,
    env: &[(String, String)],
    mut start: impl FnMut(Candidate, Vec<(String, String)>, bool) -> F,
) -> Result<Conn> {
    let mut env = env.to_vec();
    let (mut last_err, mut superseded) = (None, None::<Conn>);
    let count = candidates.len();
    for (i, candidate) in candidates.into_iter().enumerate() {
        let fallback_left = i + 1 < count;
        match start(candidate, env.clone(), fallback_left).await {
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
                env.push(("OPENCODE_DB".into(), dir.join("opencode.db").to_string_lossy().into_owned()));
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

/// Spawns `backend`'s ACP agent and completes the `initialize` handshake. An agent that quits during it fails
/// with what it printed on the way out (`backends::exit_reason`).
pub(crate) async fn start_agent(
    backend: &str,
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
    async fn first_of(versions: &[&str]) -> (bool, Vec<bool>) {
        const AGENT: &str = r#"read l; id=$(echo "$l" | sed 's/.*"id":\([0-9]*\).*/\1/'); printf '{"jsonrpc":"2.0","id":%s,"result":{"agentInfo":{"name":"OpenCode","version":"%s"}}}\n' "$id" "$0""#;
        let candidates =
            versions.iter().map(|v| Candidate::Ready(Cmd { program: (*v).to_owned(), args: String::new() })).collect();
        let mut own_db = Vec::new();
        let conn = start_first(candidates, &[], |candidate, env, _| {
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
            first_of(&["1.19.5", "2.2.6"]).await,
            (false, vec![false, true]),
            "the registry build, on its own database"
        );
        assert!(first_of(&["1.19.5", "broken"]).await.0, "the registry build didn't start");
        assert!(first_of(&["1.19.5"]).await.0, "a custom command, or no registry build");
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

    #[tokio::test]
    async fn antigravity_selects_claude_model_into_session_config() {
        crate::agent::init_runtime();
        let fixture =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("crates/agent/tests/fixtures/model_options_agent.py");
        let log = std::env::temp_dir().join(format!("codync-model-req-{}.jsonl", uuid::Uuid::new_v4()));
        let env = [("ACP_REQUEST_LOG".to_owned(), log.to_string_lossy().into_owned())];
        let command = codync_agent::shell::python(&fixture);
        let (acp, _inbox) = Acp::spawn(&command, env!("CARGO_MANIFEST_DIR"), &env).unwrap();
        let session = json!({
            "sessionId": "s-agy",
            "configOptions": [
                {
                    "id": "model",
                    "category": "model",
                    "type": "select",
                    "currentValue": "gemini-4-hydrogen",
                    "options": [
                        {"value": "gemini-4-hydrogen", "name": "Gemini 4 Hydrogen"},
                        {"value": "claude-sonnet-4-6", "name": "Claude Sonnet 4.6 (Thinking)"},
                        {"value": "claude-opus-4-6-thinking", "name": "Claude Opus 4.6 (Thinking)"},
                        {"value": "gpt-oss-120b-medium", "name": "GPT-OSS 120B (Medium)"}
                    ]
                }
            ]
        });
        assert_eq!(
            model_choice(&session, "claude-opus-4-6-thinking", &BTreeMap::new()),
            ("claude-opus-4-6-thinking", vec![])
        );
        let cfg: BotConfig = serde_json::from_value(json!({
            "id": "b-agy",
            "name": "Agy",
            "backend": "antigravity",
            "cwd": "/work/app",
            "model": "claude-sonnet-4-6"
        }))
        .unwrap();
        let updated = select_model(&acp, &session, "s-agy", &cfg).await.unwrap();
        acp.kill().await;
        let recorded: Vec<Value> =
            std::fs::read_to_string(&log).unwrap().lines().map(|line| serde_json::from_str(line).unwrap()).collect();
        let _ = std::fs::remove_file(&log);
        assert_eq!(recorded.len(), 1);
        assert_eq!(recorded[0]["method"], "session/set_config_option");
        assert_eq!(recorded[0]["params"]["sessionId"], "s-agy");
        assert_eq!(recorded[0]["params"]["configId"], "model");
        assert_eq!(recorded[0]["params"]["value"], "claude-sonnet-4-6");
        assert_eq!(updated["configOptions"][0]["currentValue"], "medium");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn antigravity_falls_back_to_registry_without_spoofing_client_info() {
        crate::agent::init_runtime();
        let dir = std::env::temp_dir().join(format!("codync-agy-fallback-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join("client.txt");
        let script = r#"
import json, os, sys
line = sys.stdin.readline()
msg = json.loads(line)
with open(os.environ["CLIENT_LOG"], "w") as f:
    f.write(msg["params"]["clientInfo"]["name"])
print(json.dumps({"jsonrpc": "2.0", "id": msg["id"], "result": {"agentInfo": {"name": "Antigravity ACP Server", "version": "1.5.2"}}}), flush=True)
"#;
        let broken = Candidate::Ready(Cmd {
            program: r#"python3 -c "import sys; sys.stderr.write('unknown command acp\\n'); sys.exit(1)""#.to_owned(),
            args: String::new(),
        });
        let fallback = Candidate::Ready(Cmd {
            program: format!("python3 -c {}", codync_agent::shell::quote(script)),
            args: String::new(),
        });
        let env = vec![("CLIENT_LOG".to_owned(), log.to_string_lossy().into_owned())];
        let conn = start_first(vec![broken, fallback], &env, |candidate, env, _| async move {
            let Candidate::Ready(cmd) = candidate else { unreachable!() };
            start_agent("antigravity", &cmd.acp(), "/tmp", &env, Duration::from_secs(10), Background::Unreported).await
        })
        .await
        .unwrap();
        conn.acp.kill().await;
        let seen = std::fs::read_to_string(&log).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(seen, "codync", "clientInfo.name must stay codync");
    }
}
