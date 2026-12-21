//! The bot's ACP sessions: starting its agent, new/reopen, workflow steps' sessions.

use super::fast_mode::Listing;
use super::launch::{
    Background, claude_meta, codex_config, has_own_command, launch_commands, resolve_candidate, start_agent,
    start_first, system_prompt,
};
use super::lifecycle::ReopenServerProbe;
use super::model_refused;
use super::{Actor, Adapter, Conn, Instructions, ServerWatch, UnpreparedReopen, background_work, opened_servers};
use crate::agent::own_memory;
use crate::analytics::{self, Retired};
use crate::chat::work::SetupTimedOut;
use crate::chat::{context, memory};
use crate::store::{BotConfig, EntryKind, Lane, run_session_key};
use anyhow::{Result, bail};
use codync_agent::acp::{self, Incoming};
use codync_agent::events::{Event, Task, TaskChange, Update};
use codync_agent::mcp_names::{self, Renamed};
use codync_agent::registry::Candidate;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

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

    /// What every session request carries: the folder and MCP servers, and the memory folders for an agent that
    /// takes folders besides its own.
    fn session_params(&self, servers: &Value, session: Option<&str>) -> Value {
        let mut params = json!({"cwd": self.cfg.cwd, "mcpServers": servers});
        if let Some(sid) = session {
            params["sessionId"] = sid.into();
        }
        if !self.cfg.plain
            && memory::on(&self.base)
            && self.conn.as_ref().is_some_and(|c| c.sessions.additional_directories)
        {
            params["additionalDirectories"] = json!(memory::files::folders(&self.cfg.as_owner()));
        }
        params
    }

    /// What the turn's session calls Codync's MCP servers that it knows by another name.
    pub(super) fn renamed(&self) -> &Renamed {
        static NONE: Renamed = Renamed::new();
        let sid = self.turn_session.as_ref();
        self.conn.as_ref().zip(sid).and_then(|(c, sid)| c.renamed.get(sid)).unwrap_or(&NONE)
    }

    /// A folder saved for the bot's agent (`setAgentEnv`) as `key`, such as where its own config is (`CODEX_HOME`).
    fn saved_env(&self, key: &str) -> Option<std::path::PathBuf> {
        let saved = crate::agent::auth::saved_value(&self.hub.store, &self.cfg.backend, key).unwrap_or_else(|e| {
            tracing::warn!(error = format!("{e:#}"), "couldn't read the agent's saved environment");
            None
        });
        saved.map(Into::into)
    }

    /// ACP connectors, team collaboration, and optional team management and computer control.
    /// A thread or group chat gets its home session's (`Actor::home`).
    pub(super) fn mcp_servers(&self) -> Result<Value> {
        let (cfg, source) = self.home();
        let cfg = &cfg;
        // An agent on its own (`BotConfig::plain`) has its own tools only, and a thread building a workflow its tools.
        if cfg.plain && cfg.workflow.is_none() {
            return Ok(json!([]));
        }
        let Ok(exe) = std::env::current_exe() else {
            tracing::warn!("can't locate codync-host for MCP servers");
            return Ok(json!([]));
        };
        let port = self.hub.port;
        if cfg.plain {
            return Ok(json!([crate::mcp::acp_server("workflows", &exe, &["workflows", "--bot", &cfg.id], port)]));
        }
        // A plan thread and an outside app's thread list these too, as their chat does: in the sandbox they answer with
        // their listing alone (`sandbox::listed_only`), and the token there calls only what its grant allows
        // (`sandbox::Grant::allows`).
        let all = if cfg.connectors.is_empty() { Vec::new() } else { crate::market::connectors(&self.hub.store)? };
        let mut servers: Vec<Value> = all
            .iter()
            .filter(|c| cfg.connectors.contains(&c.id))
            .filter(|c| !crate::market::unavailable::left_out(&self.hub, &cfg.id, c))
            .filter_map(|c| c.acp(&exe, port, &cfg.id))
            .collect();
        let composio = crate::market::composio::enabled_for(&self.hub.store, &cfg.connectors)?;
        // A fork lists its home chat's tools. The host enforces thread and room restrictions on each call.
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
        if cfg.plain { Vec::new() } else { cfg.connectors }
    }

    /// Makes `servers` ready for a session under `sandbox`: Codync's run inside the agent's sandbox, where the data
    /// folder's token is hidden; a connector or a project's server doesn't run there at all, only what it lists.
    /// So too for an outside app's thread whose bot's isolation the user turned off (`AppThread::own_servers`).
    fn sandbox_servers(&self, sandbox: crate::sandbox::Profile, servers: &mut Value) {
        let Ok(exe) = std::env::current_exe() else { return };
        let app =
            !self.cfg.plan && crate::sandbox::app_thread(&self.hub.store, &self.cfg).is_some_and(|app| app.own_servers);
        crate::sandbox::listed_only((sandbox, app), &self.cfg.id, &exe, self.hub.port, servers);
        crate::sandbox::give_token(&self.hub.token, (sandbox, app), &self.cfg, &exe, servers);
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

    /// The servers to keep for a warm reopen, or to summarize the old session with before folding in the new set.
    fn kept_servers(&mut self, slot: Option<&str>) -> Option<Vec<opened_servers::Opened>> {
        let sid = self.session_for(slot)?;
        if self.conn.as_ref().is_some_and(|c| c.loaded.contains_key(&sid))
            || (self.compacting.is_none() && (self.session_cold(&sid) || !self.tools_wait()))
        {
            return None;
        }
        opened_servers::load(&self.hub.store, &self.cfg.id, &sid)
    }

    /// Whether the servers session `sid` opened with differ from the ones it would get now: a connector or project
    /// server that waits for the rebase. A session with no record says nothing.
    pub(super) async fn servers_changed(&self, sid: &str) -> bool {
        let Some(opened) = opened_servers::load(&self.hub.store, &self.cfg.id, sid) else { return false };
        let mut servers = match self.mcp_servers() {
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

    /// The chat's project agent settings (`agent::project_settings`): its folder's links made to match before the
    /// agent starts (`sync`), and the project's `.mcp.json` servers beside Codync's in every session.
    /// A thread or group chat gets its home session's (`Actor::home`), the folder left to the bot's chat to match.
    async fn add_project_servers(&self, servers: &mut Value, sync: bool) {
        let (cfg, _) = self.home();
        if !crate::agent::project_settings::applies(&cfg) {
            return;
        }
        let (hub, sync) = (self.hub.clone(), sync && !self.cfg.is_thread());
        let codync = servers.as_array().cloned().unwrap_or_default();
        let Ok(exe) = std::env::current_exe() else { return };
        let port = self.hub.port;
        let project = tokio::task::spawn_blocking(move || {
            if sync {
                crate::agent::project_settings::sync(&hub, &cfg);
            }
            crate::agent::project_settings::session_servers(&hub.store, &cfg, &codync, &exe, port)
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
        // Turbo is a launch flag on the official CLI only: the registry fallback has no such flag and a custom
        // command is the user's own. The bot's mode and this turn's ceiling are checked again before every turn.
        let turbo_flag =
            server == codync_agent::backends::Server::Cli && super::modes::turbo_process_allowed(&self.cfg, &self.hub);
        if turbo_flag {
            if !cmd.args.is_empty() {
                cmd.args.push(' ');
            }
            cmd.args.push_str(codync_agent::turbo::SKIP_PERMISSIONS);
        }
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
        let conn =
            match start_agent(&self.cfg.backend, server, &command[0], &self.cfg.cwd, &env, budget, background).await {
                Ok(mut conn) => {
                    conn.command.clone_from(&agent_line);
                    // Read off the agent's own line: a sandbox's helper quotes it, or (Windows) carries it apart.
                    conn.trusted = codync_agent::trust::in_command(&agent_line);
                    // Only the flag Codync added is Turbo's: one in the user's own command is theirs to keep.
                    conn.turbo = turbo_flag;
                    if turbo_flag {
                        analytics::turbo_launch(&self.hub, analytics::TurboLaunch::Started);
                    }
                    conn
                }
                Err(e) => {
                    tracing::info!(command = command[0].as_str(), error = format!("{e:#}"), "agent failed to start");
                    if turbo_flag {
                        analytics::turbo_launch(&self.hub, analytics::TurboLaunch::Failed(&e));
                    }
                    return Err(e);
                }
            };
        self.hub.dev_servers.agent_started(&self.cfg, &conn.acp, &agent_line);
        crate::agent::shim::started(&self.hub, &self.cfg.backend, &conn.acp);
        Ok(conn)
    }

    /// `ensure_session` for the turn: a workflow step's or a routine run's setup must end by its time limit, and setup cut short
    /// mustn't leave the agent opening a session the host never learns of.
    pub(super) async fn ensure_turn_session(&mut self, slot: Option<&str>) -> Result<()> {
        self.ensure_turn_session_with_probe(slot, ReopenServerProbe::Live).await
    }

    async fn ensure_turn_session_with_probe(&mut self, slot: Option<&str>, probe: ReopenServerProbe) -> Result<()> {
        // Updates can arrive during setup, before the turn has selected a session.
        self.turn_session = None;
        let deadline = self.routine_deadline;
        // Keep launch and reopen setup off the turn, queue and recovery future frames.
        let setup = Box::pin(self.ensure_session(slot, probe));
        let setup = if let Some(deadline) = deadline {
            tokio::time::timeout_at(deadline.into(), setup)
                .await
                .map_err(|_| anyhow::Error::new(SetupTimedOut))
                .flatten()
        } else {
            setup.await
        };
        if setup.is_err() {
            self.drop_unanswered().await;
            let _ = self.try_retire_unprepared_reopen(probe).await;
        }
        setup
    }

    async fn apply_reopen_updates(&mut self, sid: &str, updates: Vec<Update>) {
        let mut preserved = false;
        for update in updates {
            if other_session_work(&update, sid)
                && let Event::Task(task) = update.event
            {
                preserved |= self.on_task(task, update.session.as_deref()).await;
            } else {
                self.on_session_wide(&update).await;
            }
        }
        if preserved {
            analytics::capture(
                &self.hub,
                analytics::Event::SessionReopenOtherSessionWorkPreserved,
                serde_json::Map::new(),
            );
        }
    }

    /// Makes sure the agent runs and `slot`'s session (main, or a workflow step's) is live;
    /// sets `turn_session`.
    async fn ensure_session(&mut self, slot: Option<&str>, probe: ReopenServerProbe) -> Result<()> {
        let profile = self.cfg.login_profile.as_deref();
        if !self.cfg.connectors.is_empty()
            || crate::agent::auth::launch_reads_vault(&self.hub.store, &self.cfg.backend, profile)?
        {
            crate::market::vault::unlock(self.hub.clone()).await?;
        }
        let reopen_blocker = self.try_retire_unprepared_reopen(probe).await.err();
        let stale = self.restart_before_turn;
        let restart = stale && self.conn.as_ref().is_some_and(|c| c.sessions.reopen().is_some());
        if reopen_blocker.is_none() {
            self.restart_before_turn = false;
            let when_free = std::mem::take(&mut self.restart_when_free);
            if let Some(conn) = self.conn.as_ref().filter(|c| (stale || when_free) && c.sessions.reopen().is_some()) {
                if !stale && (self.runs_in_background() || background_work::background_work(&conn.acp).await) {
                    self.restart_when_free = true;
                } else {
                    self.kill_agent().await;
                }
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
            let folder = std::path::Path::new(&self.cfg.cwd);
            crate::chat::work::plan::available(&self.hub, backend, self.cfg.login_profile.as_deref(), folder, at)?;
        }
        let mut servers = self.mcp_servers()?;
        self.add_project_servers(&mut servers, self.conn.is_none()).await;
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
        self.sandbox_servers(sandbox, &mut servers);
        // pi gets its servers when it starts (`codync_agent::pi`), so they take pi's names before that.
        let pi = self.cfg.backend == "pi";
        let mut renamed =
            if pi { self.avoid_clashes(mcp_names::Agent::Pi, &mut servers).await } else { Renamed::new() };
        if self.conn.is_none() {
            let (hub, id) = (self.hub.clone(), self.cfg.id.clone());
            let progress = move |msg: &str| {
                let msg = msg.to_owned();
                hub.set_runtime(&id, |r| r.activity = msg);
            };
            let candidates = launch_commands(&self.cfg).await?;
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
        let moved = reopen_blocker.is_none() && std::mem::take(&mut self.model_moved);
        let Some(conn) = self.conn.as_ref() else { return Err(super::StartFailure::not_running()) };
        // The agent keeps the open session and its instructions; a reload could stop its background work.
        if let Some(sid) = &current
            && conn.loaded.contains_key(sid)
            && !restart
        {
            if !self.servers_dropped().await {
                self.turn_session = current;
                return Ok(());
            }
            if reopen_blocker.is_none() {
                self.retire(Retired::ServersLost).await;
                return Box::pin(self.ensure_session(slot, probe)).await;
            }
        }
        if let Some(blocker) = reopen_blocker {
            bail!(blocker.message());
        }
        if let Some(sid) = current {
            let Some(reopen) = conn.sessions.reopen() else {
                tracing::info!(bot = %self.cfg.id, "the agent can't resume sessions; starting a fresh one");
                self.set_session(slot, None);
                return Box::pin(self.ensure_session(slot, probe)).await;
            };
            // Work still listed as running means this load ends it: the bug `reloaded` tracks.
            for task in self.hub.runtime(&self.cfg.id).background {
                self.capture(task.task.kind, "reloaded");
            }
            self.hub.set_runtime(&self.cfg.id, |r| r.activity = "Resuming session…".into());
            let snapshot = match instructions {
                Instructions::ClaudeMeta | Instructions::SystemPrompt => Some(self.snapshot(&sid, instructions).await?),
                Instructions::FirstMessage => None,
            };
            let mut params = self.session_params(&servers, Some(&sid));
            let mut skills_repaired = false;
            let reopen_skills = if let Some(s) = &snapshot {
                if instructions == Instructions::SystemPrompt {
                    let (system, skills) = context::standard_reopen_prompt(&self.hub.store, &self.cfg, s);
                    context::mark_standard_reopen_uncertain(&self.hub.store, self.cfg.owner(), s, skills.as_deref())?;
                    skills_repaired = matches!(system, std::borrow::Cow::Owned(_));
                    self.instruct(&mut params, instructions, &system);
                    Some(skills)
                } else {
                    self.instruct(&mut params, instructions, &s.system);
                    None
                }
            } else {
                None
            };
            let res = self.session_request(reopen.method(), params).await;
            let may_drop = self.may_drop_model(moved);
            let mut picked = model_refused::Picked::Own;
            let Some(conn) = self.conn.as_mut() else { return res.map(drop) };
            let live_updates = drop_replay(conn, Some(&sid));
            self.apply_reopen_updates(&sid, live_updates).await;
            match res {
                Ok(res) => {
                    if skills_repaired {
                        analytics::capture(
                            &self.hub,
                            analytics::Event::SessionReopenSkillsRepaired,
                            serde_json::Map::new(),
                        );
                    }
                    let conn = self.conn.as_mut().ok_or_else(super::StartFailure::not_running)?;
                    let last_used = conn.loaded.remove(&sid);
                    conn.unprepared_reopen = Some(UnpreparedReopen::Close(sid.clone()));
                    let as_bot = context::as_bot(&self.cfg, &self.task_source);
                    let delivery = reopen_skills
                        .as_ref()
                        .map(|skills| context::SystemSkillsDelivery::MayDefer(skills.as_deref()))
                        .or_else(|| (!as_bot).then_some(context::SystemSkillsDelivery::Immediate));
                    if let (Some(s), Some(delivery)) = (&snapshot, delivery) {
                        context::system_skills_reopened(&self.hub.store, self.cfg.owner(), s, delivery)?;
                    }
                    let res = if res.get("configOptions").is_some() || res.get("models").is_some() || moved {
                        match model_refused::select_or_default(&conn.acp, &res, &sid, &self.cfg, may_drop).await {
                            Ok((selected, how)) => {
                                picked = how;
                                selected
                            }
                            Err(error) if moved => {
                                if self.try_retire_unprepared_reopen(probe).await.is_err() {
                                    self.model_moved = true;
                                    return Err(error);
                                }
                                tracing::info!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't move the session to the chain's next model; starting fresh");
                                self.set_session(slot, None);
                                return Box::pin(self.ensure_session(slot, probe)).await;
                            }
                            Err(error) => return Err(error),
                        }
                    } else {
                        res
                    };
                    watch_servers(conn).await;
                    if instructions == Instructions::ClaudeMeta
                        && let Some(s) = snapshot
                    {
                        if as_bot {
                            context::mark_applied(&self.hub.store, self.cfg.owner(), &s)?;
                        }
                        if memory::reopened(&self.hub.store, self.cfg.owner(), &sid, &s.memory)? {
                            analytics::memory_notice(&self.hub, memory::Notice::Held);
                        }
                    }
                    self.note_options(&sid, &res, Listing::Session);
                    self.sync_mode(&sid).await?;
                    let conn = self.conn.as_mut().ok_or_else(super::StartFailure::not_running)?;
                    conn.unprepared_reopen = None;
                    conn.loaded.insert(sid.clone(), last_used.unwrap_or_else(Instant::now));
                    conn.renamed.insert(sid.clone(), renamed);
                    if kept.is_none() {
                        self.opened_with(&sid, &sent);
                    }
                    self.turn_session = Some(sid);
                    self.settle_picked(picked);
                    return Ok(());
                }
                Err(e) => {
                    if kept.is_some() {
                        // Try the same session once more with the current servers and any pending model move.
                        tracing::warn!(bot = %self.cfg.id, method = reopen.method(), error = format!("{e:#}"), "couldn't reopen the session with the servers it opened with; trying the current ones");
                        opened_servers::forget_session(&self.hub.store, &self.cfg.id, &sid);
                        self.model_moved |= moved;
                        return Box::pin(self.ensure_session(slot, probe)).await;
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
        let source_snapshot = source.and_then(|sid| context::fork_source(&self.hub.store, self.cfg.owner(), sid));
        // A fork keeps the source's opening; its new role is sent after the copied history.
        let (revision, system, identity) = if let Some(snapshot) = &source_snapshot {
            (snapshot.memory.clone(), snapshot.system.clone(), snapshot.system_identity.clone())
        } else {
            let (hub, cfg) = (self.hub.clone(), self.cfg.clone());
            tokio::task::spawn_blocking(move || {
                let revision = memory::current_revision(&hub.store, cfg.owner());
                let (system, identity) = context::render_with_identity(&hub.store, &cfg);
                (revision, system, identity)
            })
            .await?
        };
        if let Some(source) = source
            && let Some(mut theirs) = self.source_servers(&self.fork_home(), source, &as_now)
        {
            sent = opened_servers::of(&theirs, &exe);
            self.sandbox_servers(sandbox, &mut theirs);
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
                return Box::pin(self.ensure_session(slot, probe)).await;
            }
            res => res?,
        };
        // A fork may replay the history it copied; keep the existing unscoped filter.
        let not_history = match self.conn.as_mut() {
            Some(conn) if source.is_some() => drop_replay(conn, None),
            _ => Vec::new(),
        };
        let sid = self.adopt_opened(&res, slot, renamed).await?;
        self.opened_with(&sid, &sent);
        for update in &not_history {
            self.on_session_wide(update).await;
        }
        if let Some(snapshot) = source_snapshot {
            let store = &self.hub.store;
            let owner = self.cfg.owner();
            let copied = context::fork(store, owner, snapshot, &sid)?;
            if instructions == Instructions::SystemPrompt {
                let skills = Some(identity.skills_brief.as_str());
                context::mark_standard_reopen_uncertain(store, owner, &copied, skills)?;
                context::system_skills_reopened(
                    store,
                    owner,
                    &copied,
                    context::SystemSkillsDelivery::MayDefer(skills),
                )?;
            }
        } else {
            context::adopt(&self.hub.store, &self.cfg, &sid, system, identity, revision)?;
        }
        if let Some((kind, start, _)) = start {
            self.conversation_started(&sid, kind, start);
        }
        Ok(())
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
                params["_meta"] = claude_meta(&self.cfg, self.in_sandbox(), system);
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
    pub(super) async fn session_request(&mut self, method: &str, params: Value) -> Result<Value> {
        let conn = self.conn.as_mut().ok_or_else(super::StartFailure::not_running)?;
        let opens = acp::opens_session(method);
        if opens {
            conn.opening = true;
        }
        let preparing_reopen = matches!(conn.unprepared_reopen, Some(UnpreparedReopen::Close(_)));
        let timeout = if preparing_reopen { REOPEN_SETUP_REQUEST_TIMEOUT } else { SESSION_TIMEOUT };
        let answered = tokio::time::timeout(timeout, conn.acp.request(method, params)).await;
        if opens {
            conn.opening = false;
        }
        if let Ok(result) = answered {
            // Cursor's refusal of a folder it doesn't trust comes as `session/new`'s error answer.
            return result.map_err(codync_agent::trust::typed);
        }
        // An unfinished reopen closes its session before considering whether the agent can stop.
        if !conn.opening && !preparing_reopen {
            self.kill_agent().await;
        }
        let message = format!("the agent didn't answer {method} within {}s", timeout.as_secs());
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
    match name {
        "routines" => bots_own,
        "manage" => cfg.manage_team,
        "computer" => cfg.computer,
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

/// Bounds approval setup on a reopened session even when the turn has no routine deadline.
const REOPEN_SETUP_REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

/// Replay is queued before the answer. Bound the drain so ongoing updates cannot hold session setup open.
fn drop_replay(conn: &mut Conn, reopened: Option<&str>) -> Vec<Update> {
    let mut kept = Vec::new();
    for _ in 0..conn.rx.len() {
        let Ok(inc) = conn.rx.try_recv() else { break };
        // A request in it is refused as it drops.
        if let Incoming::Update(update) = inc
            && (not_history(&update.event) || reopened.is_some_and(|sid| other_session_work(&update, sid)))
        {
            kept.push(update);
        }
    }
    kept
}

/// Commands and task ends still count even when a session is replaying its history.
fn not_history(event: &Event) -> bool {
    matches!(event, Event::Commands(_) | Event::Task(Task { change: TaskChange::Ended(_), .. }))
}

/// Starts and progress can be replay unless explicitly reported by another session.
fn other_session_work(update: &Update, reopened: &str) -> bool {
    matches!(update.event, Event::Task(Task { change: TaskChange::Started { .. } | TaskChange::Progress { .. }, .. }))
        && update.session.as_deref().is_some_and(|sid| !sid.is_empty() && sid != reopened)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    fn task_update(session: Option<&str>, kind: &str, id: &str, fields: Value) -> Update {
        let mut params = json!({});
        params["update"] = fields;
        params["update"]["sessionUpdate"] = kind.into();
        params["update"]["asyncTaskId"] = id.into();
        if let Some(session) = session {
            params["sessionId"] = session.into();
        }
        Update::parse(&params)
    }

    #[cfg(unix)]
    async fn thread_with_agent()
    -> (super::super::test_support::TurboFixture, std::path::PathBuf, tokio::sync::mpsc::UnboundedSender<Incoming>)
    {
        use super::super::test_support::{SID, turbo_cfg, turbo_test_actor};
        use crate::chat::calls::context::tests::hub;
        use codync_network::Access;

        crate::agent::init_runtime();
        let dir = std::env::temp_dir().join(format!("codync-reopen-{}", uuid::Uuid::new_v4()));
        let mut cfg = turbo_cfg("reopen-thread", &dir, Some("owner"), false);
        cfg.mode = None;
        cfg.plain = true;
        let mut fixture = turbo_test_actor(hub(), cfg, &dir, Access::Allow, Some(false)).await;
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let conn = fixture.actor.conn.as_mut().unwrap();
        conn.loaded.insert(SID.into(), Instant::now());
        conn.rx = rx;
        (fixture, dir, tx)
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_failed_shell_server_check_explains_why_an_idle_agent_cannot_reopen() {
        use super::super::{lifecycle::REOPEN_BUSY, test_support::SID};
        use std::sync::Arc;

        let (mut fixture, dir, updates) = thread_with_agent().await;
        let actor = &mut fixture.actor;
        actor.set_session(Some("open"), Some("already-open"));
        let conn = actor.conn.as_mut().unwrap();
        conn.sessions.tasks = true;
        conn.sessions.close = false;
        conn.loaded.remove(SID);
        conn.loaded.insert("already-open".into(), Instant::now());
        conn.unprepared_reopen = Some(UnpreparedReopen::Close(SID.into()));
        let original = conn.acp.clone();
        let failed_probe = ReopenServerProbe::Fixed(Err("private process details"));
        actor.restart_when_free = true;

        let error = actor.ensure_turn_session_with_probe(None, failed_probe).await.unwrap_err();
        assert_eq!(
            error.to_string(),
            "The agent couldn't prepare its session because the shell server check failed. Try again. If it keeps failing, restart the Codync host when it is safe to stop any running work."
        );
        assert!(Arc::ptr_eq(&actor.conn.as_ref().unwrap().acp, &original));
        assert!(actor.conn.as_ref().unwrap().unprepared_reopen.is_some());
        assert!(!actor.runs_in_background());
        assert!(actor.restart_when_free, "don't consume the pending restart while blocked");

        actor.ensure_turn_session_with_probe(Some("open"), failed_probe).await.unwrap();
        assert_eq!(actor.turn_session.as_deref(), Some("already-open"));
        assert!(Arc::ptr_eq(&actor.conn.as_ref().unwrap().acp, &original));
        assert!(actor.restart_when_free, "using a loaded session doesn't consume the pending restart");

        updates
            .send(Incoming::Update(task_update(
                Some("already-open"),
                "async_task_spawned",
                "build",
                json!({"taskType": "shell"}),
            )))
            .unwrap();
        let error = actor.ensure_turn_session_with_probe(None, failed_probe).await.unwrap_err();
        assert_eq!(error.to_string(), REOPEN_BUSY);
        assert!(actor.runs_in_background());

        updates
            .send(Incoming::Update(task_update(
                Some("already-open"),
                "async_task_state_update",
                "build",
                json!({"state": "completed"}),
            )))
            .unwrap();
        actor.ensure_turn_session_with_probe(None, ReopenServerProbe::Fixed(Ok(false))).await.unwrap();
        assert_eq!(actor.turn_session.as_deref(), Some(SID));
        assert!(!actor.runs_in_background());
        assert!(!actor.restart_when_free);
        let conn = actor.conn.as_ref().unwrap();
        assert!(!Arc::ptr_eq(&conn.acp, &original), "the idle guarded agent was retired before reopening");
        assert!(conn.unprepared_reopen.is_none());
        let calls = std::fs::read_to_string(&fixture.log).unwrap();
        assert_eq!(calls.matches(conn.sessions.reopen().unwrap().method()).count(), 1);

        actor.kill_agent().await;
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_sibling_reply_during_reopen_holds_the_agent_without_joining_the_turn() {
        use super::super::test_support::SID;

        let (mut fixture, dir, tx) = thread_with_agent().await;
        let actor = &mut fixture.actor;
        actor.turn = Some(1);
        actor.set_session(Some("step"), Some("workflow"));
        let own_start =
            |session| task_update(session, "async_task_spawned", "claude-turn-1", json!({"taskType": "turn"}));
        let own_end =
            |session| task_update(session, "async_task_state_update", "claude-turn-1", json!({"state": "failed"}));
        tx.send(Incoming::Update(own_start(Some(SID)))).unwrap();

        actor.ensure_turn_session(Some("step")).await.unwrap();
        assert_eq!(actor.turn_session.as_deref(), Some("workflow"));
        assert!(actor.runs_in_background(), "the sibling reply holds the process");
        assert!(actor.agent_turn.is_none(), "the previous turn's session must not join this one");

        actor.on_session_wide(&own_start(None)).await;
        assert!(actor.agent_turn.is_none(), "an unscoped start cannot join a turn");
        actor.on_session_wide(&own_end(Some(SID))).await;
        assert!(actor.runs_in_background(), "the unscoped reply is still running");
        actor.on_session_wide(&own_end(Some(""))).await;
        assert!(!actor.runs_in_background());
        assert!(actor.joined_failure.is_none());

        actor.on_session_wide(&own_start(Some("workflow"))).await;
        actor.on_session_wide(&own_end(Some(SID))).await;
        actor.on_session_wide(&own_end(None)).await;
        assert!(actor.agent_turn.is_some(), "neither end belongs to the workflow, even with the same task ID");
        assert!(actor.joined_failure.is_none());
        actor.on_session_wide(&own_end(Some("workflow"))).await;
        assert!(actor.agent_turn.is_none());
        assert!(actor.joined_failure.is_some(), "a same-session reply still fails the turn it joined");

        actor.kill_agent().await;
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_workflow_reopen_failure_leaves_the_threads_background_task_running() {
        use super::super::lifecycle::REOPEN_BUSY;
        use super::super::test_support::SID;
        use crate::agent::bot::Cmd;
        use crate::chat::calls::context::tests::bot;
        use crate::chat::work;

        let (mut fixture, dir, _updates) = thread_with_agent().await;
        let actor = &mut fixture.actor;
        let hub = actor.hub.clone();
        let thread = actor.cfg.id.clone();
        let owner = actor.cfg.thread_of.clone().unwrap();
        hub.store.save_bot(&bot(&owner, "Owner", dir.to_str().unwrap())).unwrap();
        hub.store.save_bot(&actor.cfg).unwrap();
        work::put_working_for_test(&hub.store, &owner, &thread);
        let mut commands = hub.attach_bot_for_test(&thread);
        let conn = actor.conn.as_mut().unwrap();
        conn.sessions.tasks = true;
        conn.sessions.close = false;
        conn.unprepared_reopen = Some(UnpreparedReopen::Close(SID.into()));
        actor
            .on_session_wide(&task_update(
                Some(SID),
                "async_task_spawned",
                "render",
                json!({"taskType": "workflow", "name": "Render"}),
            ))
            .await;
        assert!(actor.runs_in_background());

        let graph = serde_json::from_value(json!({
            "nodes": [{"id": "check", "kind": "agent", "at": {"x": 0.0, "y": 0.0},
                "fields": {"botId": thread, "task": "Check the result."}}],
            "edges": [],
        }))
        .unwrap();
        let workflow = hub.workflows.create(&hub, "Inspect the result", Some(graph), None, None, None).unwrap();
        let workflow_id = workflow["workflow"]["id"].as_str().unwrap();
        let step = hub.workflows.run_step(&hub, workflow_id, "check", "other-work").unwrap();
        let step_id = step["step"]["id"].as_str().unwrap();
        let cmd = commands.try_recv().unwrap();
        assert!(matches!(&cmd, Cmd::WorkflowStep { step_id: queued } if queued == step_id));

        let (ready, _done) = tokio::sync::mpsc::unbounded_channel();
        actor.on_cmd(cmd, &ready).await;

        let failed = hub.workflows.step(&hub, step_id).unwrap();
        assert_eq!(failed["step"]["status"], "failed");
        assert_eq!(failed["step"]["error"], REOPEN_BUSY);
        assert!(work::thread_works(&hub.store, &owner, &thread));
        assert!(actor.turn.is_none());
        assert!(actor.active_workflow.is_none());
        assert!(actor.routine_deadline.is_none());
        assert!(actor.runs_in_background());
        assert!(hub.runtime(&thread).started_at.is_none());
        actor.kill_agent().await;
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_reopen_counts_only_updates_that_change_tracked_sibling_work() {
        use super::super::test_support::SID;

        let (mut fixture, dir, tx) = thread_with_agent().await;
        let actor = &mut fixture.actor;
        let start = || {
            task_update(
                Some(SID),
                "async_task_spawned",
                "build",
                json!({"taskType": "shell", "description": "working"}),
            )
        };
        actor.on_session_wide(&start()).await;
        let progress = |session, id, description| {
            task_update(session, "async_task_progress", id, json!({"description": description}))
        };

        for (slot, updates) in [
            (
                "no-change",
                vec![
                    progress(Some(SID), "missing", "working"),
                    progress(Some("unrelated"), "build", "wrong"),
                    progress(Some(SID), "build", "working"),
                    start(),
                ],
            ),
            ("changed", vec![progress(Some(SID), "build", "testing"), progress(Some(SID), "build", "linking")]),
        ] {
            actor.set_session(Some(slot), Some(slot));
            for update in updates {
                tx.send(Incoming::Update(update)).unwrap();
            }
            actor.ensure_turn_session(Some(slot)).await.unwrap();
        }

        let background = actor.hub.runtime(&actor.cfg.id).background;
        assert_eq!(background.len(), 1);
        assert_eq!(background[0].task.activity.as_deref(), Some("linking"));
        let events = actor.hub.analytics.take_events();
        assert_eq!(
            events.iter().filter(|event| event["event"] == "session_reopen_other_session_work_preserved").count(),
            1,
        );

        actor.kill_agent().await;
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_reopen_keeps_same_id_background_jobs_in_their_own_sessions() {
        use super::super::test_support::SID;

        let (mut fixture, dir, tx) = thread_with_agent().await;
        let actor = &mut fixture.actor;
        let start =
            |sid, name| task_update(sid, "async_task_spawned", "build", json!({"taskType": "shell", "name": name}));
        let progress =
            |sid, description| task_update(sid, "async_task_progress", "build", json!({"description": description}));
        let end = |sid| task_update(sid, "async_task_state_update", "build", json!({"state": "completed"}));
        let runtime = |actor: &Actor| actor.hub.runtime(&actor.cfg.id);
        let background = |actor: &Actor| runtime(actor).background;
        let owner = actor.cfg.thread_of.as_deref().unwrap();
        crate::chat::work::put_working_for_test(&actor.hub.store, owner, &actor.cfg.id);

        actor.on_incoming(Some(Incoming::Update(start(Some("reopened"), "first")))).await;
        actor.on_incoming(Some(Incoming::Update(start(Some(SID), "second")))).await;
        actor.set_session(Some("step"), Some("reopened"));
        for update in [progress(Some(SID), "testing"), progress(Some("reopened"), "replayed")] {
            tx.send(Incoming::Update(update)).unwrap();
        }
        actor.ensure_turn_session(Some("step")).await.unwrap();
        let jobs = background(actor);
        assert_eq!(jobs.len(), 2);
        assert_eq!(jobs[0].task.activity, None, "sibling progress must not touch the first job");
        assert_eq!(jobs[1].task.activity.as_deref(), Some("testing"));

        assert!(actor.close_session(SID).await);
        for update in [
            start(Some(""), "unscoped retry"),
            progress(None, "unknown"),
            end(Some("")),
            end(Some("unrelated")),
            end(Some(SID)),
            end(Some(SID)),
            progress(Some(""), "still unknown"),
            end(None),
        ] {
            actor.on_incoming(Some(Incoming::Update(update))).await;
        }
        let jobs = background(actor);
        assert_eq!(jobs.len(), 1, "only the sibling's actual end is applied");
        assert_eq!(jobs[0].task.name, "first");
        assert_eq!(jobs[0].task.activity, None);
        assert!(actor.runs_in_background());
        assert!(runtime(actor).pending_report.is_none(), "the last real job has not ended");
        actor.on_incoming(Some(Incoming::Update(end(Some("reopened"))))).await;
        assert!(!actor.runs_in_background());
        assert!(runtime(actor).pending_report.is_some());

        actor.kill_agent().await;
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn background_reports_without_a_session_can_only_update_unscoped_work() {
        let (mut fixture, dir, _) = thread_with_agent().await;
        let actor = &mut fixture.actor;
        let start =
            |sid, name| task_update(sid, "async_task_spawned", "build", json!({"taskType": "shell", "name": name}));
        let progress =
            |sid, description| task_update(sid, "async_task_progress", "build", json!({"description": description}));
        let end = |sid| task_update(sid, "async_task_state_update", "build", json!({"state": "completed"}));
        let background = |actor: &Actor| actor.hub.runtime(&actor.cfg.id).background;
        for update in [
            start(None, "unscoped"),
            start(Some(""), "unscoped retry"),
            progress(Some(""), "working"),
            end(Some("unrelated")),
        ] {
            actor.on_incoming(Some(Incoming::Update(update))).await;
        }
        let jobs = background(actor);
        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs[0].task.name, "unscoped");
        assert_eq!(jobs[0].task.activity.as_deref(), Some("working"));

        for update in [start(Some("sibling"), "scoped"), progress(None, "unknown"), end(Some(""))] {
            actor.on_incoming(Some(Incoming::Update(update))).await;
        }
        let jobs = background(actor);
        assert_eq!(jobs.len(), 2, "the report's origin is ambiguous");
        assert_eq!(jobs[0].task.activity.as_deref(), Some("working"));
        assert_eq!(jobs[1].task.activity, None);
        actor.on_incoming(Some(Incoming::Update(end(Some("sibling"))))).await;
        actor.on_incoming(Some(Incoming::Update(end(None)))).await;
        assert!(!actor.runs_in_background(), "a consistently unscoped job can still end");

        actor.kill_agent().await;
        std::fs::remove_dir_all(dir).unwrap();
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
