//! The bot's ACP sessions: starting its agent, new/reopen, workflow steps' sessions.

use super::fast_mode::Listing;
use super::launch::{
    Background, claude_meta, codex_config, has_own_command, launch_commands, resolve_candidate, start_agent,
    start_first, system_prompt,
};
use super::model_refused;
use super::modes::{add_turbo_flag, turbo_launched};
use super::{Actor, Adapter, Conn, Instructions, ServerWatch, background_work, opened_servers};
use crate::agent::{own_memory, own_servers, project_settings};
use crate::analytics::{self, ProjectWithheld, Retired};
use crate::chat::work::SetupTimedOut;
use crate::chat::{context, memory};
use crate::store::{BotConfig, EntryKind, Lane, run_session_key};
use anyhow::{Context, Result};
use codync_agent::acp::{self, Capabilities, Incoming};
use codync_agent::events::{Event, Task, TaskChange, Update};
use codync_agent::mcp_names::{self, Renamed};
use codync_agent::registry::Candidate;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Why a session on `agent` isn't given `project`, when it isn't; `on`: the user has the bot use its agent settings.
fn withheld(project: &Path, on: bool, agent: &Capabilities) -> Option<ProjectWithheld> {
    if !project.is_dir() {
        Some(ProjectWithheld::Missing)
    } else if !agent.additional_directories {
        Some(ProjectWithheld::Unsupported)
    } else if !on && agent.takes_config_from(project) {
        Some(ProjectWithheld::SettingsOff)
    } else {
        None
    }
}

/// Whether a session works in its bot's own folder: the bot's chat and its chats in groups and conversations, not a
/// task's thread or the side a thread speaks with in a conversation, which work in the thread's folder.
fn in_own_folder(cfg: &BotConfig) -> bool {
    !cfg.in_box() && !cfg.is_thread_side()
}

/// Seconds pi waits for a tool call (60 by default): past the host's own limit for any of them (`mcp::call`, the
/// longest a team change waiting for its approval).
const PI_CALL_TIMEOUT: u64 = crate::chat::own_action::APPROVAL_TIMEOUT.as_secs() + 60;

impl Actor {
    /// Renames the servers `agent`'s own config already names (`codync_agent::mcp_names`).
    async fn avoid_clashes(&self, agent: mcp_names::Agent, servers: &mut Value) -> Renamed {
        let home = self.saved_env(agent.home_var());
        mcp_names::avoid_clashes(agent, servers, &self.cfg.cwd, home, crate::agent::APP).await
    }

    /// Which session the running turn uses: a workflow step has one of its own (by its slot); everything else uses
    /// the main one.
    pub(super) fn slot(&self) -> Option<String> {
        self.active_workflow.as_deref().map(crate::workflows::session_slot)
    }

    pub(super) fn session_for(&mut self, slot: Option<&str>) -> Option<String> {
        let Some(slot) = slot else { return self.session_id.clone() };
        if let Some(sid) = self.run_sessions.get(slot) {
            return Some(sid.clone());
        }
        let sid = self.hub.store.kv_get(&run_session_key(&self.cfg.id, slot));
        let sid = sid.filter(|s| !s.is_empty())?;
        self.run_sessions.insert(slot.to_owned(), sid.clone());
        Some(sid)
    }

    pub(super) fn set_session(&mut self, slot: Option<&str>, sid: Option<&str>) {
        let Some(slot) = slot else {
            // A thread's new conversation starts empty: its header's ring goes until its agent reports again.
            if self.session_id.as_deref() != sid && crate::store::is_side_id(&self.cfg.id) {
                crate::chat::work::context_use::forget(&self.hub, &self.cfg.id);
            }
            self.session_id = sid.map(str::to_owned);
            if let Err(error) = self.hub.store.set_session(&self.cfg.id, sid) {
                tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't store the session");
            }
            return;
        };
        let key = run_session_key(&self.cfg.id, slot);
        let stored = if let Some(s) = sid {
            self.run_sessions.insert(slot.to_owned(), s.to_owned());
            self.hub.store.kv_set(&key, s)
        } else {
            self.run_sessions.remove(slot);
            self.hub.store.kv_delete(&key)
        };
        if let Err(error) = stored {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't store the workflow step's session");
        }
    }

    /// Slots of the workflow steps that have a session (stored or loaded).
    pub(super) fn run_slots(&self) -> Vec<String> {
        let prefix = run_session_key(&self.cfg.id, "");
        let mut slots: Vec<String> = self.run_sessions.keys().cloned().collect();
        slots.extend(
            self.hub.store.kv_prefix(&prefix).into_iter().filter_map(|k| k.strip_prefix(&prefix).map(str::to_owned)),
        );
        slots.sort();
        slots.dedup();
        slots
    }

    /// What every session request carries: the folder and MCP servers, and for an agent that takes folders besides
    /// its own, the memory folders and the bot's projects (an agent that holds to its workspace, like Antigravity,
    /// refuses to read a project's files otherwise, though the bot is told to read them by path). They are for their
    /// files: a project's agent settings reach the chat only while the user has them on (`project_settings`), so an
    /// agent that would take them from the folder itself isn't given it until then.
    fn session_params(&self, servers: &Value, session: Option<&str>) -> Value {
        let mut params = json!({"cwd": self.cfg.cwd, "mcpServers": servers});
        if let Some(sid) = session {
            params["sessionId"] = sid.into();
        }
        if self.cfg.plain {
            return params;
        }
        let Some(agent) = self.conn.as_ref().map(|c| &c.sessions) else { return params };
        let mut folders = Vec::new();
        if agent.additional_directories && memory::on(&self.base) {
            folders = memory::files::folders(&self.cfg.as_owner());
            // A data folder inside a repository (a home folder kept in git) has that one's agent settings above it.
            folders.retain(|folder| !agent.takes_config_from(folder));
        }
        folders.extend(self.project_folders(agent));
        if !folders.is_empty() {
            params["additionalDirectories"] = json!(folders);
        }
        params
    }

    /// The bot's projects but the session's own folder, for a session on `agent` in the bot's own folder (its chat, and
    /// its chats in groups and conversations with other bots), without any it isn't given ([`withheld`]), counted once
    /// for each reason. A task's thread already works in its project or a worktree of it and gets none, so an agent that
    /// edits in these folders as in its own never has a worktree thread change the main checkout.
    fn project_folders(&self, agent: &Capabilities) -> Vec<PathBuf> {
        let (mut given, mut counted) = (Vec::new(), Vec::new());
        if !in_own_folder(&self.cfg) {
            return given;
        }
        let (bot, _) = self.home();
        let on = project_settings::linked(&bot);
        for project in bot.projects.iter().filter(|p| **p != self.cfg.cwd) {
            match withheld(Path::new(project), on == Some(project), agent) {
                None => given.push(project.into()),
                Some(why) if counted.contains(&why) => {}
                Some(why) => {
                    analytics::project_folder_withheld(&self.hub, &self.cfg.backend, why);
                    counted.push(why);
                }
            }
        }
        given
    }

