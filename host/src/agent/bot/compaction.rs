//! The bot's conversations as they fill up ([design](../../../../docs/design/bot-memory.md#compaction)): what the
//! agent reports about its context and its own compactions, and the compactions and rollovers the host starts. The
//! rules are `codync_mem::compaction`; this records what it needs and acts on what it decides.

use std::collections::HashMap;

use super::fallback::context_window;
use super::{Actor, Adapter, Conn, Done, Instructions, Queued};
use crate::agent::fallback::login;
use crate::analytics::{CompactBy, CompactionFailure};
use crate::chat::{context, handoff, memory};
use crate::store::{BotConfig, EntryKind, Lane, Store, now_ms};
use codync_mem::compaction::{self as rules, CacheLife, Conversation, Decision, Threshold};
use serde_json::{Value, json};

/// The conversation a turn just ended in, for context protection. Every kind reports usage; only
/// user-facing conversations and long-lived group chats act on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ConversationKind {
    /// The bot's own chat with the user.
    MainChat,
    /// A task or plan thread.
    WorkThread,
    /// A bot's long-lived chat inside a group room.
    GroupReplyThread,
    /// A workflow step or routine slot: per-run, deleted when the run drops.
    EphemeralSlot,
    /// Anything else, including a session reused by a turn outside its normal lane.
    Other,
}

/// Context use below which a fall isn't read as a compaction: a short session has little to summarize.
const COMPACTED_FROM: u64 = 20_000;

/// Whether Codync summarizes the bot's chat ahead of time, so the apps offer the user a [`Threshold`] for it: its
/// agent is Claude Code or Codex, or any other agent once it has reported its context window (ACP `usage_update`),
/// which Codync then compacts with the command it lists for that ([`codync_agent::compaction`]) or, listing none,
/// rolls over into a new conversation. Devin owns its compaction itself; an agent that never tells how full its
/// context is can't be timed.
pub fn offers_threshold(store: &Store, cfg: &BotConfig) -> bool {
    !cfg.is_group()
        && cfg.backend != "devin"
        && match harness_adapter(&cfg.backend) {
            Adapter::Other => context_window(store, cfg).is_some(),
            _ => true,
        }
}

/// The size the user set for the bot's conversations, which the agent itself also compacts at (Claude Code's
/// `autoCompactWindow`, Codex's `model_auto_compact_token_limit`) in every session it runs, threads included, read when
/// the agent starts. None: the agent's own setting, the user's Claude Code or Codex config.
pub(super) fn agent_compact_at(cfg: &BotConfig) -> Option<u64> {
    match cfg.compaction {
        Threshold::Tokens(n) => Some(n),
        _ => None,
    }
}

/// The adapter a backend runs, before its agent has answered.
fn harness_adapter(backend: &str) -> Adapter {
    match backend {
        "claude" => Adapter::Claude,
        "codex" => Adapter::Codex,
        _ => Adapter::Other,
    }
}

/// The user's threshold where Codync compacts the bot's chat: always under Claude's or Codex's adapter, under another
/// (or with none running) once its agent reported its window. Elsewhere the default: the agent's own compaction, and
/// no rollovers.
fn threshold(store: &Store, cfg: &BotConfig, running: Option<Adapter>) -> Threshold {
    let compacts = match running {
        Some(Adapter::Claude | Adapter::Codex) => !cfg.is_group(),
        _ => offers_threshold(store, cfg),
    };
    if compacts { cfg.compaction } else { Threshold::default() }
}

fn own_size_key(bot: &str) -> String {
    format!("compaction.own.{bot}")
}

/// Where Claude Code compacts the bot's chat on its own by the user's settings (Auto), as its last turn read it; the
/// apps show it beside Auto. None for another agent, `"auto"` or unset.
pub fn agents_own_size(store: &Store, bot: &str) -> Option<u64> {
    store.kv_get(&own_size_key(bot)).and_then(|v| v.parse().ok())
}

/// Reads [`agents_own_size`] from the settings `cfg`'s Claude Code login reads, for its model. Blocking.
fn read_agents_own_size(store: &Store, cfg: &BotConfig) -> Option<u64> {
    let home = crate::agent::project_settings::claude_home(store, cfg)?;
    let model = cfg.model.as_deref().unwrap_or("default");
    let list = crate::agent::auth::kept_models(store, "claude", cfg.login_profile.as_deref()).unwrap_or_default();
    let listed = list["models"].as_array().into_iter().flatten().find(|m| m["id"] == model);
    // Its name ("Opus 5.5"), then its description, which names the model `default` stands for.
    let names: Vec<&str> = listed.map_or_else(
        || vec![model],
        |m| [&m["name"], &m["description"]].into_iter().filter_map(Value::as_str).collect(),
    );
    home.own_compact_window(&names)
}

fn conversation_key(bot: &str, session: &str) -> String {
    format!("compaction.{bot}.{session}")
}

/// What is known of `bot`'s conversation in `session`: how full its window is, and its compactions.
fn conversation(store: &Store, bot: &str, session: &str) -> Conversation {
    store.kv_get(&conversation_key(bot, session)).and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default()
}

/// The last usage the agent reported for `bot`'s `session`: tokens in the context and the window's size. None when
/// either is unknown; callers never derive a percentage without both.
pub fn context_use(store: &Store, bot: &str, session: &str) -> Option<(u64, u64)> {
    let c = conversation(store, bot, session);
    (c.used > 0 && c.size > 0).then_some((c.used, c.size))
}

