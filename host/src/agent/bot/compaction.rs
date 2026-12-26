//! The bot's conversations as they fill up ([design](../../../../docs/design/bot-memory.md#compaction)): what the
//! agent reports about its context and its own compactions, and the rollovers the host starts; the compactions it
//! starts are rebases (`rebase`). The rules are `codync_mem::compaction`; this records what it needs and acts on what
//! it decides.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use super::background_tasks::own_turn_wait;
use super::cache_ttl::Turn;
use super::fallback::context_window;
use super::rebase::Rebase;
use super::{Actor, Adapter, Conn, Done, FreeRestart, NoticeStyle, Queued};
use crate::agent::fallback::login;
use crate::analytics::{CompactionFailure, RebaseCause};
use crate::chat::{context, handoff, memory};
use crate::store::{BotConfig, EntryKind, Store, now_ms};
use codync_agent::acp::StopReason;
use codync_agent::acp::claude::compact_room;
use codync_agent::events::{Compaction, CompactionState};
use codync_mem::compaction::{self as rules, Cache, Conversation, Decision, Threshold};
use serde_json::{Value, json};

/// Context use below which a fall isn't read as a compaction: a short session has little to summarize.
const COMPACTED_FROM: u64 = 20_000;
/// How long a compaction no turn runs is waited for, one the agent began by itself or one in place (`in_place`).
pub(super) const AGENT_COMPACTS: Duration = codync_agent::compaction::LONGEST;
/// What a chat shows while Codync compacts it.
pub(super) const SUMMARIZING: &str = "Summarizing the earlier conversation…";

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
/// the agent starts; a Claude Code session it is too small for gets a larger one ([`Actor::raised_size`]). None: the
/// agent's own setting, the user's Claude Code or Codex config.
pub(super) fn agent_compact_at(cfg: &BotConfig) -> Option<u64> {
    match cfg.compaction {
        Threshold::Tokens(n) => Some(n),
        _ => None,
    }
}

/// The command Codync compacts the bot's chat with, as the apps show it (`idleCompactionVia`): Claude Code's and
/// Codex's `/compact`, another agent's the one it lists for that; none where it lists none, and Codync starts a new
/// session with a summary instead.
pub(crate) fn compact_command(store: &Store, cfg: &BotConfig) -> Option<String> {
    command_of(store, cfg, harness_adapter(&cfg.backend))
}

/// The command that makes agent `adapter` of bot `cfg` compact, without Claude's keep-list: Codex's `/compact` goes
/// through `thread/compact/start`, another agent's is the one it lists for that, if any
/// ([`codync_agent::compaction::command`]).
fn command_of(store: &Store, cfg: &BotConfig, adapter: Adapter) -> Option<String> {
    match adapter {
        Adapter::Claude | Adapter::Codex => Some("/compact".into()),
        Adapter::Other => {
            let listed = super::commands::listed(store, cfg, &cfg.backend);
            codync_agent::compaction::command(&cfg.backend, listed.iter().filter(|c| !c.skill).map(|c| c.name.as_str()))
        }
    }
}