    /// What the turn's session calls Codync's MCP servers that it knows by another name.
    pub(super) fn renamed(&self) -> &Renamed {
        static NONE: Renamed = Renamed::new();
        let sid = self.turn_session.as_ref();
        self.conn.as_ref().zip(sid).and_then(|(c, sid)| c.renamed.get(sid)).unwrap_or(&NONE)
    }

    /// A folder saved for the bot's agent (`setAgentEnv`) as `key`, such as where its own config is (`CODEX_HOME`).
    fn saved_env(&self, key: &str) -> Option<PathBuf> {
        let saved = crate::agent::auth::saved_value(&self.hub.store, &self.cfg.backend, key).unwrap_or_else(|e| {
            tracing::warn!(error = format!("{e:#}"), "couldn't read the agent's saved environment");
            None
        });
        saved.map(Into::into)
    }

    /// ACP connectors, team collaboration, and optional team management and computer control.
    /// A thread or group chat gets its home session's (`Actor::home`).
    pub(super) async fn mcp_servers(&self) -> Result<Value> {
        let (cfg, source) = self.home();
        let cfg = &cfg;
        // An agent on its own (`BotConfig::plain`) has its own tools only, and a thread building a workflow its tools.
        if cfg.plain && cfg.workflow.is_none() && !crate::workflows::worker::private(&cfg.id) {
            return Ok(json!([]));
        }
        let Ok(exe) = std::env::current_exe() else {
            tracing::warn!("can't locate codync-host for MCP servers");
            return Ok(json!([]));
        };
        let port = self.hub.port;
        let scoped = crate::api::agent_scope::enabled(&self.hub.store)?;
        if scoped && !self.own_grant(cfg) {
            return self.scoped_mcp_servers(cfg, &exe, port, memory::on(&self.base)).await;
        }
        if cfg.plain && !crate::workflows::worker::private(&cfg.id) {
            return Ok(json!([crate::mcp::acp_server("workflows", &exe, &["workflows", "--bot", &cfg.id], port)]));
        }
        // A plan thread and an outside app's thread list these too, as their chat does: in the sandbox they answer with
        // their listing alone (`sandbox::listed_only`), and the token there calls only what its grant allows
        // (`sandbox::Grant::allows`).
        // Scoped mode leaves connectors out of every thread, as it does for a bot.
        let all =
            if cfg.connectors.is_empty() || scoped { Vec::new() } else { crate::market::connectors(&self.hub.store)? };
        let mut servers: Vec<Value> = all
            .iter()
            .filter(|c| cfg.connectors.contains(&c.id))
            .filter(|c| !crate::market::unavailable::left_out(&self.hub, &cfg.id, c))
            .filter_map(|c| c.acp(&exe, port, &cfg.id))
            .collect();
        let composio = crate::market::composio::enabled_for(&self.hub.store, &cfg.connectors)?;
        // A thread on the bot's own work or the user's gets `team`, to ask another bot (`work::asks`), but not
        // `routines`; a routine's run keeps both (it saves its progress and sets follow-ups). The bot's chat in a group
        // is its own chat's: both; a thread's side session the thread's.
        let bots_own = !cfg.is_thread() || !source.own();
        // Off beside the harness's own memory, Codync's tools would be a second memory. Read off the bot as saved, as
        // the tools and dreaming are: a fallback agent without that switch changes nothing.
        let memory = || memory::on(&self.base);
        // Mounted while this computer has another to work on, never by a grant: grants change mid-session, a session's
        // servers don't (`remote_work::computers::any`).
        let remote = crate::remote_work::computers::any(&self.hub);
        let gets = |name: &str| gets_server(name, cfg, bots_own, composio, memory) && (name != "remote" || remote);
        for name in crate::mcp::BUILTIN_SERVERS.into_iter().filter(|name| gets(name)) {
            // A thread's `memory` server is the thread's too: it reads and writes its bot's memory (`memory::tool_call`),
            // and what it writes is its own turn's.
            let mut args = vec![crate::mcp::subcommand(name), "--bot", &cfg.id];
            // The lead bot's `chat` server lists `open_plan`.
            if name == "chat" && cfg.lead && !cfg.is_thread() {
                args.push("--lead");
            }
            servers.push(crate::mcp::acp_server(name, &exe, &args, port));
        }
        Ok(Value::Array(servers))
    }

    /// The connectors this chat's sessions list: its home session's (`Actor::home`), in the sandbox too, where they
    /// answer with their listing alone (`sandbox::listed_only`).
    pub(super) fn connectors_enabled(&self) -> Vec<String> {
        let (cfg, _) = self.home();
        let scoped = crate::api::agent_scope::enabled(&self.hub.store).unwrap_or(false) && !self.own_grant(&cfg);
        // Scoped mode mounts no connector, so none is told as on either.
        if scoped || (cfg.plain && !crate::workflows::worker::private(&cfg.id)) { Vec::new() } else { cfg.connectors }
    }

    /// Makes `servers` ready for a session under `sandbox`: Codync's run inside the agent's sandbox, where the data
    /// folder's token is hidden; a connector or a project's server doesn't run there at all, only what it lists.
    /// So too for an outside app's thread whose bot's isolation the user turned off (`AppThread::own_servers`).
    fn sandbox_servers(&self, sandbox: crate::sandbox::Profile, scoped: bool, servers: &mut Value) {
        let Ok(exe) = std::env::current_exe() else { return };
        let app =
            !self.cfg.plan && crate::sandbox::app_thread(&self.hub.store, &self.cfg).is_some_and(|app| app.own_servers);
        crate::sandbox::listed_only((sandbox, app), &self.cfg.id, &exe, self.hub.port, servers);
        if scoped && !self.own_grant(&self.home().0) {
            // The bot's own token, set outright in each server's environment: neither the sandbox's grant (which
            // calls more than the allowlist) nor a `CODYNC_TOKEN` the agent inherited from the host may stand in.
            match crate::api::agent_scope::token_of(&self.hub, &self.cfg.id) {
                Ok(token) => crate::api::agent_scope::give_token(&token, &exe, servers),
                Err(error) => {
                    // Never fall back to a `CODYNC_TOKEN` the agent inherited: the servers get none.
                    tracing::warn!(error = format!("{error:#}"), "couldn't make the bot's token");
                    servers.as_array_mut().map(Vec::clear);
                }
            }
        } else {
            crate::sandbox::give_token(&self.hub.token, (sandbox, app), &self.cfg, &exe, servers);
        }
    }