impl Actor {
    fn conversation_key(&self, session: &str) -> String {
        conversation_key(&self.cfg.id, session)
    }

    pub(super) fn conversation(&self, session: &str) -> Conversation {
        conversation(&self.hub.store, &self.cfg.id, session)
    }

    fn save_conversation(&self, session: &str, c: &Conversation) {
        let saved = serde_json::to_string(c)
            .map_err(anyhow::Error::from)
            .and_then(|v| self.hub.store.kv_set(&self.conversation_key(session), &v));
        if let Err(error) = saved {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't record the conversation");
        }
    }

    /// Marks a session opened for a workflow step or routine run as per-run before anything can report its usage:
    /// the run's own kv row is deleted when it ends, while a usage report can still arrive afterwards.
    pub(super) fn mark_ephemeral_session(&self, session: &str) {
        let mut c = self.conversation(session);
        c.ephemeral = true;
        self.save_conversation(session, &c);
    }

    /// Drops window sizes recorded for another model or login. A report that carries no size must not keep
    /// protecting this conversation by the previous model's window.
    pub(super) fn clear_conversation_windows(&self) {
        for key in self.hub.store.kv_prefix(&format!("compaction.{}.", self.cfg.id)) {
            let Some(mut c) = self.hub.store.kv_get(&key).and_then(|v| serde_json::from_str::<Conversation>(&v).ok())
            else {
                continue;
            };
            if c.size == 0 {
                continue;
            }
            c.size = 0;
            if let Err(error) =
                serde_json::to_string(&c).map_err(anyhow::Error::from).and_then(|v| self.hub.store.kv_set(&key, &v))
            {
                tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't clear the conversation's window");
            }
        }
    }

    fn cache_life_key(&self) -> String {
        format!("cache.life.{}", self.cfg.id)
    }

    /// How long the provider keeps this bot's prompts cached; for compaction, five minutes where it isn't known.
    fn cache_life(&self) -> CacheLife {
        self.known_cache_life().unwrap_or(CacheLife::FiveMinutes)
    }

    /// How long the provider keeps this bot's prompts cached, where the host knows: learned from its turns, or for
    /// Claude from its sign-in (an hour on a subscription, five minutes on an API key).
    pub(super) fn known_cache_life(&self) -> Option<CacheLife> {
        if let Some(life) = self.hub.store.kv_get(&self.cache_life_key()).and_then(|v| serde_json::from_str(&v).ok()) {
            return Some(life);
        }
        if self.adapter() != Adapter::Claude {
            return None;
        }
        // The key its process starts with (saved for the agent, or its login profile's), or the host's own it
        // inherits: on the default login only, a login profile's process starts without that one.
        let (store, backend) = (&self.hub.store, self.cfg.backend.as_str());
        let profile = crate::agent::login_profiles::of_bot(store, backend, &self.cfg);
        let api_key = crate::agent::auth::launch_sets(store, backend, profile, "ANTHROPIC_API_KEY")
            || (profile.is_none() && std::env::var_os("ANTHROPIC_API_KEY").is_some());
        Some(if api_key { CacheLife::FiveMinutes } else { CacheLife::OneHour })
    }

    /// An idle compaction can run in the agent running now: a stopped agent isn't started again for one, nor an adopted
    /// one replaced (the next turn takes a new process).
    fn compacts_here(&self) -> bool {
        self.conn.is_some() && !self.restart_when_free && self.compact_command().is_some()
    }

    /// The bot's chat has an idle compaction coming before its cache expires that this agent can run: the agent waits
    /// for it instead of stopping at its idle stop (`lifecycle.rs`).
    pub(super) fn idle_compaction_ahead(&self) -> bool {
        let Some(sid) = &self.session_id else { return false };
        let c = self.conversation(sid);
        c.last_turn != 0
            && self.compacts_here()
            && rules::idle_compaction_ahead(&c, self.decision_threshold(), self.cache_life(), now_ms())
    }

    /// The conversation this turn just ended in. Usage is recorded for all of them, but compaction and
    /// rollover happen only at the end of a whole member/turn boundary, never while a workflow step is live.
    pub(super) fn conversation_kind(&self) -> ConversationKind {
        if self.active_workflow.is_some() || self.routine_deadline.is_some() {
            return ConversationKind::EphemeralSlot;
        }
        if self.active_group.is_some() || self.cfg.is_group_chat() {
            return ConversationKind::GroupReplyThread;
        }
        if self.lane.chat != self.cfg.id || self.turn_session.is_none() || self.turn_session != self.session_id {
            return ConversationKind::Other;
        }
        if self.cfg.is_thread() { ConversationKind::WorkThread } else { ConversationKind::MainChat }
    }

    /// The conversation a usage report belongs to, independent of the lane the actor happens to hold now.
    fn usage_session_kind(&self, sid: &str) -> ConversationKind {
        if self.conversation(sid).ephemeral || self.run_sessions.values().any(|run| run == sid) {
            return ConversationKind::EphemeralSlot;
        }
        if self.session_id.as_deref() == Some(sid) {
            if self.in_routine() {
                return ConversationKind::EphemeralSlot;
            }
            if self.cfg.is_group_chat() {
                return ConversationKind::GroupReplyThread;
            }
            return if self.cfg.is_thread() { ConversationKind::WorkThread } else { ConversationKind::MainChat };
        }
        let prefix = crate::store::run_session_key(&self.cfg.id, "");
        let stored_run = self
            .hub
            .store
            .kv_prefix(&prefix)
            .into_iter()
            .any(|key| self.hub.store.kv_get(&key).as_deref() == Some(sid));
        if stored_run { ConversationKind::EphemeralSlot } else { ConversationKind::Other }
    }

