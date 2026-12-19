//! The bot's conversations as they fill up ([design](../../../../docs/design/bot-memory.md#compaction)): what the
//! agent reports about its context and its own compactions, and the compactions and rollovers the host starts. The
//! rules are `codync_mem::compaction`; this records what it needs and acts on what it decides.

use std::collections::HashMap;

use super::fallback::context_window;
use super::{Actor, Adapter, Conn, Done, Queued, commands};
use crate::agent::fallback::login;
use crate::analytics::{CompactBy, CompactionFailure};
use crate::chat::{context, handoff, memory};
use crate::store::{BotConfig, EntryKind, Lane, Store, now_ms};
use codync_mem::compaction::{self as rules, CacheLife, Conversation, Decision, IdleCompaction, Threshold};
use serde_json::{Value, json};

/// Context use below which a fall isn't read as a compaction: a short session has little to summarize.
const COMPACTED_FROM: u64 = 20_000;

/// Whether Codync summarizes the bot's chat ahead of time, so the apps offer the user a [`Threshold`] for it: its
/// agent is Claude Code or Codex, or any other agent once it has reported its context window (ACP `usage_update`),
/// which Codync then compacts with the command it lists for that ([`codync_agent::compaction`]) or, listing none,
/// rolls over into a new conversation. An agent that never tells how full its context is can't be timed.
pub fn offers_threshold(store: &Store, cfg: &BotConfig) -> bool {
    !cfg.is_group()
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

/// The session whose user kept it over a `long` handoff card: its agent lists no command to compact it, so it isn't
/// offered a new conversation again after every turn, until the setting changes or another session starts.
fn long_kept_key(bot: &str) -> String {
    format!("compaction.longKept.{bot}")
}

fn conversation_key(bot: &str, session: &str) -> String {
    format!("compaction.{bot}.{session}")
}

/// What is known of `bot`'s conversation in `session`: how full its window is, and its compactions.
fn conversation(store: &Store, bot: &str, session: &str) -> Conversation {
    store.kv_get(&conversation_key(bot, session)).and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default()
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
            && rules::idle_compaction_ahead(&c, self.threshold(), self.idle_compaction(), self.cache_life(), now_ms())
    }

    /// The bot's own chat, not a room or a workflow step: the conversation the user comes
    /// back to, and the only one compacted ahead of time.
    fn in_main_chat(&self) -> bool {
        self.lane.chat == self.cfg.id
            && self.active_group.is_none()
            && self.active_workflow.is_none()
            && self.turn_session.is_some()
            && self.turn_session == self.session_id
    }

    /// The adapter the bot's agent runs; before it runs, its harness's.
    pub(super) fn adapter(&self) -> Adapter {
        self.conn.as_ref().map_or_else(|| harness_adapter(&self.cfg.backend), Conn::adapter)
    }

    /// The command that makes the agent compact, with the keep-list where it takes one; for another agent, the one it
    /// lists for that, if any ([`codync_agent::compaction::command`]).
    fn compact_command(&self) -> Option<String> {
        match self.adapter() {
            Adapter::Claude => Some(format!("/compact {}", context::keep_list())),
            Adapter::Codex => Some("/compact".into()),
            Adapter::Other => commands::compaction_command(&self.hub.store, &self.cfg.id, &self.cfg.backend),
        }
    }

    fn threshold(&self) -> Threshold {
        threshold(&self.hub.store, &self.cfg, self.conn.as_ref().map(Conn::adapter))
    }

    /// What the user's own agent config sets for the agent's idle compaction (`agent::idle_compaction`).
    pub(super) fn idle_own(&self) -> Option<bool> {
        crate::agent::idle_compaction::own(&self.hub.store, &self.cfg)
    }

    /// The user's *Compact while idle*, read off the bot as saved: a fallback agent doesn't change it.
    fn idle_compaction(&self) -> IdleCompaction {
        // Off where the agent's own does it, or the user turned it off (`agent::idle_compaction`).
        if crate::agent::idle_compaction::codync_compacts(&self.hub.store, &self.cfg) {
            IdleCompaction::On
        } else {
            IdleCompaction::Off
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

    /// The agent reported its context use.
    pub(super) fn track_usage(&mut self, used: u64, size: u64) {
        let Some(sid) = self.turn_session.clone() else { return };
        // A thread's header shows how full its conversation is.
        if crate::store::is_side_id(&self.cfg.id) && self.session_id.as_deref() == Some(sid.as_str()) {
            crate::chat::work::context_use::record(&self.hub, &self.cfg.id, used, size);
        }
        let Some(conn) = self.conn.as_mut() else { return };
        let inferred = record_usage(&mut conn.usage, &sid, used, size);
        if !conn.reports_compaction && inferred {
            self.compacted(&format!("usage-{}", now_ms()), None);
            // The report that showed the compaction is already from after it.
            if let Some(conn) = self.conn.as_mut() {
                conn.usage.insert(sid, (used, size));
            }
        }
    }

    /// The agent summarized its context: the next turn is told again what the summary may have dropped (see
    /// `context`, `memory::compacted`), a harness that got its instructions in its first message gets them again, and
    /// the chat shows the summary.
    pub(super) fn compacted(&mut self, id: &str, summary: Option<String>) {
        let Some(sid) = self.turn_session.clone() else { return };
        match context::bump_epoch(&self.hub.store, self.cfg.owner(), &sid, id) {
            Ok(true) => {}
            // The same compaction reported again; Claude's adapter carries the summary on one of its reports.
            Ok(false) => {
                if let Some(summary) = summary {
                    self.keep_summary(&sid, &summary);
                }
                return;
            }
            Err(error) => {
                tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't record the compaction");
                return;
            }
        }
        // Its last reading is from before the summary: the next one gives what the compaction left.
        if let Some(conn) = self.conn.as_mut() {
            conn.usage.remove(&sid);
        }
        if let Err(error) = memory::compacted(&self.hub.store, self.cfg.owner(), &sid) {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't record the compaction");
        }
        crate::remote_work::notice::compacted(&self.hub.store, &self.cfg.id, &sid);
        let mut c = self.conversation(&sid);
        c.compacted(self.compacting.is_some(), self.compacting == Some(true), now_ms());
        self.save_conversation(&sid, &c);
        let _ = self.dreamer.send(memory::DreamEvent::Flush);
        let data = json!({
            "text": "Earlier context was summarized to make room.",
            "style": "info",
            "compaction": {"summary": Value::Null, "byHost": self.compacting.is_some()},
        });
        self.compaction_notice = self.add(EntryKind::Notice, self.turn.unwrap_or(0), data).map(|e| e.id);
        if let Some(summary) = summary {
            self.keep_summary(&sid, &summary);
        }
    }

    /// The harness's summary: shown on the compaction's line in the chat, and kept for a later handoff.
    fn keep_summary(&mut self, session: &str, summary: &str) {
        if let Err(error) = self.hub.store.kv_set(&handoff::summary_key(&self.cfg.id, session), summary) {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't keep the summary");
        }
        if let Some(id) = &self.compaction_notice
            && let Some(mut entry) = self.hub.store.entry(id)
        {
            entry.data["compaction"]["summary"] = summary.into();
            self.hub.set_entry(id, &entry.data);
        }
    }

    /// After a turn in the main chat: record it, learn the cache's life from it, and compact or prepare a rollover
    /// when that's due.
    pub(super) fn after_turn(&mut self, done: &Done) {
        let compacting = self.settle_compaction(done);
        self.settle_summary(done);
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
        if !self.in_main_chat() {
            return;
        }
        let Some(sid) = self.turn_session.clone() else { return };
        let now = now_ms();
        let mut c = self.conversation(&sid);
        if let Some(&(used, size)) = self.conn.as_ref().and_then(|conn| conn.usage.get(&sid)) {
            c.usage(used, size);
            // The apps offer the setting once the bot's own agent tells its window, with sizes up to what it holds.
            if self.note_agent_window(size) && login::of(&self.cfg) == login::of(&self.base) {
                self.hub.emit_bot(&self.cfg.id);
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
        if c.rollover_declined
            && let Err(error) = self.hub.store.kv_set(&long_kept_key(&self.cfg.id), &sid)
        {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't record the kept conversation");
        }
        c.turn_ended(now);
        self.save_conversation(&sid, &c);
        let decision = rules::at_turn_end(&c, self.threshold(), now);
        match self.rollover_reason(decision) {
            Some(handoff::Reason::Long) if self.hub.store.kv_get(&long_kept_key(&self.cfg.id)) == Some(sid.clone()) => {
            }
            Some(reason) => {
                if self.draft_handoff(&sid, reason) {
                    let (agent, at) = (&self.cfg.backend, self.threshold());
                    if let Decision::Rollover(guard) = decision {
                        crate::analytics::context_rolled_over(&self.hub, agent, at, guard);
                    } else {
                        crate::analytics::context_compacted(&self.hub, agent, false, at, CompactBy::Rollover);
                    }
                }
            }
            None if decision == Decision::Compact => self.queue.push_back(Queued::Compact { idle: false }),
            None => {}
        }
    }

    /// Settles the host's compaction turn that just ended, if this was one, and returns whether it was (idle or not).
    /// An agent that sends no `compaction_update`, and whose usage didn't visibly fall, still ran the command it lists
    /// for compacting: it counts, so the loop guard and the next turn's instructions see it.
    fn settle_compaction(&mut self, done: &Done) -> Option<bool> {
        self.compacting?;
        let unconfirmed = done.is_ok()
            && self.compaction_notice.is_none()
            && self.conn.as_ref().is_some_and(|c| !c.reports_compaction);
        if unconfirmed {
            self.compacted(&format!("command-{}", now_ms()), None);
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

    /// Tells when a compaction Claude Code reported in the turn that just ended, whoever started it, left no summary:
    /// its line in the chat and the next handoff then go without one. The notice is forgotten either way, so each
    /// compaction is told once.
    fn settle_summary(&mut self, done: &Done) {
        let Some(notice) = self.compaction_notice.take().and_then(|id| self.hub.store.entry(&id)) else { return };
        if done.is_ok() && summary_missing(self.adapter(), &notice.data) {
            crate::analytics::context_compaction_failed(&self.hub, &self.cfg.backend, CompactionFailure::NoSummary);
        }
    }

    /// The new conversation the end-of-turn decision starts from a handoff, and why: a rollover, or a compaction for
    /// an agent that lists no command for it.
    fn rollover_reason(&self, decision: Decision) -> Option<handoff::Reason> {
        match decision {
            Decision::Rollover(_) => Some(handoff::Reason::Full),
            Decision::Compact if self.compact_command().is_none() => Some(handoff::Reason::Long),
            Decision::Compact | Decision::Keep => None,
        }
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
        let at = self.threshold();
        if self.compacts_here() && rules::while_idle(&c, at, self.idle_compaction(), life, now) == Decision::Compact {
            self.queue.push_back(Queued::Compact { idle: true });
        } else if rules::rollover_due(&c, at, life, now) && handoff::pending(&self.hub.store, &self.cfg.id).is_none() {
            let reason = if now - c.last_turn >= life.ms() { handoff::Reason::Cold } else { handoff::Reason::Away };
            self.draft_handoff(&sid, reason);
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
        if let Err(error) = self.hub.store.kv_delete(&long_kept_key(&self.cfg.id)) {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't forget the kept conversation");
        }
        let Some(sid) = &self.session_id else { return };
        let Some((card, _)) = handoff::pending(&self.hub.store, &self.cfg.id) else { return };
        let (c, at, now) = (self.conversation(sid), self.threshold(), now_ms());
        if !rules::rollover_due(&c, at, self.cache_life(), now)
            && self.rollover_reason(rules::at_turn_end(&c, at, now)).is_none()
        {
            handoff::withdraw(&self.hub, &self.cfg.id, &card);
        }
    }

    /// The user started a new session themselves: nothing of the old conversation is carried into it, neither a
    /// card waiting in the chat nor a handoff taken for a turn that couldn't start.
    pub(super) fn drop_handoff(&mut self) {
        self.handoff = None;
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

    /// Runs a compaction the host decided on, as a hidden turn in the main chat. Dreaming goes first; the session and
    /// its instructions stay as they are.
    pub(super) async fn start_compaction(&mut self, idle: bool, done_tx: &tokio::sync::mpsc::UnboundedSender<Done>) {
        let (Some(sid), Some(command)) = (self.session_id.clone(), self.compact_command()) else { return };
        // Decided when it was queued; another turn or a change of the setting may have come first.
        let (mut c, at, now) = (self.conversation(&sid), self.threshold(), now_ms());
        let due = if idle {
            rules::while_idle(&c, at, self.idle_compaction(), self.cache_life(), now)
        } else {
            rules::at_turn_end(&c, at, now)
        };
        if due != Decision::Compact {
            return;
        }
        if idle {
            // Tried once per stretch of idle: a compaction that fails isn't queued again every check, holding the agent.
            c.idle_compacted = true;
            self.save_conversation(&sid, &c);
        }
        if self.adapter() == Adapter::Other
            && commands::compaction_command_shadowed(&self.hub.store, &self.cfg, &command)
        {
            crate::analytics::context_compaction_failed(&self.hub, &self.cfg.backend, CompactionFailure::SkillShadowed);
        }
        crate::analytics::context_compacted(&self.hub, &self.cfg.backend, idle, at, CompactBy::Command);
        let _ = self.dreamer.send(memory::DreamEvent::Flush);
        self.compacting = Some(idle);
        self.compaction_notice = None;
        self.raw_prompt = true;
        // A compaction has no messages to send again: nothing of an earlier turn is restored into it.
        self.forget_tried();
        if let Err(e) = self.start_turn(Lane::main(&self.cfg.id), &[], &command, true, done_tx).await {
            self.compacting = None;
            crate::analytics::context_compaction_failed(&self.hub, &self.cfg.backend, CompactionFailure::StartFailed);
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
            if rules::rollover_due(&c, self.threshold(), life, now_ms()) {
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

/// Whether a session's context use fell the way it does when the agent summarizes it: by more than half.
fn compacted_by_usage(before: Option<u64>, used: u64) -> bool {
    before.is_some_and(|before| before >= COMPACTED_FROM && used < before / 2)
}

/// Whether a compaction's notice lacks the summary its agent should have sent: Claude Code writes one after every
/// compaction, the other agents report none.
fn summary_missing(adapter: Adapter, notice: &Value) -> bool {
    adapter == Adapter::Claude && notice["compaction"]["summary"].is_null()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[tokio::test]
    async fn a_compaction_skipped_in_a_fresh_session_reports_why() {
        use super::super::test_support::{SID, turbo_cfg, turbo_test_actor};
        use crate::chat::calls::context::tests::hub;
        use codync_agent::acp::Capabilities;
        use codync_network::Access;

        crate::agent::init_runtime();
        let dir = std::env::temp_dir().join(format!("codync-compaction-fresh-{}", uuid::Uuid::new_v4()));
        let mut cfg = turbo_cfg("compaction-fresh", &dir, None, false);
        cfg.backend = "codex".into();
        cfg.mode = None;
        cfg.model = None;
        cfg.plain = true;
        cfg.compaction = Threshold::Early;
        let mut fixture = turbo_test_actor(hub(), cfg, &dir, Access::Allow, Some(false)).await;
        let actor = &mut fixture.actor;
        actor.hub.store.save_bot(&actor.cfg).unwrap();
        let conn = actor.conn.as_mut().unwrap();
        conn.sessions = Capabilities::from_initialize(&json!({"agentInfo": {"name": "codync-codex"}}));
        actor.set_session(None, Some("saved-session"));
        actor.save_conversation(
            "saved-session",
            &Conversation { used: 160_000, size: 200_000, ..Conversation::default() },
        );
        let (done_tx, _done_rx) = tokio::sync::mpsc::unbounded_channel();

        actor.start_compaction(false, &done_tx).await;
        assert_eq!(actor.session_id.as_deref(), Some(SID), "a fresh session was opened");
        assert!(actor.prompt_id.is_none(), "the new session did not get the compact command");
        assert!(actor.compacting.is_none());

        actor.set_session(None, Some("another-saved-session"));
        actor.start_turn(actor.lane.clone(), &[], "resume a stopped turn", true, &done_tx).await.unwrap();
        assert_eq!(actor.session_id.as_deref(), Some(SID));
        let events = actor.hub.analytics.take_events();
        assert!(
            events.iter().any(|event| event["event"] == "context_compacted" && event["properties"]["how"] == "command")
        );
        let failures: Vec<_> = events.iter().filter(|event| event["event"] == "context_compaction_failed").collect();
        assert_eq!(failures.len(), 1, "only the skipped compaction is counted");
        assert_eq!(failures[0]["properties"]["reason"], "fresh_session");
        actor.kill_agent().await;
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn only_claudes_compaction_is_missing_a_summary_it_never_sent() {
        let notice = |summary: Value| json!({"compaction": {"summary": summary, "byHost": false}});
        assert!(summary_missing(Adapter::Claude, &notice(Value::Null)));
        assert!(!summary_missing(Adapter::Claude, &notice("Summary: ...".into())));
        assert!(!summary_missing(Adapter::Codex, &notice(Value::Null)), "Codex reports no summary");
        assert!(!summary_missing(Adapter::Other, &notice(Value::Null)));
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