    /// `current` (the servers as they are now) kept to the ones session `source` of `home` opened with, for a fork of
    /// it: another tool list would read none of the copied history from the prompt cache. `None` when nothing says
    /// what it opened with, when one of those is gone, or once its cache is gone: the fork opens with the current ones.
    fn source_servers(&self, home: &str, source: &str, current: &Value) -> Option<Value> {
        if self.cold_in(home, source) {
            return None;
        }
        let opened = opened_servers::load(&self.hub.store, home, source)?;
        if !opened_servers::all_in(current, &opened) {
            return None;
        }
        let mut servers = current.clone();
        let own = opened_servers::for_chat(opened, home, &self.cfg.id);
        opened_servers::keep(&mut servers, &own, &opened_servers::own_exe());
        Some(servers)
    }

    /// Whether the running agent has session `sid` open.
    fn holds(&self, sid: &str) -> bool {
        self.conn.as_ref().is_some_and(|c| c.loaded.contains_key(sid))
    }

    /// The servers session `slot` opened with, when it will be reopened while its cache holds: not one the agent holds
    /// now, nor one whose cache is gone, nor one whose tools don't wait (`tools_wait`), which would otherwise never get
    /// a server given while it was warm.
    fn kept_servers(&mut self, slot: Option<&str>) -> Option<Vec<opened_servers::Opened>> {
        let sid = self.session_for(slot)?;
        if self.holds(&sid) || self.session_cold(&sid) || !self.tools_wait() {
            return None;
        }
        opened_servers::load(&self.hub.store, &self.cfg.id, &sid)
    }

    /// Whether the servers session `sid` opened with differ from the ones it would get now: a connector or project
    /// server that waits for the rebase. A session with no record says nothing.
    pub(super) async fn servers_changed(&self, sid: &str) -> bool {
        let Some(opened) = opened_servers::load(&self.hub.store, &self.cfg.id, sid) else { return false };
        let mut servers = match self.mcp_servers().await {
            Ok(servers) => servers,
            Err(error) => {
                tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't list the bot's servers");
                return false;
            }
        };
        self.add_project_servers(&mut servers, false).await;
        let exe = opened_servers::own_exe();
        opened_servers::of(&servers, &exe) != opened
    }

    /// Session `sid` opened (or reopened) with the servers `sent`: what it opened with, and what it knows of its
    /// connectors, start over from them.
    fn opened_with(&self, sid: &str, sent: &[opened_servers::Opened]) {
        opened_servers::save(&self.hub.store, &self.cfg.id, sid, sent);
        let names = opened_servers::names(sent);
        crate::market::told::opened(&self.hub.store, &self.cfg.id, sid, &self.connectors_enabled(), &names);
    }

    /// The chat's project agent settings (`agent::project_settings`): its folder's links made to match before a
    /// session opens (`sync`), and the project's `.mcp.json` servers beside Codync's in every session.
    /// A thread or group chat gets its home session's (`Actor::home`), the folder left to the bot's chat to match.
    async fn add_project_servers(&self, servers: &mut Value, sync: bool) {
        let (cfg, _) = self.home();
        if !project_settings::applies(&cfg) {
            return;
        }
        // Scoped mode keeps only the servers a bot token may use: the project's own are left out, as connectors are.
        // An unreadable mode counts as on (`mcp_servers` already refused such a start).
        let scoped = crate::api::agent_scope::enabled(&self.hub.store).unwrap_or(true);
        let (hub, sync) = (self.hub.clone(), sync && !self.cfg.is_thread());
        let codync = servers.as_array().cloned().unwrap_or_default();
        let Ok(exe) = std::env::current_exe() else { return };
        let port = self.hub.port;
        let project = tokio::task::spawn_blocking(move || {
            if sync {
                project_settings::sync(&hub, &cfg);
            }
            if scoped { Vec::new() } else { project_settings::session_servers(&hub.store, &cfg, &codync, &exe, port) }
        })
        .await;
        match (project, servers.as_array_mut()) {
            (Ok(project), Some(list)) => list.extend(project),
            (Err(error), _) => {
                tracing::warn!(error = format!("{error:#}"), "couldn't read the project's agent settings");
            }
            _ => {}
        }
    }

    /// Whether this chat runs on a grant of its own, not a bot's: a plan thread and an outside app's thread
    /// (`sandbox::Grant`). Scoped mode leaves their servers and tokens as they are, so `/plan` still saves plans and
    /// an app's thread still replies; neither gets a bot token. An app's thread the sandbox can't hold (`unheld`) has no
    /// grant of its own, so it gets the bot's scoped servers and token like any bot.
    fn own_grant(&self, cfg: &BotConfig) -> bool {
        let holds = |cfg: &BotConfig| holds_grant(cfg.plan, crate::sandbox::app_thread(&self.hub.store, cfg));
        holds(cfg) || holds(&self.cfg)
    }

    /// Scoped mode (`setScopedAgents`): only the servers whose methods a bot token may call, in a data folder that
    /// holds the bot's token and never the operator's. A bot's connectors, routines, workflows, management and
    /// computer control are left out, since the host would refuse them.
    async fn scoped_mcp_servers(&self, cfg: &BotConfig, exe: &Path, port: u16, memory: bool) -> Result<Value> {
        if cfg.plain {
            return Ok(json!([]));
        }
        // Folder, token file and rename are blocking file work.
        let (hub, id) = (self.hub.clone(), self.cfg.id.clone());
        let home = tokio::task::spawn_blocking(move || crate::api::agent_scope::home_for(&hub, &id))
            .await
            .context("the token folder task failed")??;
        // `chat`, `team` and `memory` (when the bot's settings have it on), as the bot's chat has them.
        let servers: Vec<Value> = ["chat", "team", "memory"]
            .into_iter()
            .filter(|name| *name != "memory" || memory)
            .map(|name| {
                let mut args = vec![name, "--bot", &self.cfg.id];
                if name == "chat" && cfg.lead && !cfg.is_thread() {
                    args.push("--lead");
                }
                crate::mcp::acp_server_in(name, exe, &args, port, &home)
            })
            .collect();
        Ok(json!(servers))
    }

