//! The bot's ACP sessions: starting its agent, new/reopen, workflow steps' sessions.

use super::fast_mode::Listing;
use super::launch::{
    Background, claude_meta, codex_config, launch_commands, select_model, start_agent, start_first, system_prompt,
};
use super::{Actor, Adapter, Conn, Instructions, ServerWatch, background_work};
use crate::agent::own_memory;
use crate::analytics::{self, Retired};
use crate::chat::{context, memory};
use crate::store::{EntryKind, Lane, run_session_key};
use anyhow::{Context, Result, anyhow, bail};
use codync_agent::acp::{self, Incoming};
use codync_agent::events::{Event, Update};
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
        // A plan thread reads and plans: no routines, team, team management or computer.
        let plan = self.cfg.plan;
        let gets = |name: &str| match name {
            "team" | "routines" | "manage" | "computer" | "workflows" | "connectors" | "composio" if plan => false,
            "team" | "routines" => bots_own,
            "manage" => self.cfg.manage_team,
            "computer" => self.cfg.computer,
            "composio" => composio,
            // Off beside the harness's own memory, Codync's tools would be a second memory. Read off the bot as
            // saved, as the tools and dreaming are: a fallback agent without that switch changes nothing.
            "memory" => memory::on(&self.base),
            _ => true,
        };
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
        progress: impl Fn(&str),
    ) -> Result<Conn> {
        let mut command = [candidate.resolve(progress).await?.acp()];
        // A user-scope `codync` network server the agent loads knows it serves a bot.
        env.push((crate::mcp::BOT_ENV.into(), self.cfg.id.clone()));
        self.hub.set_runtime(&self.id(), |r| r.activity = "Starting agent…".into());
        own_memory::apply(&self.cfg, &mut env, &mut command).await;
        let background = if self.cfg.is_thread() { Background::Reported } else { Background::Unreported };
        let conn = start_agent(&self.cfg.backend, &command[0], &self.cfg.cwd, &env, budget, background)
            .await
            .inspect_err(|e| {
                tracing::info!(command = command[0].as_str(), error = format!("{e:#}"), "agent failed to start");
            })?;
        self.hub.dev_servers.agent_started(&self.cfg, &conn.acp, &command[0]);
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
        setup.context("session setup timed out")?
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
        let adopted = std::mem::take(&mut self.restart_when_free);
        if let Some(conn) = self.conn.as_ref().filter(|c| (stale || adopted) && c.sessions.reopen().is_some()) {
            if !stale && (self.runs_in_background() || background_work::background_work(&conn.acp).await) {
                self.restart_when_free = true;
            } else {
                self.kill_agent().await;
            }
        }
        let mut servers = self.mcp_servers()?;
        self.add_project_servers(&mut servers).await;
        // pi gets its servers when it starts (`codync_agent::pi`), so they take pi's names before that.
        let pi = self.cfg.backend == "pi";
        let mut renamed =
            if pi { self.avoid_clashes(mcp_names::Agent::Pi, &mut servers).await } else { Renamed::new() };
        // A process kept from an earlier turn can break while it idles (its files deleted under it, say). If it then
        // can't open a session, one fresh start is tried before the turn fails (see `session/new` below).
        let reused = self.conn.is_some();
        if self.conn.is_none() {
            let (hub, id) = (self.hub.clone(), self.cfg.id.clone());
            let progress = move |msg: &str| {
                let msg = msg.to_owned();
                hub.set_runtime(&id, |r| r.activity = msg);
            };
            let candidates = launch_commands(&self.cfg)?;
            // Keys saved from an "environment variable" sign-in, and what the harness needs to start.
            let profile = self.cfg.login_profile.as_deref();
            let on_profile = crate::agent::login_profiles::prepare(&self.hub, &self.cfg.backend, profile).await?;
            let (mut env, grants) = crate::agent::auth::launch_env(&self.hub.store, &self.cfg.backend, profile)?;
            // A plan thread's own config wins over one saved for the agent: it holds the session read only.
            if self.cfg.backend == "codex" && (self.cfg.plan || !env.iter().any(|(k, _)| k == "CODEX_CONFIG")) {
                env.retain(|(k, _)| k != "CODEX_CONFIG");
                env.push(("CODEX_CONFIG".into(), codex_config(&self.cfg).to_string()));
            }
            if self.cfg.plan && self.cfg.backend == "opencode" {
                env.retain(|(k, _)| k != "OPENCODE_CONFIG_CONTENT");
                env.push(("OPENCODE_CONFIG_CONTENT".into(), codync_agent::readonly::opencode_config().to_string()));
            }
            if pi {
                let dir = crate::service::data_dir().join("pi");
                env.extend(codync_agent::pi::env(dir, crate::agent::APP, &servers, PI_CALL_TIMEOUT).await?);
            }
            let mut conn = start_first(&self.hub, candidates, &env, |candidate, env, fallback_left| {
                // A local CLI too old for ACP just hangs; don't make the user wait long before the fallback.
                let budget = Duration::from_secs(if fallback_left { 20 } else { 180 });
                self.start_candidate(candidate, env, budget, &progress)
            })
            .await?;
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
        // Claude gets the frozen instructions as its system prompt. When a compaction
        // re-rendered them, loading the session again swaps the prompt in (the adapter
        // rebuilds its query and resumes the same conversation).
        let current = self.session_for(slot);
        let snapshot = match (&current, instructions) {
            (Some(sid), Instructions::ClaudeMeta) => Some(self.snapshot(sid).await?),
            _ => None,
        };
        // Taken on every path, so a move left over (no session to reopen, a failed reopen) never forces a later one.
        let moved = std::mem::take(&mut self.model_moved);
        let Some(conn) = self.conn.as_ref() else { bail!("agent not running") };
        if let Some(sid) = current {
            let prompt_current =
                snapshot.as_ref().is_none_or(|s| self.applied_system.get(&sid).is_some_and(|t| *t == s.system));
            if conn.loaded.contains_key(&sid) && prompt_current {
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
            self.hub.set_runtime(&self.cfg.id, |r| r.activity = "Resuming session…".into());
            let mut params = self.session_params(&servers, Some(&sid));
            if let Some(s) = &snapshot {
                params["_meta"] = claude_meta(&self.cfg, &s.system);
            }
            if instructions == Instructions::SystemPrompt {
                params["systemPrompt"] = system_prompt(&self.snapshot(&sid).await?.system);
            }
            let res = self.session_request(reopen.method(), params).await;
            let Some(conn) = self.conn.as_mut() else { return res.map(drop) };
            let about_agent = drop_replay(conn);
            match res {
                Ok(res) => {
                    // A resumed session can come back on the agent's last-used model (Cursor
                    // keeps one for all its sessions), so the bot's own is set again; and after the chain moved it to
                    // another model, that one, even when the answer lists none.
                    let res = if res.get("configOptions").is_some() || res.get("models").is_some() || moved {
                        match select_model(&conn.acp, &res, &sid, &self.cfg).await {
                            Ok(selected) => selected,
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
                    for update in &about_agent {
                        self.on_session_wide(update);
                    }
                    if let Some(s) = snapshot {
                        // Its system prompt names the bot and holds memory as rendered, and the conversation keeps
                        // what it heard since: neither goes back to what that prompt says.
                        context::mark_applied(&self.hub.store, self.cfg.owner(), &s)?;
                        if memory::reopened(&self.hub.store, self.cfg.owner(), &sid, &s.memory)? {
                            analytics::memory_notice(&self.hub, memory::Notice::Held);
                        }
                        self.applied_system.insert(sid.clone(), s.system);
                    }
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
        let (revision, system) = {
            let (hub, cfg) = (self.hub.clone(), self.cfg.clone());
            tokio::task::spawn_blocking(move || {
                (memory::current_revision(&hub.store, cfg.owner()), context::render(&hub.store, &cfg))
            })
            .await?
        };
        let mut params = self.session_params(&servers, None);
        self.instruct(&mut params, instructions, &system);
        let res = match self.session_request("session/new", params).await {
            Ok(res) => res,
            // Only for the agent's own internal error, and only when a restart loses nothing: no background work,
            // and every session it holds can be reopened.
            Err(error)
                if reused
                    && broke_while_idle(&error)
                    && !self.runs_in_background()
                    && self.conn.as_ref().is_some_and(|c| c.sessions.reopen().is_some()) =>
            {
                tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "a running agent couldn't open a session; starting it again");
                self.kill_agent().await;
                // `conn` is gone, so this call starts a new process and won't come back here.
                return Box::pin(self.ensure_session(slot)).await;
            }
            Err(error) => return Err(error),
        };
        let sid = self.adopt_opened(&res, slot, renamed).await?;
        context::adopt(&self.hub.store, &self.cfg, &sid, system.clone(), revision)?;
        if instructions == Instructions::ClaudeMeta {
            self.applied_system.insert(sid, system);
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

    /// Takes the session the agent just opened (`res`: its answer to `session/new`) as `slot`'s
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
        conn.opening = acp::opens_session(method);
        let answered = tokio::time::timeout(SESSION_TIMEOUT, conn.acp.request(method, params)).await;
        conn.opening = false;
        if let Ok(result) = answered {
            return result;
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

/// Marks Codync's MCP servers seen once a session opened with them shows them under the agent (`ServerWatch`).
async fn watch_servers(conn: &mut Conn) {
    if conn.servers == ServerWatch::Unseen && background_work::codync_servers_run(&conn.acp).await {
        conn.servers = ServerWatch::Seen;
    }
}

/// How long opening a session (`session/new`, `session/load`, `session/resume`) may take.
const SESSION_TIMEOUT: Duration = Duration::from_mins(3);

/// An agent replays a session's history as `session/update` before it answers a reopen: drops it, and
/// refuses the requests in it. What it says about itself meanwhile (its commands) isn't history: returned for
/// `on_session_wide`.
fn drop_replay(conn: &mut Conn) -> Vec<Update> {
    let mut about_agent = Vec::new();
    while let Ok(inc) = conn.rx.try_recv() {
        // A request in it is refused as it drops.
        if let Incoming::Update(update) = inc
            && matches!(update.event, Event::Commands(_))
        {
            about_agent.push(update);
        }
    }
    about_agent
}

/// An agent's own internal error opening a session, with no limit, sign-in or model behind it: what a process that
/// broke while it idled answers (Claude's adapter run from an npx cache cleared under it: "native binary not found").
fn broke_while_idle(error: &anyhow::Error) -> bool {
    error.chain().filter_map(|c| c.downcast_ref::<acp::RpcError>()).any(|r| r.code == acp::INTERNAL_ERROR)
        && crate::agent::fallback::reason::of(error).is_none()
        && !acp::needs_sign_in(error)
}

#[cfg(test)]
mod broke_while_idle_tests {
    use super::*;

    fn rpc(code: i64, message: &str, kind: Option<&str>) -> anyhow::Error {
        acp::RpcError { code, message: message.into(), kind: kind.map(Into::into) }.into()
    }

    #[test]
    fn only_an_internal_error_with_nothing_behind_it_restarts_the_agent() {
        let broken = "Internal error (Claude Code native binary not found at C:/npx/claude.exe)";
        assert!(broke_while_idle(&rpc(acp::INTERNAL_ERROR, broken, None)));
        assert!(!broke_while_idle(&rpc(acp::INTERNAL_ERROR, "Internal error", Some("rate_limit"))));
        assert!(!broke_while_idle(&rpc(acp::INTERNAL_ERROR, "Internal error", Some("overloaded"))));
        assert!(!broke_while_idle(&rpc(acp::AUTH_REQUIRED, "Authentication required", None)));
        assert!(!broke_while_idle(&rpc(-32602, "Invalid params: cwd", None)));
        assert!(!broke_while_idle(&anyhow::anyhow!("agent not running")));
    }
}