    /// The adapter the bot's agent runs; before it runs, its harness's.
    pub(super) fn adapter(&self) -> Adapter {
        self.conn.as_ref().map_or_else(|| harness_adapter(&self.cfg.backend), Conn::adapter)
    }

    /// The command that makes the agent compact, with the keep-list where it takes one; for another agent, the one it
    /// lists for that, if any ([`codync_agent::compaction::command`]).
    fn compact_command(&self) -> Option<String> {
        match self.adapter() {
            Adapter::Claude => Some(format!("/compact {}", rules::KEEP)),
            Adapter::Codex => Some("/compact".into()),
            Adapter::Other => {
                let listed = super::commands::listed(&self.hub.store, &self.cfg, &self.cfg.backend);
                codync_agent::compaction::command(
                    &self.cfg.backend,
                    listed.iter().filter(|c| !c.skill).map(|c| c.name.as_str()),
                )
            }
        }
    }

    /// This agent is responsible for its own compaction; Codync may observe its context but never compacts or rolls it over.
    fn agent_managed(&self) -> bool {
        self.cfg.backend == "devin"
    }

    /// Reliable usage with neither a host compaction command nor verified self-compaction leaves rollover as the only protection.
    fn rollover_only(&self) -> bool {
        !self.agent_managed() && self.compact_command().is_none()
    }

    /// The context window the session answer's model metadata reports, kept per session until usage carries one.
    pub(super) fn note_context_window(&mut self, sid: &str, session: &Value) {
        if let Some(conn) = self.conn.as_mut() {
            match codync_agent::acp::models::session_context_window(session) {
                Some(size) => conn.context_windows.insert(sid.to_owned(), size),
                None => conn.context_windows.remove(sid),
            };
        }
    }

    fn threshold(&self) -> Threshold {
        threshold(&self.hub.store, &self.cfg, self.conn.as_ref().map(Conn::adapter))
    }

    /// The policy that protects this agent's conversations. Compaction-capable agents follow the user's setting.
    /// An agent with reliable telemetry but no compact command and no verified self-compaction has no other
    /// protection, so the host applies the real Proactive percentage as a rollover-only safety net even while
    /// its user-facing compaction setting remains Auto. Grok gets the same net once its compact command is verified:
    /// its own compaction is not. An agent that reports nothing still gets nothing.
    fn decision_threshold(&self) -> Threshold {
        let configured = self.threshold();
        let unverified_self_compaction = self.cfg.backend == "grok";
        if configured == Threshold::Off && (self.rollover_only() || unverified_self_compaction) {
            Threshold::Proactive
        } else {
            configured
        }
    }