    /// Starts the agent one way: resolved first (a registry build can download), with the harness's own memory set
    /// for the bot.
    async fn start_candidate(
        &self,
        candidate: Candidate,
        mut env: Vec<(String, String)>,
        budget: Duration,
        sandbox: Option<&codync_sandbox::Policy>,
        progress: impl Fn(&str),
    ) -> Result<Conn> {
        let (mut cmd, server) = resolve_candidate(&self.cfg, candidate, &env, progress).await?;
        // The bot's mode and this turn's ceiling are checked again before every turn.
        let turbo = add_turbo_flag(&self.cfg, self.hub.ceilings.access(&self.cfg.id), server, &mut cmd);
        // The agent's official trust flag, only for a folder the user trusted on its card, and never on a command
        // the user set (it is theirs as it is).
        if server != codync_agent::backends::Server::Custom
            && crate::agent::folder_trust::trusts(&self.hub.store, &self.cfg)
        {
            codync_agent::trust::add_flag(&self.cfg.backend, &mut cmd);
        }
        let mut command = [cmd.acp()];
        // A user-scope `codync` network server the agent loads knows it serves a bot.
        env.push((crate::mcp::BOT_ENV.into(), self.cfg.id.clone()));
        self.hub.set_runtime(&self.id(), |r| r.activity = "Starting agent…".into());
        own_memory::apply(&self.cfg, &mut env, &mut command).await;
        own_servers::apply(&self.cfg, &self.cfg.cwd, &mut env, &mut command).await?;
        crate::agent::session_messaging::apply(&self.cfg, &mut env).await?;
        crate::agent::warming::apply(&self.hub, &self.cfg, &mut env).await;
        crate::agent::idle_compaction::apply(&self.hub, &self.cfg, &mut env).await;
        // The agent's own line, not the sandbox's helper in front of it: what Turbo and dev servers are read off.
        let agent_line = command[0].clone();
        if let Some(policy) = sandbox {
            let exe = std::env::current_exe()?;
            command[0] = crate::sandbox::wrap_command(&exe, &command[0], policy, &mut env)?;
        }
        let background = if self.cfg.is_thread() { Background::Reported } else { Background::OwnTurns };
        let started =
            start_agent(&self.cfg.backend, server, &command[0], &self.cfg.cwd, &env, budget, background).await;
        let mut conn = turbo_launched(&self.hub, analytics::TurboWork::Bot, turbo, started).inspect_err(|e| {
            tracing::info!(command = command[0].as_str(), error = format!("{e:#}"), "agent failed to start");
        })?;
        conn.command.clone_from(&agent_line);
        // Read off the agent's own line: a sandbox's helper quotes it, or (Windows) carries it apart.
        conn.trusted = codync_agent::trust::in_command(&agent_line);
        self.hub.dev_servers.agent_started(&self.cfg, &conn.acp, &agent_line);
        crate::agent::shim::started(&self.hub, &self.cfg.backend, &conn.acp);
        Ok(conn)
    }

    /// `ensure_session` for the turn: a workflow step's or a routine run's setup must end by its time limit, and setup cut short
    /// mustn't leave the agent opening a session the host never learns of.
    pub(super) async fn ensure_turn_session(&mut self, slot: Option<&str>) -> Result<()> {
        let Some(deadline) = self.routine_deadline else { return self.ensure_session(slot).await };
        let setup = tokio::time::timeout_at(deadline.into(), self.ensure_session(slot)).await;
        if setup.is_err() {
            self.drop_unanswered().await;
        }
        setup.map_err(|_| anyhow::Error::new(SetupTimedOut))?
    }

