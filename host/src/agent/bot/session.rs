//! The bot's ACP sessions: starting its agent, new/reopen, workflow steps' sessions.

use super::fast_mode::Listing;
use super::launch::{
    Background, claude_meta, codex_config, launch_commands, resolve_candidate, select_model, start_agent, start_first,
    system_prompt,
};
use super::{Actor, Adapter, Conn, Instructions, ServerWatch, UnpreparedReopen, background_work};
use crate::agent::own_memory;
use crate::analytics::{self, Retired};
use crate::chat::work::SetupTimedOut;
use crate::chat::{context, memory};
use crate::store::{BotConfig, EntryKind, Lane, run_session_key};
use anyhow::{Context as _, Result, anyhow, bail};
use codync_agent::acp::{self, Incoming};
use codync_agent::events::{Event, Task, TaskChange, Update};
use codync_agent::mcp_names::{self, Renamed};
use codync_agent::readonly;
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
    pub(super) fn mcp_servers(&self) -> Result<Value> {
        // An agent on its own (`BotConfig::plain`) has its own tools only, and a thread building a workflow its tools.
        if self.cfg.plain && self.cfg.workflow.is_none() {
            return Ok(json!([]));
        }
        let Ok(exe) = std::env::current_exe() else {
            tracing::warn!("can't locate codync-host for MCP servers");
            return Ok(json!([]));
        };
        let port = self.hub.port;
        if self.cfg.plain {
            return Ok(json!([crate::mcp::acp_server("workflows", &exe, &["workflows", "--bot", &self.cfg.id], port)]));
        }
        let mut servers: Vec<Value> =
            // A plan thread gets none of the user's connectors: their tools may write elsewhere.
            (if self.cfg.connectors.is_empty() || self.cfg.plan { Vec::new() } else { crate::market::connectors(&self.hub.store)? })
                .iter()
                .filter(|c| self.cfg.connectors.contains(&c.id))
                .filter(|c| !crate::market::unavailable::left_out(&self.hub, &self.cfg.id, c))
                .filter_map(|c| c.acp(&exe, port, &self.cfg.id))
                .collect();
        let composio = crate::market::composio::enabled_for(&self.hub.store, &self.cfg.connectors)?;
        // A thread on the bot's own work or the user's gets neither `routines` nor `team`; a routine's run and a
        // request keep both, as that turn had them in the chat (a run saves its progress, sets follow-ups and may ask a
        // bot; an asked bot runs its own routine, and its `message_bot` is refused with why). The bot's chat in a group
        // is a chat of the bot's: both (there `message_bot` is refused, `work::acting_as`).
        let bots_own = !self.cfg.is_thread() || self.cfg.is_group_chat() || !self.task_source.own();
        // Off beside the harness's own memory, Codync's tools would be a second memory. Read off the bot as saved, as
        // the tools and dreaming are: a fallback agent without that switch changes nothing.
        let memory = || memory::on(&self.base);
        let gets = |name: &str| gets_server(name, &self.cfg, bots_own, composio, memory);
        for name in crate::mcp::BUILTIN_SERVERS.into_iter().filter(|name| gets(name)) {
            // A thread's `memory` server is the thread's too: it reads and writes its bot's memory (`memory::tool_call`),
            // and what it writes is its own turn's.
            let mut args = vec![name, "--bot", &self.cfg.id];
            // A plan thread's `chat` server lists its plan tools; the lead bot's lists `open_plan`.
            if name == "chat" && self.cfg.plan {
                args.push("--plan");
            }
            if name == "chat" && self.cfg.lead && !self.cfg.is_thread() {
                args.push("--lead");
            }
            servers.push(crate::mcp::acp_server(name, &exe, &args, port));
        }
        Ok(Value::Array(servers))
    }

    /// The chat's project agent settings (`agent::project_settings`): its folder's links made to match before the
    /// agent starts, and the project's `.mcp.json` servers beside Codync's in every session.
    async fn add_project_servers(&self, servers: &mut Value) {
        // Nor a project's own servers.
        if self.cfg.plan || !crate::agent::project_settings::applies(&self.cfg) {
            return;
        }
        let (hub, cfg, starting) = (self.hub.clone(), self.cfg.clone(), self.conn.is_none());
        let codync = servers.as_array().cloned().unwrap_or_default();
        let Ok(exe) = std::env::current_exe() else { return };
        let port = self.hub.port;
        let project = tokio::task::spawn_blocking(move || {
            if starting {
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
        let mut command = [cmd.acp()];
        // A user-scope `codync` network server the agent loads knows it serves a bot.
        env.push((crate::mcp::BOT_ENV.into(), self.cfg.id.clone()));
        self.hub.set_runtime(&self.id(), |r| r.activity = "Starting agent…".into());
        own_memory::apply(&self.cfg, &mut env, &mut command).await;
        if let Some(policy) = sandbox {
            let exe = std::env::current_exe()?;
            command[0] = crate::sandbox::wrap_command(&exe, &command[0], policy)?;
        }
        let background = if self.cfg.is_thread() { Background::Reported } else { Background::Unreported };
        let conn =
            match start_agent(&self.cfg.backend, server, &command[0], &self.cfg.cwd, &env, budget, background).await {
                Ok(mut conn) => {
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
        self.hub.dev_servers.agent_started(&self.cfg, &conn.acp, &command[0]);
        crate::agent::shim::started(&self.hub, &self.cfg.backend, &conn.acp);
        Ok(conn)
    }

    /// `ensure_session` for the turn: a workflow step's or a routine run's setup must end by its time limit, and setup cut short
    /// mustn't leave the agent opening a session the host never learns of.
    pub(super) async fn ensure_turn_session(&mut self, slot: Option<&str>) -> Result<()> {
        let setup = if let Some(deadline) = self.routine_deadline {
            tokio::time::timeout_at(deadline.into(), self.ensure_session(slot))
                .await
                .map_err(|_| anyhow::Error::new(SetupTimedOut))
                .flatten()
        } else {
            self.ensure_session(slot).await
        };
        if setup.is_err() {
            self.drop_unanswered().await;
            self.retire_unprepared_reopen().await;
        }
        setup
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
        let reopen_still_held = !self.retire_unprepared_reopen().await;
        let restart = self.restart_before_turn && self.conn.as_ref().is_some_and(|c| c.sessions.reopen().is_some());
        if !reopen_still_held {
            let stale = std::mem::take(&mut self.restart_before_turn);
            let adopted = std::mem::take(&mut self.restart_when_free);
            if let Some(conn) = self.conn.as_ref().filter(|c| (stale || adopted) && c.sessions.reopen().is_some()) {
                if !stale && (self.runs_in_background() || background_work::background_work(&conn.acp).await) {
                    self.restart_when_free = true;
                } else {
                    self.kill_agent().await;
                }
            }
        }
        // A plan thread's agent runs in the OS sandbox exactly when this computer has one: one that started otherwise
        // (kept by its shim through an update, or before the sandbox could run) starts again.
        let sandbox = crate::sandbox::Profile::of(&self.cfg);
        if self.cfg.plan
            && self.conn.as_ref().is_some_and(|c| c.sandboxed() != (sandbox == crate::sandbox::Profile::PlanReadOnly))
        {
            if reopen_still_held
                && self.conn.as_ref().is_some_and(|c| {
                    matches!(
                        c.unprepared_reopen,
                        Some(UnpreparedReopen::Retire { reason: Retired::SandboxReopenClosed, .. })
                    )
                })
            {
                bail!(super::lifecycle::REOPEN_BUSY);
            }
            self.kill_agent().await;
        }
        let mut servers = self.mcp_servers()?;
        self.add_project_servers(&mut servers).await;
        // Codync's servers run inside the agent's sandbox, where the data folder's token is hidden.
        if let Ok(exe) = std::env::current_exe() {
            crate::sandbox::give_token(&self.hub.token, sandbox, &self.cfg, &exe, &mut servers);
        }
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
            // A plan thread's own config wins over one saved for the agent where it holds the session read only (no OS
            // sandbox here).
            let held_by_config = self.cfg.plan && sandbox == crate::sandbox::Profile::Off;
            if self.cfg.backend == "codex" && (held_by_config || !env.iter().any(|(k, _)| k == readonly::CODEX_CONFIG))
            {
                env.retain(|(k, _)| k != readonly::CODEX_CONFIG);
                env.push((readonly::CODEX_CONFIG.into(), codex_config(&self.cfg).to_string()));
            }
            // A plan thread the OS sandbox holds starts as the bot's agent does, in its own permission profile: only a
            // plan thread on a computer without the sandbox gets the agent's read-only layers.
            if held_by_config {
                readonly::launch_env(&self.cfg.backend, &mut env);
            }
            if pi {
                let dir = crate::service::data_dir().join("pi");
                env.extend(codync_agent::pi::env(dir, crate::agent::APP, &servers, PI_CALL_TIMEOUT).await?);
            }
            let ready = match sandbox {
                crate::sandbox::Profile::Off => None,
                profile => Some(crate::sandbox::ready(
                    &self.hub,
                    profile,
                    &self.cfg,
                    &mut env,
                    crate::chat::work::plan::copied_from(&self.hub.store, &self.cfg).as_deref(),
                )?),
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
            conn.locks = ready.map(|r| r.locks);
            grants.held_by(&conn.acp);
            conn.on_profile = on_profile;
            conn.codex_home =
                env.iter().find(|(key, home)| key == "CODEX_HOME" && !home.is_empty()).map(|(_, home)| home.clone());
            self.conn = Some(conn);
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
        self.leave_fork_past_ceiling();
        let current = self.session_for(slot);
        // Taken on every path, so a move left over (no session to reopen, a failed reopen) never forces a later one.
        let moved = !reopen_still_held && std::mem::take(&mut self.model_moved);
        let Some(conn) = self.conn.as_ref() else { bail!("agent not running") };
        // The agent keeps the open session and its instructions; a reload could stop its background work.
        if let Some(sid) = &current
            && conn.loaded.contains_key(sid)
            && !restart
        {
            if !self.servers_dropped().await {
                self.turn_session = current;
                return Ok(());
            }
            if !reopen_still_held {
                self.retire(Retired::ServersLost).await;
                return Box::pin(self.ensure_session(slot)).await;
            }
        }
        if reopen_still_held {
            bail!(super::lifecycle::REOPEN_BUSY);
        }
        if let Some(sid) = current {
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
            let Some(conn) = self.conn.as_mut() else { return res.map(drop) };
            let live_updates = drop_replay(conn, Some(&sid));
            if live_updates.iter().any(|update| other_session_work(update, &sid)) {
                analytics::capture(
                    &self.hub,
                    analytics::Event::SessionReopenOtherSessionWorkPreserved,
                    serde_json::Map::new(),
                );
            }
            for update in &live_updates {
                self.on_session_wide(update);
            }
            match res {
                Ok(res) => {
                    if skills_repaired {
                        analytics::capture(
                            &self.hub,
                            analytics::Event::SessionReopenSkillsRepaired,
                            serde_json::Map::new(),
                        );
                    }
                    let conn = self.conn.as_mut().context("agent not running")?;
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
                        match select_model(&conn.acp, &res, &sid, &self.cfg).await {
                            Ok(selected) => selected,
                            Err(error) if moved => {
                                if !self.retire_unprepared_reopen().await {
                                    self.model_moved = true;
                                    return Err(error);
                                }
                                tracing::info!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't move the session to the chain's next model; starting fresh");
                                self.set_session(slot, None);
                                return Box::pin(self.ensure_session(slot)).await;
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
                    let conn = self.conn.as_mut().context("agent not running")?;
                    conn.unprepared_reopen = None;
                    conn.loaded.insert(sid.clone(), last_used.unwrap_or_else(Instant::now));
                    conn.renamed.insert(sid.clone(), renamed);
                    self.turn_session = Some(sid);
                    return Ok(());
                }
                Err(e) => {
                    tracing::warn!(bot = %self.cfg.id, method = reopen.method(), error = format!("{e:#}"), "couldn't reopen the session; starting fresh");
                }
            }
        }
        // A thread starts from its task alone, never from the chat (`context::render` gives it its own profile).
        if slot.is_none() {
            crate::chat::work::began(&self.hub, &self.cfg);
        }
        let (revision, system, identity) = {
            let (hub, cfg) = (self.hub.clone(), self.cfg.clone());
            tokio::task::spawn_blocking(move || {
                let revision = memory::current_revision(&hub.store, cfg.owner());
                let (system, identity) = context::render_with_identity(&hub.store, &cfg);
                (revision, system, identity)
            })
            .await?
        };
        let start = if slot.is_none() { self.conversation_start() } else { None };
        let source = start.as_ref().and_then(|(_, source)| source.as_deref());
        let mut params = self.session_params(&servers, source);
        self.instruct(&mut params, instructions, &system);
        let method = if source.is_some() { "session/fork" } else { "session/new" };
        if source.is_some() {
            self.hub.set_runtime(&self.cfg.id, |r| r.activity = "Picking up from the chat…".into());
        }
        let res = match self.session_request(method, params).await {
            Err(error) if source.is_some() => {
                tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't fork the chat's session; starting fresh");
                self.fork_failed = true;
                // One that timed out stopped the agent: this starts it again.
                return Box::pin(self.ensure_session(slot)).await;
            }
            res => res?,
        };
        // A fork may replay the history it copied; keep the existing unscoped filter.
        let not_history = match self.conn.as_mut() {
            Some(conn) if source.is_some() => drop_replay(conn, None),
            _ => Vec::new(),
        };
        let sid = self.adopt_opened(&res, slot, renamed).await?;
        for update in &not_history {
            self.on_session_wide(update);
        }
        context::adopt(&self.hub.store, &self.cfg, &sid, system, identity, revision)?;
        if let Some((start, _)) = start {
            self.conversation_started(&sid, start);
        }
        Ok(())
    }

    /// Puts the bot's instructions in a session request's `params`, for an agent that takes them there.
    fn instruct(&self, params: &mut Value, instructions: Instructions, system: &str) {
        match instructions {
            Instructions::ClaudeMeta => params["_meta"] = claude_meta(&self.cfg, system),
            Instructions::SystemPrompt => params["systemPrompt"] = system_prompt(system),
            Instructions::FirstMessage => {}
        }
    }

    /// Takes the session the agent just opened (`res`: its answer to `session/new` or `session/fork`) as `slot`'s
    /// and this turn's: on the bot's model, with its options noted. Its id.
    async fn adopt_opened(&mut self, res: &Value, slot: Option<&str>, renamed: Renamed) -> Result<String> {
        let Some(conn) = self.conn.as_mut() else { bail!("agent not running") };
        let sid = res["sessionId"].as_str().ok_or_else(|| anyhow!("agent returned no sessionId"))?.to_owned();
        conn.loaded.insert(sid.clone(), Instant::now());
        conn.renamed.insert(sid.clone(), renamed);
        watch_servers(conn).await;
        self.unfiled.opened(conn.adapter(), &sid);
        let options = select_model(&conn.acp, res, &sid, &self.cfg).await?;
        self.note_options(&sid, &options, Listing::Session);
        self.set_session(slot, Some(&sid));
        self.session_fresh = true;
        self.turn_session = Some(sid.clone());
        Ok(sid)
    }

    /// A session request the agent doesn't answer in time stops the agent: a hung one
    /// would otherwise hold the bot, and its Stop, forever.
    pub(super) async fn session_request(&mut self, method: &str, params: Value) -> Result<Value> {
        let conn = self.conn.as_mut().ok_or_else(|| anyhow!("agent not running"))?;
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
            return result;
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

/// Whether a session of `cfg` gets Codync's built-in server `name`: `bots_own` for the bot's own work (routines,
/// team), `composio` when the bot has its connector on, `memory` whether Codync's memory is on. A plan thread reads
/// and plans: no routines, team or team management, and the computer only to look at it.
fn gets_server(name: &str, cfg: &BotConfig, bots_own: bool, composio: bool, memory: impl FnOnce() -> bool) -> bool {
    match name {
        "team" | "routines" | "manage" | "workflows" | "connectors" | "composio" if cfg.plan => false,
        "team" | "routines" => bots_own,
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

    #[test]
    fn a_reopen_keeps_background_work_ending_and_nothing_that_would_list_it_again() {
        let said = |update: Value| not_history(&Event::parse(&update));
        assert!(said(json!({"sessionUpdate": "async_task_state_update", "asyncTaskId": "w1", "state": "lost"})));
        let spawned = json!({"sessionUpdate": "async_task_spawned", "asyncTaskId": "w1", "name": "code-change",
            "taskType": "workflow"});
        assert!(!said(spawned));
        assert!(!said(json!({"sessionUpdate": "async_task_progress", "asyncTaskId": "w1"})));
    }

    #[test]
    fn a_plan_thread_gets_the_computer_to_look_at_and_nothing_that_changes_things() {
        let cfg: BotConfig = serde_json::from_value(json!({
            "id": "mika", "name": "Mika", "backend": "claude", "cwd": "/tmp", "computer": true, "manageTeam": true,
            "plan": true,
        }))
        .expect("valid bot");
        let gets = |name: &str| gets_server(name, &cfg, true, true, || true);
        assert!(gets("computer") && gets("chat") && gets("memory"));
        for name in ["team", "routines", "manage", "workflows", "connectors", "composio"] {
            assert!(!gets(name), "{name}");
        }
    }
}