    /// Keeps `now` under `key` (none: drops it) and resyncs the bot, unless it already holds `was`, the same.
    fn record(&self, key: &str, was: Option<u64>, now: Option<u64>, failed: &'static str) {
        if was == now {
            return;
        }
        let saved = match now {
            Some(size) => self.hub.store.kv_set(key, &size.to_string()),
            None => self.hub.store.kv_delete(key),
        };
        if let Err(error) = saved {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "{failed}");
            return;
        }
        self.hub.emit_bot(&self.cfg.id);
    }

    /// Reads where Claude Code compacts on its own ([`agents_own_size`]) before each turn, as the user may have edited
    /// their settings or switched the model meanwhile; only for the bot's own agent, as with the window.
    pub(super) async fn note_agents_own_size(&self) {
        let own = if self.adapter() == Adapter::Claude && self.cfg.backend == self.base.backend {
            let (hub, cfg) = (self.hub.clone(), self.cfg.clone());
            tokio::task::spawn_blocking(move || read_agents_own_size(&hub.store, &cfg)).await.ok().flatten()
        } else {
            None
        };
        self.set_agents_own_size(own);
    }

    /// Records [`agents_own_size`]; none drops it, as when the bot moves to another agent, login or model, until its
    /// next turn reads that one's.
    pub(super) fn set_agents_own_size(&self, own: Option<u64>) {
        let was = agents_own_size(&self.hub.store, &self.cfg.id);
        self.record(&own_size_key(&self.cfg.id), was, own, "couldn't record Claude Code's own size");
    }

    /// Whether this thread's session must stay for a report still owed after background work: while it runs, while
    /// the agent's own turn is given its grace, and once the host has asked for the report.
    fn report_needed(&self) -> bool {
        self.cfg.in_box()
            && crate::chat::work::works_on(&self.hub.store, &self.cfg)
            && (self.runs_in_background()
                || self.own_turn_due.is_some()
                || crate::chat::work::report_owed(&self.hub.store, &self.cfg))
    }

    /// The agent reported its context use in the running turn's session.
    pub(super) fn track_usage(&mut self, used: u64, size: u64) {
        let Some(sid) = self.turn_session.clone() else { return };
        self.track_usage_for(&sid, used, size);
    }

    /// The agent reported `sid`'s context use, whether or not that session owns the running turn.
    pub(super) fn track_usage_for(&mut self, sid: &str, used: u64, size: u64) {
        let size = if size > 0 {
            size
        } else {
            self.conn.as_ref().and_then(|conn| conn.context_windows.get(sid)).copied().unwrap_or(0)
        };
        let main = !crate::store::is_side_id(&self.cfg.id) && self.session_id.as_deref() == Some(sid);
        let shown_before = main.then(|| context_use(&self.hub.store, &self.cfg.id, sid).map(shown_context)).flatten();
        // A thread's header shows how full its conversation is.
        if crate::store::is_side_id(&self.cfg.id) && self.session_id.as_deref() == Some(sid) {
            crate::chat::work::context_use::record(&self.hub, &self.cfg.id, used, size);
        }
        let inferred = if let Some(conn) = self.conn.as_mut() {
            record_usage(&mut conn.usage, sid, used, size) && !conn.reports_compaction
        } else {
            false
        };
        if inferred {
            self.compacted_for(sid, &format!("usage-{}", now_ms()), None);
        }
        if used > 0 {
            let mut c = self.conversation(sid);
            c.usage(used, size);
            self.save_conversation(sid, &c);
            if main {
                let shown_after = (c.used > 0 && c.size > 0).then(|| shown_context((c.used, c.size)));
                let outside_turn = self.turn.is_none() || self.turn_session.as_deref() != Some(sid);
                if shown_after != shown_before && outside_turn {
                    // A reading outside a turn has no status change to carry it to the apps.
                    self.hub.emit_bot(&self.cfg.id);
                }
            }
            if matches!(
                self.usage_session_kind(sid),
                ConversationKind::MainChat | ConversationKind::WorkThread | ConversationKind::GroupReplyThread
            ) && self.session_id.as_deref() == Some(sid)
            {
                // The apps offer the setting once the bot's own agent tells its window, with sizes up to what it holds.
                if self.note_agent_window(size) && login::of(&self.cfg) == login::of(&self.base) {
                    self.hub.emit_bot(&self.cfg.id);
                }
            }
        }
        // A session already in a running turn is decided at that turn's end (`finish_turn` protects it once its
        // reply is saved): before its prompt is written, and in the gap after the agent's turn ended
        // (`prompt_id`/`agent_turn` already cleared) until that reply lands, deciding now would build the
        // handoff from the earlier progress reply instead of the finished report.
        let in_running_turn = turn_open(self.turn, self.turn_session.as_deref(), sid);
        if used > 0 && !in_running_turn {
            let kind = self.usage_session_kind(sid);
            let session_needed = self.report_needed();
            self.protect_conversation(sid, kind, session_needed);
        }
    }

    /// The running turn's session was summarized: the next turn is told again what the summary may have dropped (see
    /// `context`, `memory::compacted`), a harness that got its instructions in its first message gets them again, and
    /// the chat shows the summary.
    pub(super) fn compacted(&mut self, id: &str, summary: Option<String>) {
        let Some(sid) = self.turn_session.clone() else { return };
        self.compacted_for(&sid, id, summary);
    }

    /// The agent summarized `sid`'s context: the next turn gets freshly rendered instructions and memory (see
    /// `context`), a harness that got them in its first message gets them again, and the chat shows the summary.
    pub(super) fn compacted_for(&mut self, sid: &str, id: &str, summary: Option<String>) {
        match context::bump_epoch(&self.hub.store, self.cfg.owner(), sid, id) {
            Ok(true) => {}
            // The same compaction reported again; Claude's adapter carries the summary on one of its reports.
            Ok(false) => {
                if let Some(summary) = summary {
                    self.keep_summary(sid, &summary);
                }
                return;
            }
            Err(error) => {
                tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't record the compaction");
                return;
            }
        }
        if let Err(error) = memory::compacted(&self.hub.store, self.cfg.owner(), sid) {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't record the compaction");
        }
        if self.conn.as_ref().is_some_and(|c| c.instructions() == Instructions::FirstMessage) {
            self.profile_resend.insert(sid.to_owned());
        }
        let by_host = self.compacting_sessions.remove(sid);
        let mut c = self.conversation(sid);
        c.compacted(by_host.is_some(), by_host == Some(true), now_ms());
        self.save_conversation(sid, &c);
        let _ = self.dreamer.send(memory::DreamEvent::Flush);
        let mut data = json!({
            "text": "Earlier context was summarized to make room.",
            "style": "info",
            "compaction": {"summary": Value::Null, "byHost": by_host.is_some()},
        });
        let in_own_turn = self.turn.is_some()
            && self.turn_session.as_deref() == Some(sid)
            && !self.cfg.is_group_chat()
            && self.active_group.is_none();
        let notice = if in_own_turn {
            self.add(EntryKind::Notice, self.turn.unwrap_or(0), data).map(|e| e.id)
        } else {
            data["author"] = self.author().into();
            self.add_between_turns(EntryKind::Notice, &data).map(|e| e.id)
        };
        if let Some(notice) = notice {
            self.compaction_notice.insert(sid.to_owned(), notice);
        }
        if let Some(summary) = summary {
            self.keep_summary(sid, &summary);
        }
    }

    /// The harness's summary: shown on the compaction's line in the chat, and kept for a later handoff.
    fn keep_summary(&mut self, session: &str, summary: &str) {
        if let Err(error) = self.hub.store.kv_set(&handoff::summary_key(&self.cfg.id, session), summary) {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't keep the summary");
        }
        if let Some(id) = self.compaction_notice.get(session)
            && let Some(mut entry) = self.hub.store.entry(id)
        {
            entry.data["compaction"]["summary"] = summary.into();
            self.hub.set_entry(id, &entry.data);
        }
    }

    /// Acts on a conversation's durable usage at a boundary where no turn of it is running. Queued compactions carry
    /// their session and revalidate before they run; rollovers replace only the session the decision was about.
    /// `session_needed` is a thread whose background work still belongs to this session: it may compact, but it must
    /// not roll over until that work's continuation has reported.
    pub(super) fn protect_conversation(&mut self, sid: &str, kind: ConversationKind, session_needed: bool) {
        let c = self.conversation(sid);
        if c.ephemeral {
            return;
        }
        let decision = rules::at_turn_end(&c, self.decision_threshold(), now_ms());
        match kind {
            ConversationKind::MainChat | ConversationKind::WorkThread => match decision {
                Decision::Compact if self.compact_command().is_some() => {
                    if !self.queue.iter().any(|q| matches!(q, Queued::Compact { session: queued, .. } if queued == sid))
                    {
                        self.queue.push_back(Queued::Compact { idle: false, session: sid.to_owned() });
                    }
                }
                Decision::Compact if self.rollover_only() && !session_needed => {
                    self.rollover(sid, handoff::Reason::Long);
                }
                Decision::Rollover if !session_needed => self.rollover(sid, handoff::Reason::Full),
                _ => {}
            },
            ConversationKind::GroupReplyThread => match decision {
                // A group chat compacts only after a member's whole turn. Its next room prompt is already
                // speaker-attributed; when the loop guard says a summary would no longer help, the fresh-session
                // path carries those recent room lines rather than a host-written summary.
                Decision::Compact if self.compact_command().is_some() => {
                    if !self.queue.iter().any(|q| matches!(q, Queued::Compact { session: queued, .. } if queued == sid))
                    {
                        self.queue.push_back(Queued::Compact { idle: false, session: sid.to_owned() });
                    }
                }
                Decision::Compact if self.rollover_only() && !session_needed => self.forget_session(),
                Decision::Rollover if !session_needed => self.forget_session(),
                _ => {}
            },
            ConversationKind::EphemeralSlot | ConversationKind::Other => {}
        }
    }

    /// After a turn: record its session's use, learn the cache's life, and protect long-lived conversations
    /// at this end-of-turn boundary. Workflow and routine slots are recorded for observability but deliberately
    /// never compacted or rolled over: their sessions are per-run and disappear when the run drops.
    pub(super) fn after_turn(&mut self, done: &Done) {
        let compacting = self.settle_compaction(done);
        if compacting.is_none()
            && let Some(sid) = &self.turn_session
        {
            // One ordinary turn without a compaction report closes the host compaction that never reported.
            self.compacting_sessions.remove(sid);
        }
        if let Ok(answer) = done
            && answer["usage"].is_object()
        {
            // How well the prompt cache held: the first thing to look at when a turn costs more than it should.
            let usage = &answer["usage"];
            tracing::info!(
                bot = %self.cfg.id,
                session = self.turn_session.as_deref().unwrap_or_default(),
                cached_read = usage["cachedReadTokens"].as_u64().unwrap_or(0),
                cached_write = usage["cachedWriteTokens"].as_u64().unwrap_or(0),
                input = usage["inputTokens"].as_u64().unwrap_or(0),
                "turn usage"
            );
        }
        let Some(sid) = self.turn_session.clone() else { return };
        let kind = self.conversation_kind();
        let now = now_ms();
        let mut c = self.conversation(&sid);
        if let Some(&(used, size)) = self.conn.as_ref().and_then(|conn| conn.usage.get(&sid)) {
            c.usage(used, size);
            if matches!(kind, ConversationKind::MainChat | ConversationKind::WorkThread) {
                // The apps offer the setting once the bot's own agent tells its window, with sizes up to what it holds.
                if self.note_agent_window(size) && login::of(&self.cfg) == login::of(&self.base) {
                    self.hub.emit_bot(&self.cfg.id);
                }
            }
        }
        // The compaction turn itself is no turn of the conversation: it neither counts nor resets the idle clock.
        if compacting.is_some() {
            self.save_conversation(&sid, &c);
            return;
        }
        if let Ok(answer) = done
            && let Some(life) = learned_life(answer, now - c.last_turn)
            && let Err(error) = self.hub.store.kv_set(&self.cache_life_key(), &json!(life).to_string())
        {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't record the cache's life");
        }
        c.turn_ended(now);
        self.save_conversation(&sid, &c);
    }

    /// Settles the host's compaction turn that just ended, if this was one, and returns whether it was (idle or not).
    /// An agent that sends no `compaction_update`, and whose usage didn't visibly fall, still ran the command it lists
    /// for compacting: it counts, so the loop guard and the next turn's instructions see it.
    fn settle_compaction(&mut self, done: &Done) -> Option<bool> {
        self.compacting?;
        let sid = self.turn_session.clone()?;
        let unconfirmed = done.is_ok()
            && !self.compaction_notice.contains_key(&sid)
            && self.conn.as_ref().is_some_and(|c| !c.reports_compaction);
        if unconfirmed {
            self.compacted_for(&sid, &format!("command-{}", now_ms()), None);
            // The usage it last reported is from before the summary: the next report starts afresh, giving this
            // compaction's result instead of reading as another compaction.
            if let Some(conn) = self.conn.as_mut() {
                conn.usage.remove(&sid);
            }
        }
        let failure = match done {
            Err(_) => Some(CompactionFailure::TurnFailed),
            Ok(_) if unconfirmed => Some(CompactionFailure::Unconfirmed),
            Ok(_) => None,
        };
        if let Some(reason) = failure {
            crate::analytics::context_compaction_failed(&self.hub, &self.cfg.backend, reason);
        }
        self.compacting.take()
    }

    /// While the bot is at rest: compact before an hour-long cache expires, in the agent still running (never by starting
    /// a stopped one again), and once the next message should start a new conversation, put the
    /// handoff in the chat for the user to review.
    pub(super) fn tend_idle(&mut self) {
        let Some(sid) = self.session_id.clone() else { return };
        let c = self.settle_kept(&sid);
        if c.last_turn == 0 {
            return;
        }
        let now = now_ms();
        let life = self.cache_life();
        let at = self.decision_threshold();
        if self.compacts_here() && rules::while_idle(&c, at, life, now) == Decision::Compact {
            self.queue.push_back(Queued::Compact { idle: true, session: sid.clone() });
        } else if rules::rollover_due(&c, at, life, now)
            && handoff::pending(&self.hub.store, &self.cfg.id).is_none()
            && !self.report_needed()
        {
            let reason = if now - c.last_turn >= life.ms() { handoff::Reason::Cold } else { handoff::Reason::Away };
            if self.cfg.is_group_chat() {
                // A room's next prompt already carries its recent speaker-attributed lines; nobody reviews a card in
                // the member's hidden reply thread, so it simply starts fresh.
                self.forget_session();
            } else {
                // Threads and rollover-only agents roll over automatically inside `rollover`; a compaction-capable
                // main chat still gets the user's editable card there.
                self.rollover(&sid, reason);
            }
        }
    }

    /// The conversation, with the user's choice to carry on over its last handoff card recorded.
    fn settle_kept(&self, session: &str) -> Conversation {
        let mut c = self.conversation(session);
        if handoff::kept(&self.hub.store, &self.cfg.id) {
            c.rollover_declined = true;
            self.save_conversation(session, &c);
        }
        c
    }

    /// The user changed when the chat is summarized: a fresh conversation the new setting doesn't call for is
    /// withdrawn, and the old one goes on.
    pub(super) fn threshold_changed(&self) {
        let Some(sid) = &self.session_id else { return };
        let Some((card, _)) = handoff::pending(&self.hub.store, &self.cfg.id) else { return };
        let (c, at, now) = (self.conversation(sid), self.decision_threshold(), now_ms());
        if !rules::rollover_due(&c, at, self.cache_life(), now) && rules::at_turn_end(&c, at, now) != Decision::Rollover
        {
            handoff::withdraw(&self.hub, &self.cfg.id, &card);
        }
    }

    /// The user started a new session themselves: nothing of the old conversation is carried into it, neither a
    /// card waiting in the chat nor a handoff taken for a turn that couldn't start.
    pub(super) fn drop_handoff(&mut self) {
        self.handoff = None;
        handoff::clear_automatic(&self.hub.store, &self.cfg.id);
        if let Some((card, _)) = handoff::pending(&self.hub.store, &self.cfg.id) {
            handoff::withdraw(&self.hub, &self.cfg.id, &card);
        }
    }

    /// Puts a handoff card in the chat unless one is waiting already; returns whether it did.
    fn draft_handoff(&mut self, session: &str, reason: handoff::Reason) -> bool {
        if handoff::pending(&self.hub.store, &self.cfg.id).is_some() {
            return false;
        }
        match handoff::draft(&self.hub, &self.cfg, session, reason) {
            Ok(_) => true,
            Err(error) => {
                tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't prepare the handoff");
                false
            }
        }
    }

    /// Starts the conversation over at this safe end-of-turn boundary. Threads always roll over automatically: nobody
    /// is watching their chat to edit a draft. In the main chat only an agent that can't compact gets the automatic
    /// safety net; a compaction-capable conversation keeps the user's editable rollover card.
    fn rollover(&mut self, session: &str, reason: handoff::Reason) {
        let automatic = self.cfg.is_thread() || self.rollover_only();
        if !automatic {
            if self.draft_handoff(session, reason) && reason == handoff::Reason::Long {
                crate::analytics::context_compacted(
                    &self.hub,
                    &self.cfg.backend,
                    false,
                    self.decision_threshold(),
                    CompactBy::Rollover,
                );
            }
            return;
        }
        if self.session_id.as_deref() != Some(session) {
            return;
        }
        // Only a handoff recorded for this very session may skip saving it (a restart after recording it, before
        // forgetting): a pending one for an older session says nothing about this conversation, which a new
        // handoff must save first.
        if handoff_replaces(handoff::automatic_pending(&self.hub.store, &self.cfg.id).as_ref(), session) {
            self.forget_session();
            return;
        }
        match handoff::automatic(
            &self.hub,
            &self.cfg,
            session,
            reason,
            if self.prompt_id.is_none() {
                self.turn_entries.iter().filter_map(|id| self.hub.store.entry(id)).map(|e| e.seq).min()
            } else {
                None
            },
        ) {
            Ok(_) => {
                if reason == handoff::Reason::Long {
                    crate::analytics::context_compacted(
                        &self.hub,
                        &self.cfg.backend,
                        false,
                        self.decision_threshold(),
                        CompactBy::Rollover,
                    );
                }
                // A thread's row keeps the reading its finished conversation reached: the rollover is exactly why
                // that telemetry matters, and hiding it would make the protection invisible.
                let reading = crate::chat::work::context_use::read(&self.hub.store, &self.cfg.id);
                self.forget_session();
                if crate::store::is_side_id(&self.cfg.id)
                    && let Some((used, size)) = reading
                {
                    crate::chat::work::context_use::record(&self.hub, &self.cfg.id, used, size);
                }
            }
            Err(error) => {
                tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't roll the conversation over");
            }
        }
    }

    /// Runs a compaction the host decided on, as a hidden turn in the main chat. Dreaming goes first; the session and
    /// its instructions stay as they are.
    pub(super) async fn start_compaction(
        &mut self,
        idle: bool,
        session: String,
        done_tx: &tokio::sync::mpsc::UnboundedSender<Done>,
    ) {
        let (Some(sid), Some(command)) = (self.session_id.clone(), self.compact_command()) else { return };
        // Decided when it was queued; another turn, a new session or a change of the setting may have come first.
        if sid != session {
            return;
        }
        let (mut c, at, now) = (self.conversation(&sid), self.decision_threshold(), now_ms());
        let due =
            if idle { rules::while_idle(&c, at, self.cache_life(), now) } else { rules::at_turn_end(&c, at, now) };
        if due != Decision::Compact {
            return;
        }
        if idle {
            // Tried once per stretch of idle: a compaction that fails isn't queued again every check, holding the agent.
            c.idle_compacted = true;
            self.save_conversation(&sid, &c);
        }
        crate::analytics::context_compacted(&self.hub, &self.cfg.backend, idle, at, CompactBy::Command);
        let _ = self.dreamer.send(memory::DreamEvent::Flush);
        self.compacting = Some(idle);
        self.compacting_sessions.insert(sid.clone(), idle);
        self.compaction_notice.remove(&sid);
        self.raw_prompt = true;
        // A compaction has no messages to send again: nothing of an earlier turn is restored into it.
        self.forget_tried();
        if let Err(e) = self.start_turn(Lane::main(&self.cfg.id), &[], &command, true, done_tx).await {
            self.compacting = None;
            self.start_failed(&e);
        }
    }

    /// Before the user's message in the main chat: a handoff waiting for it starts a new conversation. Returns the
    /// handoff to put before the message.
    pub(super) fn take_handoff(&mut self) -> Option<String> {
        // A rollover that came due since the last tick gets its card now, without the chance to edit it.
        if let Some(sid) = self.session_id.clone()
            && handoff::pending(&self.hub.store, &self.cfg.id).is_none()
        {
            let c = self.settle_kept(&sid);
            let life = self.cache_life();
            if rules::rollover_due(&c, self.decision_threshold(), life, now_ms()) {
                let reason =
                    if now_ms() - c.last_turn >= life.ms() { handoff::Reason::Cold } else { handoff::Reason::Away };
                self.draft_handoff(&sid, reason);
            }
        }
        let (id, text) = handoff::pending(&self.hub.store, &self.cfg.id)?;
        handoff::sent(&self.hub, &self.cfg.id, &id);
        self.forget_session();
        Some(text)
    }
}