    /// Makes sure the agent runs and `slot`'s session (main, or a workflow step's) is live;
    /// sets `turn_session`.
    async fn ensure_session(&mut self, slot: Option<&str>) -> Result<()> {
        let profile = self.cfg.login_profile.as_deref();
        if !self.cfg.connectors.is_empty()
            || crate::agent::auth::launch_reads_vault(&self.hub.store, &self.cfg.backend, profile)?
        {
            crate::market::vault::unlock(self.hub.clone()).await?;
        }
        // A stale process starts again and resumes its session. One that can't resume keeps its process and session:
        // its next new session gets the new tools.
        let stale = std::mem::take(&mut self.restart_before_turn);
        let when_free = self.restart_when_free.take();
        if let Some(conn) =
            self.conn.as_ref().filter(|c| (stale || when_free.is_some()) && c.sessions.reopen().is_some())
        {
            if !stale && (self.runs_in_background() || background_work::background_work(&conn.acp).await) {
                self.restart_when_free = when_free;
            } else {
                self.kill_agent().await;
            }
        }
        // A plan thread runs only in the OS sandbox: one it can't hold here (an agent switched to, another computer's
        // thread, a sandbox gone) gets no turn, nor does a bot whose user turned it on. An outside app's thread below
        // Allow runs in it where it can hold it (else its Auto turns run at Ask: `work::ceiling_of`). An agent that
        // started otherwise (the setting changed, or its shim kept it through an update) stops first.
        let sandbox = crate::sandbox::Profile::of_in(&self.hub.store, &self.cfg);
        let under = crate::sandbox::started_under(&self.hub.store, &self.cfg, sandbox);
        // The agent the turn settled on (a fallback's) may not be the one its ceiling was set for.
        self.hold_turn();
        self.tell_held();
        if self.conn.as_ref().is_some_and(|c| c.under != under) {
            self.kill_agent().await;
        }
        // The user trusted the folder since the agent started without its trust flag: it starts again with it.
        if self.conn.as_ref().is_some_and(|c| !c.trusted && !has_own_command(&self.cfg))
            && crate::agent::folder_trust::trusts(&self.hub.store, &self.cfg)
        {
            self.kill_agent().await;
        }
        if self.cfg.plan {
            let (backend, at) = (&self.cfg.backend, crate::chat::work::plan::At::Turn);
            let folder = Path::new(&self.cfg.cwd);
            crate::chat::work::plan::available(&self.hub, backend, self.cfg.login_profile.as_deref(), folder, at)?;
        }
        // Read before the servers are made: a change in between only makes the record older than the servers, which
        // the next host treats as a changed mode.
        let scope = crate::api::agent_scope::scope_of(&self.hub.store)
            .inspect_err(|e| tracing::warn!(error = format!("{e:#}"), "couldn't read the scoped mode"))
            .unwrap_or_else(|_| crate::api::agent_scope::UNKNOWN.to_owned());
        let scoped = scope.starts_with("on:");
        let mut servers = self.mcp_servers().await?;
        let opens = !self.session_for(slot).is_some_and(|sid| self.holds(&sid));
        self.add_project_servers(&mut servers, opens).await;
        // A reopen while the session's cache holds sends the servers it opened with; a restart it is due for (its
        // tools changed: `restart_before_turn`) sends them as they are now.
        let exe = opened_servers::own_exe();
        // A server it opened with that is gone now (a connector paused or turned off) changes its tool list anyway:
        // the cache can't hold, so it opens with the current set, which its record then becomes.
        let kept = if stale {
            None
        } else {
            self.kept_servers(slot).filter(|opened| opened_servers::all_in(&servers, opened))
        };
        if let Some(opened) = &kept {
            opened_servers::keep(&mut servers, opened, &exe);
        }
        let mut sent = opened_servers::of(&servers, &exe);
        let as_now = servers.clone();
        self.sandbox_servers(sandbox, scoped, &mut servers);
        // pi gets its servers when it starts (`codync_agent::pi`), so they take pi's names before that.
        let pi = self.cfg.backend == "pi";
        let mut renamed =
            if pi { self.avoid_clashes(mcp_names::Agent::Pi, &mut servers).await } else { Renamed::new() };
        let kept_running = self.conn.is_some();
        if !kept_running {
            let (hub, id) = (self.hub.clone(), self.cfg.id.clone());
            let progress = move |msg: &str| {
                let msg = msg.to_owned();
                hub.set_runtime(&id, |r| r.activity = msg);
            };
            let mut candidates = launch_commands(&self.cfg).await?;
            // A workflow can choose another harness, including on fallback. Never
            // let an unattended script install it on this computer.
            if crate::workflows::worker::private(&self.cfg.id) {
                candidates.candidates = crate::agent::auth::on_computer(candidates.candidates).await;
                anyhow::ensure!(!candidates.candidates.is_empty(), "workflow agent is not installed");
            }
            // Keys saved from an "environment variable" sign-in, and what the harness needs to start.
            let profile = self.cfg.login_profile.as_deref();
            let on_profile = crate::agent::login_profiles::prepare(&self.hub, &self.cfg.backend, profile).await?;
            let (mut env, grants) = crate::agent::auth::launch_env(&self.hub.store, &self.cfg.backend, profile)?;
            if self.cfg.backend == "codex" && !env.iter().any(|(k, _)| k == codync_agent::native::codex::CODEX_CONFIG) {
                env.push((codync_agent::native::codex::CODEX_CONFIG.into(), codex_config(&self.cfg).to_string()));
            }
            if pi {
                let dir = crate::service::data_dir().join("pi");
                env.extend(codync_agent::pi::env(dir, crate::agent::APP, &servers, PI_CALL_TIMEOUT).await?);
            }
            let ready = match sandbox {
                crate::sandbox::Profile::Off => None,
                profile => Some(
                    crate::sandbox::ready(
                        &self.hub,
                        profile,
                        &self.cfg,
                        &mut env,
                        crate::chat::work::plan::copied_from(&self.hub.store, &self.cfg).as_deref(),
                        &self.network,
                    )
                    .await?,
                ),
            };
            let policy = ready.as_ref().map(|r| &r.policy);
            let mut conn = start_first(&self.hub, &self.cfg, candidates, &env, |candidate, env, fallback_left| {
                // A local CLI too old for ACP just hangs; don't make the user wait long before the fallback.
                let budget = Duration::from_secs(if fallback_left { 20 } else { 180 });
                self.start_candidate(candidate, env, budget, policy, &progress)
            })
            .await?;
            if policy.is_some() {
                analytics::sandbox_started(&self.hub, sandbox, &self.cfg.backend);
            }
            if let Some(ready) = ready {
                conn.locks = Some(ready.locks);
                conn.proxy = ready.proxy;
            }
            conn.under = under;
            grants.held_by(&conn.acp);
            conn.on_profile = on_profile;
            conn.scope = Some(scope);
            conn.codex_home =
                env.iter().find(|(key, home)| key == "CODEX_HOME" && !home.is_empty()).map(|(_, home)| home.clone());
            self.conn = Some(conn);
            // A new process reads the bot's settings as they are now.
            self.settings_waiting = false;
        }
        self.note_agents_own_size().await;
        if self.conn.as_ref().is_some_and(|c| c.adapter() == Adapter::Codex) {
            renamed = self.avoid_clashes(mcp_names::Agent::Codex, &mut servers).await;
        }
        // An agent on its own gets no system prompt of Codync's, and `compose` adds no first-message one.
        let instructions = if self.cfg.plain {
            Instructions::FirstMessage
        } else {
            self.conn.as_ref().map_or(Instructions::FirstMessage, Conn::instructions)
        };
        let current = self.session_for(slot);
        // Taken on every path, so a move left over (no session to reopen, a failed reopen) never forces a later one.
        let moved = std::mem::take(&mut self.model_moved);
        let Some(conn) = self.conn.as_ref() else { return Err(super::StartFailure::not_running()) };
        if let Some(sid) = current {
            // A session the agent holds is never loaded again for new instructions (`compose` sends them): Claude's
            // adapter would stop its process first, and what that runs in the background with it.
            if conn.loaded.contains_key(&sid) {
                if !self.servers_dropped().await {
                    self.turn_session = Some(sid);
                    return Ok(());
                }
                self.retire(Retired::ServersLost).await;
                return Box::pin(self.ensure_session(slot)).await;
            }
            let Some(reopen) = conn.sessions.reopen() else {
                tracing::info!(bot = %self.cfg.id, "the agent can't resume sessions; starting a fresh one");
                self.set_session(slot, None);
                return Box::pin(self.ensure_session(slot)).await;
            };
            // Work still listed as running means this load ends it: the bug `reloaded` tracks.
            for task in self.hub.runtime(&self.cfg.id).background {
                self.capture(task.kind, "reloaded");
            }
            self.hub.set_runtime(&self.cfg.id, |r| r.activity = "Resuming session…".into());
            // Claude gets the instructions as they are now as the loaded session's system prompt.
            let snapshot = match instructions {
                Instructions::ClaudeMeta => Some(self.snapshot(&sid).await?),
                _ => None,
            };
            let mut params = self.session_params(&servers, Some(&sid));
            if let Some(s) = &snapshot {
                params["_meta"] = claude_meta(&self.cfg, self.in_sandbox(), &s.system, self.raised_size(&sid));
            }
            if instructions == Instructions::SystemPrompt {
                params["systemPrompt"] = system_prompt(&self.snapshot(&sid).await?.system);
            }
            let res = self.session_request(reopen.method(), params).await;
            let may_drop = self.may_drop_model(moved);
            let mut picked = model_refused::Picked::Own;
            let Some(conn) = self.conn.as_mut() else { return res.map(drop) };
            let not_history = drop_replay(conn);
            match res {
                Ok(res) => {
                    // A resumed session can come back on the agent's last-used model (Cursor
                    // keeps one for all its sessions), so the bot's own is set again; and after the chain moved it to
                    // another model, that one, even when the answer lists none.
                    let res = if res.get("configOptions").is_some() || res.get("models").is_some() || moved {
                        match model_refused::select_or_default(&conn.acp, &res, &sid, &self.cfg, may_drop).await {
                            Ok((selected, how)) => {
                                picked = how;
                                selected
                            }
                            Err(error) => {
                                // The agent now holds a session the host doesn't track, and `session/resume` refuses
                                // one it holds. Stopped, it takes the session again on the next message.
                                if reopen == acp::Reopen::Resume || moved {
                                    self.kill_agent().await;
                                }
                                if moved {
                                    // It can't switch this session's model: a new one on it, told the conversation so
                                    // far (the handoff `change_model` owes).
                                    tracing::info!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't move the session to the chain's next model; starting fresh");
                                    self.set_session(slot, None);
                                    return Box::pin(self.ensure_session(slot)).await;
                                }
                                return Err(error);
                            }
                        }
                    } else {
                        res
                    };
                    // Loaded again in the same process (a new opening) is no use of it: its idle clock goes on.
                    conn.loaded.entry(sid.clone()).or_insert_with(Instant::now);
                    conn.renamed.insert(sid.clone(), renamed);
                    watch_servers(conn).await;
                    self.note_options(&sid, &res, Listing::Session);
                    for update in &not_history {
                        self.on_session_wide(update).await;
                    }
                    if kept.is_none() {
                        self.opened_with(&sid, &sent);
                    }
                    if let Some(s) = snapshot {
                        // Its system prompt names the bot and holds memory as rendered, and the conversation keeps
                        // what it heard since: neither goes back to what that prompt says.
                        context::mark_applied(&self.hub.store, self.cfg.owner(), &s)?;
                        if memory::reopened(&self.hub.store, self.cfg.owner(), &sid, &s.memory)? {
                            analytics::memory_notice(&self.hub, memory::Notice::Held);
                        }
                    }
                    self.relay.must_reopen = None;
                    self.turn_session = Some(sid);
                    self.settle_picked(picked);
                    return Ok(());
                }
                Err(e) => {
                    for update in &not_history {
                        self.on_session_wide(update).await;
                    }
                    if kept.is_some() {
                        // A new session opens with the servers as they are now: try the reopen once more with them.
                        tracing::warn!(bot = %self.cfg.id, method = reopen.method(), error = format!("{e:#}"), "couldn't reopen the session with the servers it opened with; trying the current ones");
                        opened_servers::forget(&self.hub.store, &self.cfg.id);
                        return Box::pin(self.ensure_session(slot)).await;
                    }
                    // Started again for this message alone: the user would lose the conversation without a word.
                    if self.relay.must_reopen.as_ref() == Some(&sid) {
                        return Err(e.context("couldn't reopen the conversation after starting the agent again"));
                    }
                    tracing::warn!(bot = %self.cfg.id, method = reopen.method(), error = format!("{e:#}"), "couldn't reopen the session; starting fresh");
                }
            }
        }
        if slot.is_none() {
            crate::chat::work::began(&self.hub, &self.cfg);
        }
        let start = if slot.is_none() { self.conversation_start() } else { None };
        let source = start.as_ref().and_then(|(_, _, source)| source.as_deref());
        // A fork keeps its source's instructions to the byte (Claude Code keeps the system prompt a session recorded
        // anyway, and any other text reads none of the copied history from the prompt cache); where it now is reaches
        // it as a message after that history (`fork_note`).
        let (revision, system) = {
            let (hub, cfg, source) = (self.hub.clone(), self.cfg.clone(), source.map(str::to_owned));
            tokio::task::spawn_blocking(move || {
                let kept = source.and_then(|source| context::system_of(&hub.store, cfg.owner(), &source));
                (
                    memory::current_revision(&hub.store, cfg.owner()),
                    kept.unwrap_or_else(|| context::render(&hub.store, &cfg)),
                )
            })
            .await?
        };
        if let Some(source) = source
            && let Some(mut theirs) = self.source_servers(&self.fork_home(), source, &as_now)
        {
            sent = opened_servers::of(&theirs, &exe);
            self.sandbox_servers(sandbox, scoped, &mut theirs);
            if self.conn.as_ref().is_some_and(|c| c.adapter() == Adapter::Codex) {
                renamed = self.avoid_clashes(mcp_names::Agent::Codex, &mut theirs).await;
            }
            servers = theirs;
        }
        let mut params = self.session_params(&servers, source);
        self.instruct(&mut params, instructions, &system);
        let method = if source.is_some() { "session/fork" } else { "session/new" };
        if source.is_some() {
            self.hub.set_runtime(&self.cfg.id, |r| r.activity = "Resuming session…".into());
        }
        let res = match self.session_request(method, params).await {
            Err(error) if source.is_some() => {
                tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't fork the chat's session; starting fresh");
                self.fork_failed = true;
                // One that timed out stopped the agent: this starts it again.
                return Box::pin(self.ensure_session(slot)).await;
            }
            Err(error) if kept_running && self.broke_while_kept(&error).await => {
                tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "the kept agent refused a new session; starting it again");
                self.retire(Retired::SessionRefused).await;
                return Box::pin(self.ensure_session(slot)).await;
            }
            res => res?,
        };
        // A fork may replay the history it copied, as a reopened session does.
        let not_history = match self.conn.as_mut() {
            Some(conn) if source.is_some() => drop_replay(conn),
            _ => Vec::new(),
        };
        let sid = self.adopt_opened(&res, slot, renamed).await?;
        self.opened_with(&sid, &sent);
        for update in &not_history {
            self.on_session_wide(update).await;
        }
        let copied = match source {
            Some(source) => context::fork(&self.hub.store, self.cfg.owner(), source, &sid)?,
            None => None,
        };
        if copied.is_none() {
            context::adopt(&self.hub.store, &self.cfg, &sid, system, revision)?;
        }
        if let Some((kind, start, _)) = start {
            self.conversation_started(&sid, kind, start);
        }
        Ok(())
    }

    /// Whether the agent, kept running since an earlier turn, broke meanwhile (its files gone from under it): it refused
    /// a new session with an internal error it says nothing about, and starting it again may mend that. Not where that
    /// ends work it runs, or the bot's chat in an agent that can't reopen it.
    async fn broke_while_kept(&self, error: &anyhow::Error) -> bool {
        let Some(conn) = &self.conn else { return false };
        let unexplained = acp::may_end_session(error)
            && crate::agent::fallback::reason::of(error).is_none()
            && !acp::needs_sign_in(error);
        let loses_chat = conn.sessions.reopen().is_none()
            && self.session_id.as_ref().is_some_and(|sid| conn.loaded.contains_key(sid));
        unexplained && !loses_chat && !self.runs_in_background() && !background_work::background_work(&conn.acp).await
    }

    /// Says in the chat that what holds this bot's agent changed since its last turn: never swapped in silence. A
    /// conversation that starts under Codync's sandbox isn't told, as the user set it so; one that starts under the
    /// agent's own instead of it is.
    fn tell_held(&self) {
        use crate::sandbox::Held;
        let (store, key) = (&self.hub.store, format!("sandbox-held:{}", self.cfg.id));
        let now = crate::sandbox::held(store, &self.cfg);
        let before = store.kv_get_json::<Held>(&key);
        let started = before.is_none() && self.session_id.is_none();
        if before.unwrap_or(Held::Off) == now {
            return;
        }
        if let Err(error) = store.kv_set_json(&key, &now) {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't store what holds the agent");
        }
        let agent = crate::agent::fallback::name(&self.cfg.backend);
        let text = match now {
            Held::Codync if started => return,
            Held::Codync => "Now in the Codync sandbox: the agent can change only this bot's folder, its projects and \
                             the folders you added. It started again for this message."
                .to_owned(),
            Held::Agent => format!(
                "{agent}'s own sandbox is on, so this bot uses it instead of the Codync sandbox. It usually holds only \
                 the commands {agent} runs, not its edit tools. Turn it off to go back to the Codync sandbox."
            ),
            Held::Off => "No longer in a sandbox: the agent started again outside it for this message.".to_owned(),
        };
        analytics::sandbox_held_changed(&self.hub, &self.cfg.backend, now);
        self.notice_data(json!({"text": text, "style": super::NoticeStyle::Info, "sandbox": now}));
        self.hub.emit_bot(self.cfg.owner());
    }

    /// Whether the agent's process runs in Codync's OS sandbox.
    fn in_sandbox(&self) -> bool {
        self.conn.as_ref().is_some_and(Conn::sandboxed)
    }

    /// Puts the bot's instructions in a session request's `params`, for an agent that takes them there.
    fn instruct(&self, params: &mut Value, instructions: Instructions, system: &str) {
        match instructions {
            Instructions::ClaudeMeta => {
                params["_meta"] = claude_meta(&self.cfg, self.in_sandbox(), system, None);
            }
            Instructions::SystemPrompt => params["systemPrompt"] = system_prompt(system),
            Instructions::FirstMessage => {}
        }
    }

    /// Takes the session the agent just opened (`res`: its answer to `session/new` or `session/fork`) as `slot`'s
    /// and this turn's: on the bot's model, with its options noted. Its id.
    async fn adopt_opened(&mut self, res: &Value, slot: Option<&str>, renamed: Renamed) -> Result<String> {
        let may_drop = self.may_drop_model(false);
        let Some(conn) = self.conn.as_mut() else { return Err(super::StartFailure::not_running()) };
        let sid = res["sessionId"].as_str().ok_or_else(super::StartFailure::no_session)?.to_owned();
        conn.loaded.insert(sid.clone(), Instant::now());
        conn.renamed.insert(sid.clone(), renamed);
        watch_servers(conn).await;
        self.unfiled.opened(conn.adapter(), &sid);
        let (options, picked) = model_refused::select_or_default(&conn.acp, res, &sid, &self.cfg, may_drop).await?;
        self.note_options(&sid, &options, Listing::Session);
        self.settle_picked(picked);
        self.set_session(slot, Some(&sid));
        self.session_fresh = true;
        self.turn_session = Some(sid.clone());
        Ok(sid)
    }

    /// A session request the agent doesn't answer in time stops the agent: a hung one
    /// would otherwise hold the bot, and its Stop, forever.
    pub(super) async fn session_request(&mut self, method: &str, mut params: Value) -> Result<Value> {
        if let Some(step) = &self.active_workflow
            && acp::opens_session(method)
        {
            let profile = crate::workflows::worker::profile(&self.hub.store, step, &self.cfg.id)?;
            if self.conn.as_ref().is_some_and(|c| c.adapter() == Adapter::Claude) {
                if let Some(profile) = profile {
                    profile.claude(&mut params)?;
                }
                if let Some(schema) = crate::workflows::output_schema(&self.hub, step)? {
                    params["_meta"]["claudeCode"]["options"]["outputSchema"] = schema;
                }
            } else if let Some(profile) = profile {
                profile.portable()?;
            }
        }
        let conn = self.conn.as_mut().ok_or_else(super::StartFailure::not_running)?;
        conn.opening = acp::opens_session(method);
        let answered = tokio::time::timeout(SESSION_TIMEOUT, conn.acp.request(method, params)).await;
        conn.opening = false;
        if let Ok(result) = answered {
            // Cursor's refusal of a folder it doesn't trust comes as `session/new`'s error answer.
            return result.map_err(codync_agent::trust::typed);
        }
        self.kill_agent().await;
        let message = format!("the agent didn't answer {method} within {}s", SESSION_TIMEOUT.as_secs());
        Err(acp::Failure::error(acp::FailureKind::Timeout, message))
    }

    /// A time limit cut a session request short. An agent that can resume stops, so a session it might
    /// still open goes with its process; one that can't keeps running rather than lose the sessions it has.
    async fn drop_unanswered(&mut self) {
        let Some(conn) = self.conn.as_mut() else { return };
        if !std::mem::take(&mut conn.opening) {
            return;
        }
        if conn.sessions.reopen().is_none() {
            // ponytail: that session lasts until the agent next stops; keep the cut-short request's Answer past the
            // time limit and session/close the id it returns, if that ever matters.
            tracing::warn!(bot = %self.cfg.id, "a session request was cut short; the agent can't resume, so it keeps running");
            return;
        }
        self.kill_agent().await;
    }

    /// Drops the main ACP session so the next turn starts a fresh one.
    pub(super) fn forget_session(&mut self) {
        self.set_session(None, None);
    }

    /// The *New session* divider in the bot's own chat: what is above it stays in sight but no agent hears it. In the
    /// turn the chat is on, not the later ones its queued messages hold.
    pub(super) fn new_session_line(&self) {
        let bot = &self.base.id;
        let data = json!({"text": "New session", "newSession": true});
        if self.hub.add_entry(&Lane::main(bot), EntryKind::Notice, self.hub.store.live_turn(bot), &data).is_none() {
            tracing::warn!(bot = %bot, "couldn't add the new session divider");
        }
    }

    /// Whether the agent dropped Codync's MCP servers from its sessions (OpenCode 2.x once it has been idle a while,
    /// #508), so it must start again to get them back: loading a session again in the same process doesn't, OpenCode
    /// registers a session's servers once. Not while stopping it would end work it runs detached: the next turn looks
    /// again.
    async fn servers_dropped(&self) -> bool {
        let Some(conn) = &self.conn else { return false };
        if conn.servers != ServerWatch::Seen || background_work::codync_servers_run(&conn.acp).await {
            return false;
        }
        if background_work::holds_restart(&conn.acp).await {
            tracing::warn!(bot = %self.cfg.id, "the agent dropped Codync's MCP servers; keeping it for the work it runs detached");
            return false;
        }
        true
    }
}