/// The adapter a backend runs, before its agent has answered.
pub(super) fn harness_adapter(backend: &str) -> Adapter {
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
pub(super) fn conversation(store: &Store, bot: &str, session: &str) -> Conversation {
    store.kv_get(&conversation_key(bot, session)).and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default()
}

impl Actor {
    fn conversation_key(&self, session: &str) -> String {
        conversation_key(&self.cfg.id, session)
    }

    pub(super) fn conversation(&self, session: &str) -> Conversation {
        conversation(&self.hub.store, &self.cfg.id, session)
    }

    pub(super) fn save_conversation(&self, session: &str, c: &Conversation) {
        let saved = serde_json::to_string(c)
            .map_err(anyhow::Error::from)
            .and_then(|v| self.hub.store.kv_set(&self.conversation_key(session), &v));
        if let Err(error) = saved {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't record the conversation");
        }
    }

    /// The bot's own chat, not a room or a workflow step: the conversation the user comes
    /// back to, and the only one compacted ahead of time.
    pub(super) fn in_main_chat(&self) -> bool {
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
    pub(super) fn compact_command(&self) -> Option<String> {
        let adapter = self.adapter();
        let command = command_of(&self.hub.store, &self.cfg, adapter)?;
        Some(if adapter == Adapter::Claude { format!("{command} {}", context::keep_list()) } else { command })
    }

    pub(super) fn threshold(&self) -> Threshold {
        threshold(&self.hub.store, &self.cfg, self.conn.as_ref().map(Conn::adapter))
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

    /// The turn running in session `sid`, if one is: a workflow step's runs in a session of its own, with the chat's at
    /// rest beside it.
    pub(super) fn turn_in(&self, sid: &str) -> Option<i64> {
        self.turn.filter(|_| self.turn_session.as_deref() == Some(sid))
    }

    /// Whether the agent began a compaction of the chat by itself, at rest, and hasn't said it ended: Codync's own
    /// waits for it, for a while.
    pub(super) fn agent_compacts(&self) -> bool {
        self.conn.as_ref().and_then(|c| c.own_compaction).is_some_and(|since| since.elapsed() < AGENT_COMPACTS)
    }

    /// The context use and the window the agent last reported of its session `sid`.
    fn reported_usage(&self, sid: &str) -> Option<(u64, u64)> {
        self.conn.as_ref()?.usage.get(sid).copied()
    }

    /// The agent reported the context use of its session `sid`.
    pub(super) fn track_usage(&mut self, sid: &str, used: u64, size: u64) {
        // A thread's header shows how full its conversation is.
        if crate::store::is_side_id(&self.cfg.id) && self.session_id.as_deref() == Some(sid) {
            crate::chat::work::context_use::record(&self.hub, &self.cfg.id, used, size);
        }
        // Claude Code says its window only as a turn ends.
        let size = if size > 0 { size } else { self.conversation(sid).size };
        let Some(conn) = self.conn.as_mut() else { return };
        let inferred = record_usage(&mut conn.usage, sid, used, size);
        if !conn.reports_compaction && inferred {
            self.compacted(sid, &format!("usage-{}", now_ms()), None);
            // The report that showed the compaction is already from after it.
            if let Some(conn) = self.conn.as_mut() {
                conn.usage.insert(sid.to_owned(), (used, size));
            }
        }
        if used == 0 {
            return;
        }
        let mut c = self.conversation(sid);
        // What a compaction left is known now: by its turn's end the context has filled up again. The window, without
        // which no size is raised, comes only at that end in a session's first turn.
        let news = c.left(used) || (c.after.is_some() && c.size != size);
        if news {
            c.size = size;
            self.raise_compact_size(&mut c);
        }
        // A turn's readings are recorded as it ends (`after_turn`); at rest nothing else would.
        let at_rest = self.turn_in(sid).is_none();
        if at_rest {
            c.usage(used, size);
        }
        if at_rest || news {
            self.save_conversation(sid, &c);
        }
    }

    /// A size the user set for Claude Code is too close to what its summaries leave (#1626): it would summarize every
    /// few calls and then give up. This conversation gets a larger one, from its agent's next start, which its next
    /// turn brings.
    fn raise_compact_size(&mut self, c: &mut Conversation) {
        let Some(chosen) = agent_compact_at(&self.cfg).filter(|_| self.adapter() == Adapter::Claude) else { return };
        let Some(raised) = compact_room(c.agent_size(chosen)).and_then(|room| c.raise(chosen, room)) else { return };
        self.restart_when_free.get_or_insert(FreeRestart::LargerSize);
        crate::analytics::compact_size_raised(&self.hub, &self.cfg.backend, chosen, raised);
        let (left, chosen, raised) = (thousands(c.after.unwrap_or_default()), thousands(chosen), thousands(raised));
        let text = format!(
            "A summary still left about {left} tokens in this conversation, too close to the {chosen} set in “Summarize \
             long chats”. From the next message on, it is summarized at {raised} instead."
        );
        self.notice(&text, NoticeStyle::Info);
    }

    /// The size session `sid` compacts at where that isn't the bot's own ([`Self::raise_compact_size`]).
    pub(super) fn raised_size(&self, sid: &str) -> Option<u64> {
        let chosen = agent_compact_at(&self.cfg)?;
        Some(self.conversation(sid).agent_size(chosen)).filter(|size| *size > chosen)
    }

    /// `done`, where Claude Code gave up because its context filled up again right after each summary: with a size of
    /// the user's own, that size is why, not the large file Claude Code's words suggest.
    pub(super) fn explain_thrashing(&self, done: Done) -> Done {
        let error = match done {
            Err(error) if codync_agent::acp::claude::compaction_thrashed(&error.to_string()) => error,
            done => return done,
        };
        let raised = self.turn_session.as_deref().and_then(|sid| self.raised_size(sid));
        // One too small to be given to Claude Code isn't why.
        let sized = agent_compact_at(&self.cfg).filter(|chosen| compact_room(raised.unwrap_or(*chosen)).is_some());
        let reason = if sized.is_some() { CompactionFailure::SizeTooSmall } else { CompactionFailure::Thrashing };
        crate::analytics::context_compaction_failed(&self.hub, &self.cfg.backend, reason);
        let Some(chosen) = sized else { return Err(error) };
        let chosen = thousands(chosen);
        Err(error.context(match raised.map(thousands) {
            Some(raised) => format!(
                "This conversation filled up again right after each summary: the {chosen} set in “Summarize long chats” \
                 is too small for it. It is summarized at {raised} from now on. Send a message to go on."
            ),
            None => format!(
                "This conversation filled up again right after each summary: the {chosen} set in “Summarize long chats” \
                 is too small for it. Pick a larger size, or Auto."
            ),
        }))
    }

    /// The agent summarized its session `sid`: the next turn is told again what the summary may have dropped (see
    /// `context`, `memory::compacted`), a harness that got its instructions in its first message gets them again, and
    /// the chat shows the summary. One Codync didn't start (the agent's own, mid-turn at its limit, or at rest) is
    /// `context_compacted`; the rebase condition applies once its turn ends.
    pub(super) fn compacted(&mut self, sid: &str, id: &str, summary: Option<String>) {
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
        // Its last reading is from before the summary: the next one gives what the compaction left.
        if let Some(conn) = self.conn.as_mut() {
            conn.usage.remove(sid);
        }
        if let Err(error) = memory::compacted(&self.hub.store, self.cfg.owner(), sid) {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't record the compaction");
        }
        self.compacted_away.insert(sid.to_owned());
        self.fork_compacted(sid);
        if let Some((page, side)) = crate::chat::group::chats::place(&self.cfg.id) {
            crate::chat::rounds::summarized(&self.hub, page, side);
        }
        crate::remote_work::notice::compacted(&self.hub.store, &self.cfg.id, sid);
        crate::market::told::compacted(&self.hub.store, &self.cfg.id, sid);
        let turn = self.turn_in(sid);
        let asked = self.asked_in(sid).map(|rebase| rebase.cause);
        if asked.is_none() {
            crate::analytics::context_compacted(&self.hub, &self.cfg.backend, self.threshold(), turn.is_none());
        }
        // The user's own `/compact` is theirs, not the host's: it doesn't count toward the loop guard.
        let by_host = asked.is_some_and(|cause| cause != RebaseCause::Manual);
        let mut c = self.conversation(sid);
        c.compacted(by_host, now_ms());
        self.save_conversation(sid, &c);
        let _ = self.dreamer.send(memory::DreamEvent::Flush);
        let data = json!({
            "text": "Earlier context was summarized to make room.",
            "style": "info",
            "compaction": {"summary": Value::Null, "byHost": by_host},
        });
        let notice = match turn {
            Some(turn) => self.add(EntryKind::Notice, turn, data),
            None => self.add_between_turns(EntryKind::Notice, &data),
        };
        self.compaction_notice = notice.map(|e| e.id);
        if let Some(summary) = summary {
            self.keep_summary(sid, &summary);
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

    /// After a turn in the main chat: record it, learn the cache's life from it, and rebase or prepare a rollover
    /// when that's due. A rebase whose compaction this turn was goes on once the turn is over
    /// (`Actor::finish_rebase`).
    pub(super) fn after_turn(&mut self, done: &Done) {
        let rebase = self.settle_compaction(done);
        let compacting = rebase.is_some();
        self.rebase_ended = rebase;
        self.settle_summary(done);
        // The compaction turn itself is no turn of the conversation: its usage says nothing of the cache's TTL.
        let ttl = match &self.turn_session {
            Some(sid) if !compacting && self.in_main_chat() => {
                let (sid, c) = (sid.clone(), self.conversation(sid));
                // The pause before this turn: from the last one's end to this one's start.
                let started = self.hub.runtime(&self.id()).started_at;
                let turn = Turn {
                    usage: done.as_ref().map_or(&Value::Null, |answer| &answer["usage"]),
                    first_call: self.first_call,
                    pause_ms: started.filter(|_| c.turns_since > 0).map(|at| at - c.last_turn),
                    before: c.used,
                    after: self.reported_usage(&sid).map_or(c.used, |(used, _)| used),
                    tools: !self.tools.is_empty(),
                    compactions: c.compactions,
                };
                Some(self.learn_ttl(&sid, &turn))
            }
            _ => None,
        };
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
                life_min = ttl.map(|t| t.warm_for / 60_000),
                source = ttl.map(|t| t.source.as_str()),
                "turn usage"
            );
        }
        if !self.in_main_chat() {
            return;
        }
        let Some(sid) = self.turn_session.clone() else { return };
        let now = now_ms();
        let mut c = self.conversation(&sid);
        if let Some((used, size)) = self.reported_usage(&sid) {
            c.usage(used, size);
            // The apps offer the setting once the bot's own agent tells its window, with sizes up to what it holds.
            if self.note_agent_window(size) && login::of(&self.cfg) == login::of(&self.base) {
                self.hub.emit_bot(&self.cfg.id);
            }
        }
        // The compaction turn itself is no turn of the conversation: it neither counts nor resets the idle clock.
        if compacting {
            self.save_conversation(&sid, &c);
            return;
        }
        c.turn_ended(now);
        self.save_conversation(&sid, &c);
        match rules::at_turn_end(&c, self.threshold(), now) {
            Decision::Rollover(guard) => {
                if self.draft_handoff(&sid, handoff::Reason::Full) {
                    crate::analytics::context_rolled_over(&self.hub, &self.cfg.backend, self.threshold(), guard);
                }
            }
            Decision::Compact => self.queue.push_back(Queued::Rebase(Rebase::new(RebaseCause::Threshold, Cache::Warm))),
            Decision::Keep => {}
        }
    }

    /// The compaction Codync asked for that runs in session `sid`, as a turn or in place.
    pub(super) fn asked_in(&mut self, sid: &str) -> Option<&mut Rebase> {
        let turns = self.turn_session.as_deref() == Some(sid);
        self.compacting
            .as_mut()
            .filter(|_| turns)
            .or_else(|| self.in_place.as_mut().and_then(|running| running.of(sid)))
    }

    /// Whether the running turn is a compaction the user didn't ask for.
    pub(super) fn compacts_unasked(&self) -> bool {
        self.compacting.as_ref().is_some_and(|rebase| rebase.cause != RebaseCause::Manual)
    }

    /// Settles the host's compaction turn that just ended, if this was one, and returns its rebase with whether it went
    /// through ([`Self::settle_asked`]).
    fn settle_compaction(&mut self, done: &Done) -> Option<(Rebase, bool)> {
        let told = self.compacting.as_ref()?.told;
        let sid = self.turn_session.clone();
        let ok = sid.is_some_and(|sid| self.settle_asked(&sid, told, done, self.stop_requested));
        self.compacting.take().map(|rebase| (rebase, ok))
    }

    /// Whether the compaction Codync asked for in session `sid`, now answered with `done`, went through: one stopped (by
    /// the user, or the agent answering `cancelled`) or failed didn't, also where the agent `told` of that and answers
    /// as if done (Claude Code). Nor did one that is answered before it is over (Kimi Code), unless the agent `told` that
    /// it is. Any other agent that sends no `compaction_update`, and whose usage didn't visibly fall, still ran the
    /// command it lists for compacting: it counts, so the loop guard and the next turn's instructions see it.
    pub(super) fn settle_asked(
        &mut self,
        sid: &str,
        told: Option<CompactionState>,
        done: &Done,
        stopped: bool,
    ) -> bool {
        let cancelled = stopped || done.as_ref().is_ok_and(|answer| StopReason::of(answer) == StopReason::Cancelled);
        let answers_early = !codync_agent::compaction::done_when_answered(&self.cfg.backend);
        let failure = match done {
            _ if cancelled => Some(CompactionFailure::Cancelled),
            Err(_) => Some(CompactionFailure::TurnFailed),
            Ok(_) if told == Some(CompactionState::Failed) => Some(CompactionFailure::Failed),
            Ok(_) if answers_early && told != Some(CompactionState::Done) => Some(CompactionFailure::Unfinished),
            Ok(_) if self.compaction_notice.is_none() && self.conn.as_ref().is_some_and(|c| !c.reports_compaction) => {
                Some(CompactionFailure::Unconfirmed)
            }
            Ok(_) => None,
        };
        if let Some(reason) = failure {
            crate::analytics::context_compaction_failed(&self.hub, &self.cfg.backend, reason);
        }
        let ok = matches!(failure, None | Some(CompactionFailure::Unconfirmed));
        if failure == Some(CompactionFailure::Unconfirmed) {
            self.compacted(sid, &format!("command-{}", now_ms()), None);
        } else if !ok && self.session_id.as_deref() == Some(sid) {
            // A message that came meanwhile doesn't wait for a second try.
            self.rebase_attempted(sid);
        }
        // Work that ended meanwhile is answered only now.
        if let Some(due) = &mut self.own_turn_due {
            *due = Instant::now() + own_turn_wait();
        }
        ok
    }

    /// The agent said how a compaction of its session goes: what a turn that ends with nothing else said has to tell of
    /// one that `failed` ([`Self::tell_not_compacted`]).
    pub(super) fn note_not_compacted(&mut self, compaction: &Compaction) {
        self.not_compacted = (compaction.state == CompactionState::Failed).then(|| match &compaction.error {
            Some(why) => format!("The conversation wasn't summarized: {why}"),
            None => "The conversation wasn't summarized.".into(),
        });
    }

    /// The user's own compaction, in the chat or a thread, came to nothing and the agent ended its turn without a word:
    /// the chat says so.
    pub(super) fn tell_not_compacted(&mut self) {
        let Some(line) = self.not_compacted.take() else { return };
        if self.turn_text.as_deref().is_some_and(|text| self.is_compact(text)) {
            self.notice(&line, NoticeStyle::Error);
        }
    }

    /// Tells when a compaction Claude Code reported in the turn that just ended, whoever started it, left no summary:
    /// its line in the chat and the next handoff then go without one. The notice is forgotten either way, so each
    /// compaction is told once.
    pub(super) fn settle_summary(&mut self, done: &Done) {
        let Some(notice) = self.compaction_notice.take().and_then(|id| self.hub.store.entry(&id)) else { return };
        if done.is_ok() && summary_missing(self.adapter(), &notice.data) {
            crate::analytics::context_compaction_failed(&self.hub, &self.cfg.backend, CompactionFailure::NoSummary);
        }
    }

    /// While the bot is at rest, and before a message: once the next message should start a new conversation, put the
    /// handoff in the chat for the user to review.
    pub(super) fn tend_idle(&mut self) {
        let Some(sid) = self.session_id.clone() else { return };
        let c = self.settle_kept(&sid);
        if c.last_turn == 0 {
            return;
        }
        let (now, idle) = (now_ms(), self.idle());
        let due = rules::rollover_due(&c, self.threshold(), &idle, now);
        if due && handoff::pending(&self.hub.store, &self.cfg.id).is_none() {
            let reason = if idle.ttl.cold(now - c.last_turn) { handoff::Reason::Cold } else { handoff::Reason::Away };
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

    /// The user changed when the chat is summarized, at its limit or while idle: a fresh conversation the new setting
    /// doesn't call for is withdrawn, and the old one goes on.
    pub(super) fn threshold_changed(&self) {
        let Some(sid) = &self.session_id else { return };
        let Some((card, _)) = handoff::pending(&self.hub.store, &self.cfg.id) else { return };
        let (c, at, now) = (self.conversation(sid), self.threshold(), now_ms());
        if !rules::rollover_due(&c, at, &self.idle(), now)
            && !matches!(rules::at_turn_end(&c, at, now), Decision::Rollover(_))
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

    /// Puts a handoff card in the chat unless one is waiting already, or its agent runs work it answers in this very
    /// conversation; returns whether it did.
    fn draft_handoff(&mut self, session: &str, reason: handoff::Reason) -> bool {
        if handoff::pending(&self.hub.store, &self.cfg.id).is_some() || self.answers_later() {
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

    /// Before the user's message in the main chat: a handoff waiting for it starts a new conversation. Returns the
    /// handoff to put before the message.
    pub(super) fn take_handoff(&mut self) -> Option<String> {
        // A rollover that came due since the last tick gets its card now, without the chance to edit it.
        self.tend_idle();
        let (id, text) = handoff::pending(&self.hub.store, &self.cfg.id)?;
        handoff::sent(&self.hub, &self.cfg.id, &id);
        self.forget_session();
        Some(text)
    }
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

/// `154_254` as `154K`, the way the apps show a size.
fn thousands(tokens: u64) -> String {
    format!("{}K", (tokens + 500) / 1000)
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
    use codync_mem::cache_ttl::{CacheTtl, Source};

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
        let five = CacheTtl::exact(CacheTtl::FIVE_MINUTES, Source::Usage);
        let idle = rules::Idle::recommended(five, rules::LARGE);
        assert!(!rules::rollover_due(&cold, threshold(&store, &cfg, None), &idle, 2 * 3_600_000));
        std::fs::remove_file(&path).ok();
    }

    // The stand-in agent the actor is built with runs on Unix.
    #[cfg(unix)]
    mod alerts {
        use super::*;
        use crate::agent::bot::test_support::{SID, TurboFixture, turbo_cfg, turbo_test_actor};
        use crate::chat::calls::context::tests::hub;
        use codync_agent::acp::Incoming;
        use codync_network::Access;
        use tokio::sync::{broadcast, mpsc};

        /// A chat whose agent lists `/compact`, and answers it as any prompt: with "done".
        struct Chat {
            fixture: TurboFixture,
            sent: broadcast::Receiver<Value>,
            done_tx: mpsc::UnboundedSender<Done>,
            done_rx: mpsc::UnboundedReceiver<Done>,
        }

        impl Chat {
            async fn open(name: &str) -> Self {
                crate::agent::init_runtime();
                let dir = std::env::temp_dir().join(format!("codync-{name}-{}", uuid::Uuid::new_v4()));
                let mut cfg = turbo_cfg(name, &dir, None, false);
                cfg.mode = Some("default".into());
                let fixture = turbo_test_actor(hub(), cfg, &dir, Access::Allow, Some(false)).await;
                let actor = &fixture.actor;
                let listed = json!({"agent": actor.cfg.backend, "commands": [{"name": "compact"}]});
                actor
                    .hub
                    .store
                    .kv_set(&format!("agent.commands.{}", actor.cfg.id), &listed.to_string())
                    .expect("listed");
                let sent = actor.hub.events.subscribe();
                let (done_tx, done_rx) = mpsc::unbounded_channel();
                Self { fixture, sent, done_tx, done_rx }
            }

            /// Codync compacts it while its user is away.
            async fn compacts(&mut self) {
                let rebase = Rebase::new(RebaseCause::IdleTick, Cache::Warm);
                self.fixture.actor.start_rebase(rebase, &self.done_tx).await;
            }

            /// Its agent says `update` while the turn runs.
            async fn hears(&mut self, update: Value) {
                let update = codync_agent::events::Update::parse(&json!({"sessionId": SID, "update": update}));
                self.fixture.actor.on_incoming(Some(Incoming::Update(update))).await;
            }

            /// Its agent's answer to the running turn.
            async fn answer(&mut self) -> Done {
                let answer = tokio::time::timeout(Duration::from_secs(20), self.done_rx.recv()).await;
                answer.expect("answered in time").expect("answered")
            }

            /// The running turn ends with `done`: how many alerts went out since the last one, and its chat's replies.
            async fn ends(&mut self, done: Done) -> (usize, Vec<String>) {
                let actor = &mut self.fixture.actor;
                actor.on_turn_done(done, &self.done_tx).await;
                let alerts = std::iter::from_fn(|| self.sent.try_recv().ok()).filter(|e| e["type"] == "alert").count();
                let chat = actor.hub.store.history(&actor.cfg.id, i64::MAX, 50).expect("the chat");
                let replies =
                    chat.iter().filter(|e| e.kind == "agent").map(|e| e.data["text"].as_str().unwrap_or_default());
                (alerts, replies.map(str::to_owned).collect())
            }

            /// The alerts `alert_skipped` says it didn't send, and why. Asked once, at the end.
            fn skipped(&self) -> Vec<(Value, Value)> {
                let events = self.fixture.actor.hub.analytics.take_events();
                let skipped = events.into_iter().filter(|e| e["event"] == "alert_skipped");
                skipped.map(|mut e| (e["properties"]["kind"].take(), e["properties"]["reason"].take())).collect()
            }
        }

        /// Until 2.65.0 a chat compacted while its user was away told them "Finished.", or what its agent wrote of it.
        #[tokio::test]
        async fn only_a_compaction_the_user_asked_for_says_it_is_done() {
            let mut chat = Chat::open("quiet-compaction").await;
            chat.compacts().await;
            let done = chat.answer().await;
            assert_eq!(chat.ends(done).await, (0, vec![]), "nobody asked for it");
            assert_eq!(chat.fixture.actor.conversation(SID).compactions, 1);

            let actor = &mut chat.fixture.actor;
            let lane = actor.lane.clone();
            actor.queue.push_back(Queued::User { lane, entry_id: "m1".into(), text: "/compact".into() });
            actor.next_in_queue(&chat.done_tx).await;
            let done = chat.answer().await;
            assert_eq!(chat.ends(done).await, (1, vec!["done".to_owned()]), "the user's own");
            assert_eq!(chat.skipped(), [(json!("done"), json!("compaction"))]);
        }

        #[tokio::test]
        async fn a_compaction_nobody_asked_for_fails_without_an_alert() {
            let mut chat = Chat::open("failed-compaction").await;
            chat.compacts().await;
            chat.answer().await.expect("the stand-in never fails");
            assert_eq!(chat.ends(Err(anyhow::anyhow!("refused"))).await.0, 0);
            assert_eq!(chat.skipped(), [(json!("failed"), json!("compaction"))]);
        }

        #[tokio::test]
        async fn what_the_agent_says_in_a_turn_of_its_own_beside_a_compaction_is_told() {
            let mut chat = Chat::open("joined-compaction").await;
            chat.compacts().await;
            chat.hears(json!({"sessionUpdate": "async_task_spawned", "asyncTaskId": "own", "taskType": "turn"})).await;
            let said = json!({"type": "text", "text": "The build passed."});
            chat.hears(json!({"sessionUpdate": "agent_message_chunk", "content": said})).await;
            let over = json!({"sessionUpdate": "async_task_state_update", "asyncTaskId": "own", "state": "completed"});
            chat.hears(over).await;
            let done = chat.answer().await;
            assert_eq!(chat.ends(done).await, (1, vec!["The build passed.".to_owned()]));
            assert_eq!(chat.skipped(), []);
        }
    }
}