/// Whether `sid` still has a turn running: from the turn's start until `finish_turn` saves its reply and clears
/// it — through the gap before its prompt is written and the gap after the agent's turn ended but before the
/// reply is final, when neither `prompt_id` nor `agent_turn` is set anymore.
fn turn_open(turn: Option<i64>, turn_session: Option<&str>, sid: &str) -> bool {
    turn.is_some() && turn_session == Some(sid)
}

/// Whether a pending automatic handoff already replaces `session`: recorded for it, then a restart before it was
/// forgotten. Anything else pending is an older session's, and this conversation must be saved first.
fn handoff_replaces(pending: Option<&handoff::Automatic>, session: &str) -> bool {
    pending.is_some_and(|kept| kept.session == session)
}

/// What a turn's prompt usage says about the cache's life, `gap_ms` after the previous turn.
fn learned_life(answer: &Value, gap_ms: i64) -> Option<CacheLife> {
    let usage = &answer["usage"];
    let read = usage["cachedReadTokens"].as_u64()?;
    let input = read + usage["cachedWriteTokens"].as_u64().unwrap_or(0) + usage["inputTokens"].as_u64().unwrap_or(0);
    CacheLife::observed(gap_ms, read, input)
}

/// Applies one `usage_update` to a session's last reading and says whether it reads as a compaction. A stream's first
/// update can carry zeros before the model has answered (a gateway's `response.created`, issue #496): that zero is not
/// a reading of the context, so it neither reads as a compaction nor becomes the baseline a later, real fall is
/// measured against.
fn record_usage(usage: &mut HashMap<String, (u64, u64)>, sid: &str, used: u64, size: u64) -> bool {
    if used == 0 {
        return false;
    }
    let before = usage.insert(sid.to_owned(), (used, size)).map(|(used, _)| used);
    compacted_by_usage(before, used)
}