/// Whether a session of `cfg` gets Codync's built-in server `name`: `bots_own` for the bot's own routines, `composio`
/// when the bot has its connector on, `memory` whether Codync's memory is on.
fn gets_server(name: &str, cfg: &BotConfig, bots_own: bool, composio: bool, memory: impl FnOnce() -> bool) -> bool {
    if cfg.plain {
        return name == "composio" && composio;
    }
    match name {
        "routines" => bots_own,
        "manage" => cfg.manage_team,
        "computer" => cfg.computer,
        "browser" => cfg.browser,
        "composio" => composio,
        "memory" => memory(),
        _ => true,
    }
}

/// Marks Codync's MCP servers seen once a session opened with them shows them under the agent (`ServerWatch`).
async fn watch_servers(conn: &mut Conn) {
    if conn.servers == ServerWatch::Unseen && background_work::codync_servers_run(&conn.acp).await {
        conn.servers = ServerWatch::Seen;
    }
}

/// How long opening a session (`session/new`, `session/load`, `session/resume`, `session/fork`) may take.
const SESSION_TIMEOUT: Duration = Duration::from_mins(3);

/// An agent replays a session's history as `session/update` before it answers a reopen or a fork: drops it, and
/// refuses the requests in it. What isn't history ([`not_history`]) is returned for `on_session_wide`.
fn drop_replay(conn: &mut Conn) -> Vec<Update> {
    let mut kept = Vec::new();
    while let Ok(inc) = conn.rx.try_recv() {
        // A request in it is refused as it drops.
        if let Incoming::Update(update) = inc
            && not_history(&update.event)
        {
            kept.push(update);
        }
    }
    kept
}

/// What an agent says during a reopen that is about now: its commands, and background work ending (the process the
/// session ran in stops first). Never work starting or going on, which the history could bring back from the dead.
fn not_history(event: &Event) -> bool {
    matches!(event, Event::Commands(_) | Event::Task(Task { change: TaskChange::Ended(_), .. }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_one_off_only_gets_the_enabled_app_connector_among_builtin_servers() {
        let mut cfg: BotConfig =
            serde_json::from_value(json!({"id":"thread-workflow-step","name":"Worker","backend":"claude"})).unwrap();
        cfg.plain = true;
        for enabled in [false, true] {
            let names: Vec<_> = crate::mcp::BUILTIN_SERVERS
                .into_iter()
                .filter(|name| gets_server(name, &cfg, true, enabled, || true))
                .collect();
            assert_eq!(names, if enabled { vec!["composio"] } else { vec![] });
        }
    }

    /// A thread in a worktree is never given the main checkout as a folder its agent may edit (#803).
    #[test]
    fn only_sessions_in_the_bots_own_folder_get_its_projects() {
        let cfg = |id: &str, thread_of: Option<&str>| -> BotConfig {
            serde_json::from_value(json!({"id": id, "name": "B", "backend": "claude", "threadOf": thread_of}))
                .expect("valid bot")
        };
        assert!(in_own_folder(&cfg("b1", None)), "the bot's chat");
        assert!(in_own_folder(&cfg("groupchat-g1.b1", Some("b1"))), "its chat in a group or conversation");
        assert!(!in_own_folder(&cfg("thread-t1", Some("b1"))), "a task's thread");
        assert!(!in_own_folder(&cfg("groupchat-g1.thread-t1", Some("b1"))), "a thread's side in a conversation");
    }

    /// Each reason a project isn't given, one at a time; Claude Code gets it whatever the answer, for its files alone.
    #[test]
    fn a_project_is_withheld_for_one_reason() {
        let agent = |name: &str| {
            let takes = json!({"sessionCapabilities": {"additionalDirectories": {}}});
            Capabilities::from_initialize(&json!({"agentInfo": {"name": name}, "agentCapabilities": takes}))
        };
        let (taking, claude) = (agent("another"), agent(codync_agent::native::claude::agent::NAME));
        let project = std::env::temp_dir().join(format!("codync-withheld-{}", uuid::Uuid::new_v4()));
        assert_eq!(withheld(&project, true, &taking), Some(ProjectWithheld::Missing));
        std::fs::create_dir(&project).expect("the project");
        assert_eq!(withheld(&project, true, &Capabilities::default()), Some(ProjectWithheld::Unsupported));
        assert_eq!(withheld(&project, false, &taking), None, "no agent settings to take");
        std::fs::write(project.join("AGENTS.md"), "x").expect("agent settings");
        assert_eq!(withheld(&project, false, &taking), Some(ProjectWithheld::SettingsOff));
        assert_eq!(withheld(&project, true, &taking), None);
        assert_eq!(withheld(&project, false, &claude), None);
        std::fs::remove_dir_all(project).expect("cleanup");
    }

    #[test]
    fn a_reopen_keeps_background_work_ending_and_nothing_that_would_list_it_again() {
        let said = |update: Value| not_history(&Event::parse(&update));
        assert!(said(json!({"sessionUpdate": "async_task_state_update", "asyncTaskId": "w1", "state": "lost"})));
        let spawned = json!({"sessionUpdate": "async_task_spawned", "asyncTaskId": "w1", "name": "code-change",
            "taskType": "workflow"});
        assert!(!said(spawned));
        assert!(!said(json!({"sessionUpdate": "async_task_progress", "asyncTaskId": "w1"})));
    }
}

/// Whether a thread (a plan thread, or an outside app's thread as `sandbox::app_thread` found it) runs on a grant of
/// its own. An app's thread the sandbox can't hold has none: it is a bot's in scoped mode.
fn holds_grant(plan: bool, app: Option<crate::sandbox::AppThread>) -> bool {
    plan || app.is_some_and(|app| app.own_servers)
}

#[cfg(test)]
mod grant_tests {
    use super::holds_grant;
    use crate::sandbox::{AppThread, Profile};

    #[test]
    fn only_a_thread_that_holds_a_grant_is_left_out_of_scoped_mode() {
        let app = |profile, own_servers, unheld| Some(AppThread { profile, own_servers, unheld });
        assert!(holds_grant(true, None), "a plan thread");
        assert!(holds_grant(false, app(Profile::AppThread, true, false)), "an app's held thread");
        assert!(holds_grant(false, app(Profile::Off, true, false)), "an app's thread with isolation turned off");
        assert!(!holds_grant(false, app(Profile::Off, false, true)), "an app's thread the sandbox can't hold");
        assert!(!holds_grant(false, None), "a bot");
    }
}