/// What a bot event carries of a main conversation's reading: its whole percent and window. Updating only when one
/// of those changes keeps a stream of readings from flooding the apps.
fn shown_context((used, size): (u64, u64)) -> (u64, u64) {
    // The main chat's clients round to the nearest percent; a thread's ring intentionally floors in its own helper.
    ((used.saturating_mul(100).saturating_add(size / 2) / size).min(100), size)
}

/// Whether a session's context use fell the way it does when the agent summarizes it: by more than half.
fn compacted_by_usage(before: Option<u64>, used: u64) -> bool {
    before.is_some_and(|before| before >= COMPACTED_FROM && used < before / 2)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turn_is_open_until_finish_turn_saves_its_reply() {
        // Before the prompt is written, and in the gap after the agent's turn ended (`prompt_id`/`agent_turn`
        // already cleared) until `finish_turn` saves the reply: both are inside the turn.
        assert!(turn_open(Some(7), Some("s"), "s"));
        assert!(!turn_open(None, Some("s"), "s"), "no turn: a safe boundary");
        assert!(!turn_open(Some(7), Some("other"), "s"), "another session's turn decides nothing here");
        assert!(!turn_open(Some(7), None, "s"));
    }

    #[test]
    fn only_a_pending_handoff_for_this_session_replaces_it() {
        let kept = handoff::Automatic { session: "old".into(), text: "x".into(), receiving: None, written: None };
        assert!(handoff_replaces(Some(&kept), "old"));
        assert!(
            !handoff_replaces(Some(&kept), "new"),
            "a pending handoff for an older session must not forget this conversation unsaved"
        );
        assert!(!handoff_replaces(None, "old"));
    }

    #[test]
    fn a_halved_context_reads_as_a_compaction() {
        assert!(compacted_by_usage(Some(90_000), 12_000));
        assert!(!compacted_by_usage(Some(90_000), 60_000), "ordinary churn");
        assert!(!compacted_by_usage(Some(8_000), 1_000), "too little to summarize");
        assert!(!compacted_by_usage(None, 1_000), "the session's first report");
    }

    #[test]
    fn a_stream_starting_at_zero_usage_is_not_a_compaction() {
        let mut usage = HashMap::new();
        assert!(!record_usage(&mut usage, "s", 26_247, 200_000), "the first answer's reading");
        assert!(!record_usage(&mut usage, "s", 0, 200_000), "a stream's start before the model has answered");
        assert_eq!(usage["s"], (26_247, 200_000), "the zero isn't kept as the context's use");
        assert!(!record_usage(&mut usage, "s", 27_643, 200_000), "the same answer's real reading");
        assert!(!record_usage(&mut usage, "s", 0, 200_000), "the next stream starts at zero again");
        assert!(!record_usage(&mut usage, "s", 28_089, 200_000));
        assert_eq!(usage["s"], (28_089, 200_000));
    }

    #[test]
    fn a_real_fall_still_reads_as_a_compaction() {
        let mut usage = HashMap::new();
        assert!(!record_usage(&mut usage, "s", 90_000, 200_000));
        assert!(record_usage(&mut usage, "s", 12_000, 200_000));
        assert_eq!(usage["s"], (12_000, 200_000), "the compacted context is the new baseline");
    }

    #[test]
    fn an_agent_gets_its_threshold_once_it_told_its_window() {
        let path = std::env::temp_dir().join(format!("codync-threshold-{}.db", uuid::Uuid::new_v4()));
        let store = Store::open(&path).unwrap();
        let cfg: BotConfig =
            serde_json::from_value(json!({"id": "b", "name": "B", "backend": "custom", "compaction": "nearLimit"}))
                .unwrap();
        assert_eq!(threshold(&store, &cfg, None), Threshold::Off, "not known to report its context use yet");
        super::super::fallback::set_context_window(&store, &cfg, 1_000_000);
        assert_eq!(threshold(&store, &cfg, None), Threshold::NearLimit, "released after it reported its window");
        assert_eq!(threshold(&store, &cfg, Some(Adapter::Claude)), Threshold::NearLimit);
        assert_eq!(
            threshold(&store, &cfg, Some(Adapter::Other)),
            Threshold::NearLimit,
            "any agent that told its window"
        );
        let cold = Conversation { used: 150_000, size: 1_000_000, last_turn: 1, ..Conversation::default() };
        assert!(!rules::rollover_due(&cold, threshold(&store, &cfg, None), CacheLife::FiveMinutes, 2 * 3_600_000));
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn a_turn_after_a_pause_tells_the_cache_life() {
        let warm = json!({"usage": {"inputTokens": 2, "cachedReadTokens": 40_000, "cachedWriteTokens": 300}});
        assert_eq!(learned_life(&warm, 20 * 60_000), Some(CacheLife::OneHour));
        let cold = json!({"usage": {"inputTokens": 2, "cachedReadTokens": 0, "cachedWriteTokens": 40_000}});
        assert_eq!(learned_life(&cold, 20 * 60_000), Some(CacheLife::FiveMinutes));
        assert_eq!(learned_life(&json!({"stopReason": "end_turn"}), 20 * 60_000), None, "no usage reported");
    }
}
