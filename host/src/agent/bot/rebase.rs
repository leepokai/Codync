//! The rebase ([why](../../../../docs/architecture/agent-prompt-and-cache.md#6-the-rebase)): the one action that folds
//! what changed since a session opened back into its opening, the same for every agent. The agent's own compact
//! command runs first, in the session as it opened (its recorded servers and frozen prompt, so the summary reads the
//! cache), as a hidden turn with dreaming first; then the agent stops, always, and its next start takes the current
//! launch settings and reopens the session (`session/resume` first), the next message carrying the latest
//! instructions where they live in the first message. An agent with no compact command gets a new session seeded
//! with Codync's recap instead. Every compaction Codync starts is one: the user's own (`/compact`), the *Summarize
//! long chats* threshold's, and the one condition's ([`Actor::check_rebase`]), checked on every input that can
//! change it. Where the agent still runs work, which the stop would end, the condition's is a compaction in place
//! instead (`in_place`). What changed brings none by itself: once the cache is gone, the next turn reopens the session
//! with it (`Actor::takes_changes`).

use super::{Actor, Adapter, Done, FreeRestart, Queued};
use crate::analytics::{self, IdleBy, RebaseCause, RebaseHeld, RebaseOutcome, RebaseVia};
use crate::chat::{context, handoff, memory};
use crate::prompt::PatchKind;
use crate::store::{Lane, now_ms};
use codync_agent::events::CompactionState;
use codync_mem::cache_ttl::CacheTtl;
use codync_mem::compaction::{self as rules, Cache, Conversation, Due, Idle, When};
use tokio::sync::mpsc;

/// A rebase decided on: what started it, the cache it runs on, and what it folds in (read as it starts).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Rebase {
    pub(super) cause: RebaseCause,
    pub(super) cache: Cache,
    /// The context it folds, in tokens, as the agent last told it.
    pub(super) context: u64,
    pub(super) patches: Vec<PatchKind>,
    /// The context was past the size alone rebases it for.
    pub(super) size: bool,
    /// Whose time and size made it due, where those did.
    pub(super) idle: Option<IdleBy>,
    /// What its agent last said of the compaction it runs, if anything.
    pub(super) told: Option<CompactionState>,
}

impl Rebase {
    pub(super) fn new(cause: RebaseCause, cache: Cache) -> Self {
        Self { cause, cache, context: 0, patches: Vec::new(), size: false, idle: None, told: None }
    }

    /// The one that came due `now` in conversation `c`, by `idle`'s time and size where `size` says so.
    pub(super) fn due(cause: RebaseCause, c: &Conversation, idle: &Idle, size: bool, now: i64) -> Self {
        let by = if size { idle_by(idle) } else { None };
        Self { context: c.used, size, idle: by, ..Self::new(cause, cache_of(c, idle.ttl, now)) }
    }
}

impl RebaseCause {
    /// Whether it is a turn about to begin in the chat, which the rebase goes before.
    pub(super) fn returning(self) -> bool {
        match self {
            Self::Message | Self::ThreadEnd | Self::NextTurn => true,
            Self::Manual
            | Self::Threshold
            | Self::IdleTick
            | Self::TurnEnd
            | Self::BackgroundEnd
            | Self::Patch
            | Self::Wake => false,
        }
    }
}

/// Whose time and size `idle` compacts by; none for a time that never comes.
fn idle_by(idle: &Idle) -> Option<IdleBy> {
    let (When::Idle(ms) | When::Return(ms)) = idle.when() else { return None };
    Some(IdleBy { own_time: idle.own_time(), minutes: ms / 60_000, own_size: idle.own_size() })
}

/// How conversation `c`'s cache stands `now`, where it lasts `ttl`.
fn cache_of(c: &Conversation, ttl: CacheTtl, now: i64) -> Cache {
    if c.last_turn != 0 && ttl.cold(now - c.last_turn) { Cache::Cold } else { Cache::Warm }
}

/// A wall-clock gap between two of the actor's ticks (300 ms apart) past this is the computer waking from sleep, or the
/// host starting: the rebase condition is checked again.
const WOKE_AFTER_MS: i64 = 60_000;

fn after_key(bot: &str) -> String {
    format!("rebase.after.{bot}")
}

impl Actor {
    /// Whether this bot's own chat is one Codync rebases: not a thread's (its sessions are spent with their task) nor a
    /// group's.
    pub(super) fn rebases(&self) -> bool {
        !self.cfg.is_thread() && !self.cfg.is_group()
    }

    /// What `cause` changed may make the rebase due: checks the condition, and starts the rebase when it holds.
    pub(super) async fn rebase_if_due(&mut self, cause: RebaseCause, done_tx: &mpsc::UnboundedSender<Done>) {
        if self.check_rebase(cause).await && self.turn.is_none() {
            self.next_in_queue(done_tx).await;
        }
    }

    /// The rebase condition ([the
    /// rule](../../../../docs/architecture/agent-prompt-and-cache.md#7-when-the-rebase-runs-one-condition)): the bot at
    /// rest, *Compact while idle* on and not already tried on these inputs, and the conversation past its size once its
    /// time is up. A change to the bot brings none, but the few its agent's next start can't bring either
    /// ([`Self::only_rebased`]), once the cache is about to expire or gone. When it holds, the rebase goes first in the
    /// queue (a waiting turn runs behind it) and the attempt is recorded before it starts; when only the bot's work
    /// holds it, or too little new since the last compaction, `rebase` says so once. One due for its size that only work
    /// the agent runs holds is a compaction in place, right away. A rollover that is due goes first: its new session is
    /// rendered fresh. Nobody asked for one that comes with time alone (`IdleTick`, `Wake`), so a test's host starts
    /// none (`Hub::built_in_schedules`). Whether it queued one, or began one in place.
    pub(super) async fn check_rebase(&mut self, cause: RebaseCause) -> bool {
        if matches!(cause, RebaseCause::IdleTick | RebaseCause::Wake) && !self.hub.built_in_schedules() {
            return false;
        }
        if self.cfg.is_thread() {
            return self.check_waiting_thread(cause).await;
        }
        let Some(sid) = self.session_id.clone().filter(|_| self.folds()) else { return false };
        if self.compacting.is_some()
            || self.in_place.is_some()
            || self.queue.iter().any(|q| matches!(q, Queued::Rebase(_)))
        {
            return false;
        }
        let (mut c, idle, now) = (self.conversation(&sid), self.idle(), now_ms());
        let (due, changes) = (idle.due_for_size(&c, cause.returning(), now), idle.due_for_changes(&c, now));
        if (due == Due::No && !changes)
            || handoff::pending(&self.hub.store, &self.cfg.id).is_some()
            || (rules::rollover_due(&c, self.threshold(), &idle, now) && !self.answers_later())
        {
            return false;
        }
        let patches = if changes { self.only_rebased(&sid).await } else { Vec::new() };
        if due == Due::No && patches.is_empty() {
            return false;
        }
        let via = if self.compact_command().is_some() { RebaseVia::Compact } else { RebaseVia::Fresh };
        if due == Due::LittleNew && patches.is_empty() {
            if self.rebase_held(cause).await.is_none() {
                self.report_little_new(&sid, &Rebase::due(cause, &c, &idle, true, now), via);
            }
            return false;
        }
        let size = due == Due::Yes;
        let rebase = Rebase { patches, ..Rebase::due(cause, &c, &idle, size, now) };
        if let Some(held) = self.rebase_held(cause).await {
            if held == RebaseHeld::Background && size && self.compacts_in_place(&sid) {
                // Its patches stay warm: it folds none in.
                return self.compact_in_place(Rebase { patches: Vec::new(), ..rebase }, &sid).await;
            }
            if !std::mem::replace(&mut c.rebase_held, true) {
                self.save_conversation(&sid, &c);
                self.report(&rebase, via, RebaseOutcome::Skipped(held));
            }
            return false;
        }
        // Recorded before it starts.
        self.rebase_attempted(&sid);
        self.queue.push_front(Queued::Rebase(rebase));
        true
    }

    /// A rebase of session `sid` starts, or came to nothing: none is tried again until something it depends on changes
    /// ([`Self::rebase_input`]).
    pub(super) fn rebase_attempted(&self, sid: &str) {
        let mut c = self.conversation(sid);
        c.rebase_tried = true;
        self.save_conversation(sid, &c);
    }

    /// What holds a rebase that is otherwise due: a turn or a card waiting on the user, something queued (but the turn
    /// it is checked ahead of, `RebaseCause::returning`), a compaction the agent began by itself, work it runs detached,
    /// a thread of the bot's at work, or an agent taken over from the last host still to be replaced.
    async fn rebase_held(&self, cause: RebaseCause) -> Option<RebaseHeld> {
        let busy = self.turn.is_some()
            || !self.perms.is_empty()
            || !self.asked.is_empty()
            || self.open_card.is_some()
            || self.active_group.is_some()
            || self.active_workflow.is_some()
            || self.cancel_deadline.is_some();
        if busy {
            Some(RebaseHeld::Turn)
        } else if !cause.returning() && !self.queue.is_empty() {
            Some(RebaseHeld::Queue)
        } else if self.agent_compacts() {
            Some(RebaseHeld::Compacting)
        } else if self.runs_detached().await {
            Some(RebaseHeld::Background)
        } else if crate::chat::work::threads_working(&self.hub.store, &self.cfg.id) {
            Some(RebaseHeld::Threads)
        } else if self.restart_when_free == Some(FreeRestart::Adopted) {
            Some(RebaseHeld::Adopted)
        } else {
            None
        }
    }

    /// Whether the agent runs work detached, or is about to answer work that just ended, which a stop would end: a
    /// rebase's, asked only once nothing else holds it, or a restart's that can wait (`restart_when_free`).
    pub(super) async fn runs_detached(&self) -> bool {
        match &self.conn {
            _ if self.runs_in_background() || self.owes_own_turn() => true,
            Some(conn) => super::background_work::background_work(&conn.acp).await,
            None => false,
        }
    }

    /// The changes waiting for session `sid` that its agent's next start can't bring, so that only a rebase does: every
    /// one where the running agent can't reopen the session, else its instructions where they are to be rendered anew
    /// (`Snapshot::stale`), as an agent may hold on to the ones a session opened with until it is compacted.
    async fn only_rebased(&self, sid: &str) -> Vec<PatchKind> {
        if !self.reopens() {
            return self.waiting_patches(sid).await;
        }
        let stale = context::load(&self.hub.store, self.cfg.owner(), sid).is_some_and(|snapshot| snapshot.stale);
        if stale { vec![PatchKind::Instructions] } else { Vec::new() }
    }

    /// The warm patches other than memory's own that wait for session `sid`, read without taking any: its
    /// instructions (paragraphs it predates, or a re-render it waits for), its profile, a memory switch, its computers,
    /// its connectors or a server set that differs from the one it opened with, and settings the agent reads as it
    /// starts.
    pub(super) async fn waiting_patches(&self, sid: &str) -> Vec<PatchKind> {
        let (store, owner) = (&self.hub.store, self.cfg.owner());
        let mut kinds = Vec::new();
        if let Some(snapshot) = context::load(store, owner, sid) {
            let known = codync_agent::backends::harness(&self.cfg.backend).is_some();
            if snapshot.stale || !super::turn::reminders(&snapshot.system, &snapshot.told, true, known).0.is_empty() {
                kinds.push(PatchKind::Instructions);
            }
            if context::profile_update(store, &snapshot, &self.cfg).is_some_and(|(text, _)| text.is_some()) {
                kinds.push(PatchKind::Profile);
            }
        }
        if memory::switch_waits(store, owner, sid) {
            kinds.push(PatchKind::MemorySwitch);
        }
        if crate::remote_work::notice::due(&self.hub, &self.cfg, sid).is_some() {
            kinds.push(PatchKind::Computers);
        }
        let told = crate::market::told::due(store, &self.cfg.id, sid, &self.connectors_enabled()).is_some();
        if told || self.servers_changed(sid).await {
            kinds.push(PatchKind::Connectors);
        }
        if self.settings_waiting {
            kinds.push(PatchKind::Settings);
        }
        kinds
    }

    /// Whether a change may wait for the cache of this session to go, the one answer every one that would reads
    /// (`tools_change`, a warm reopen's servers): it comes in then, as the agent reopens the session or, where it can't,
    /// with a rebase ([`Self::folds`]), and that is soon enough to wait for (`Idle::changes_wait`). Anywhere else a
    /// change applies now.
    pub(super) fn changes_wait(&self) -> bool {
        self.folds() && self.idle().changes_wait()
    }

    /// Whether the condition can rebase this session: the bot's own chat, and an agent that can reopen its session
    /// after compacting (or has no compact command, so a new session follows).
    fn folds(&self) -> bool {
        self.rebases() && (self.reopens() || self.compact_command().is_none())
    }

    /// Whether a tool given to this chat waits while its session's cache is warm, told as a warm patch meanwhile: where
    /// any change may, and in a thread or group chat, whose session is append-only
    /// (docs/architecture/prompt-format.md#append-only) and takes the tools as they are once its cache is gone. One taken
    /// away never waits.
    pub(super) fn tools_wait(&self) -> bool {
        self.cfg.is_thread() || self.changes_wait()
    }

    /// Whether the running agent can reopen its session after it stops (an agent not running is taken to): one that
    /// can't keeps its process after a compaction, its changes going on as warm patches.
    fn reopens(&self) -> bool {
        self.conn.as_ref().is_none_or(|c| c.sessions.reopen().is_some())
    }

    /// Starts a rebase from the queue: the compact command as a hidden turn (the rest follows when it ends,
    /// [`Self::finish_rebase`]), or a fresh session where the agent has no command. The threshold's, decided as its
    /// turn ended, runs only while still due: another turn or a change of the setting may have come first.
    pub(super) async fn start_rebase(&mut self, mut rebase: Rebase, done_tx: &mpsc::UnboundedSender<Done>) {
        let Some(sid) = self.session_id.clone() else { return };
        if rebase.cause == RebaseCause::Threshold
            && rules::at_turn_end(&self.conversation(&sid), self.threshold(), now_ms()) != rules::Decision::Compact
        {
            return;
        }
        self.read_reasons(&mut rebase).await;
        let Some(command) = self.compact_command() else {
            return self.rebase_fresh(rebase).await;
        };
        let _ = self.dreamer.send(memory::DreamEvent::Flush);
        self.compacting = Some(rebase);
        self.compaction_notice = None;
        self.raw_prompt = true;
        // A compaction has no messages to send again: nothing of an earlier turn is restored into it.
        self.forget_tried();
        // It is no step of a chain: what the turn before it left running goes on from there.
        self.turn_hops = self.hub.team.last_hops(&self.cfg.id);
        if let Err(e) = self.start_turn(Lane::main(&self.cfg.id), &[], &command, true, done_tx).await {
            self.start_failed(&e);
        }
    }

    /// The user's own compaction (`/compact`, typed or picked, alone or with what to keep) in the bot's chat: the same
    /// rebase, its compaction the user's turn. A bare command takes Codync's keep-list. Returns the text to send.
    pub(super) async fn manual_rebase(&mut self, text: &str) -> Option<String> {
        if !self.rebases() || self.session_id.is_none() {
            return None;
        }
        let command = self.compact_command()?;
        if !self.is_compact(text) {
            return None;
        }
        let _ = self.dreamer.send(memory::DreamEvent::Flush);
        let mut rebase = Rebase::new(RebaseCause::Manual, self.cache_now());
        self.read_reasons(&mut rebase).await;
        self.compacting = Some(rebase);
        self.compaction_notice = None;
        Some(if text.trim() == command.split_whitespace().next().unwrap_or_default() { command } else { text.into() })
    }

    /// Whether `text` is the agent's compact command, the user's own compaction.
    pub(super) fn is_compact(&self, text: &str) -> bool {
        self.compact_command().is_some_and(|command| typed_compact(self.adapter(), &command, text))
    }

    /// The cache as it stands now, for a rebase that doesn't wait for the condition (the user's).
    pub(super) fn cache_now(&self) -> Cache {
        let c = self.session_id.as_deref().map(|sid| self.conversation(sid)).unwrap_or_default();
        cache_of(&c, self.cache_ttl(), now_ms())
    }

    /// A rebase's compaction turn ended (`ok`: it went through): the agent stops, and the session's records start over
    /// from what its next start opens with. One that failed leaves the session as it was, as does an agent that
    /// couldn't reopen it.
    pub(super) async fn finish_rebase(&mut self, rebase: Rebase, ok: bool) {
        let outcome = match self.session_id.clone() {
            // Compacted, but nothing rebased: not the first turn after one.
            Some(_) if ok && !self.reopens() => return self.report(&rebase, RebaseVia::Compact, RebaseOutcome::Done),
            // The user's or the threshold's compaction while the agent runs work detached, or one that work which ended
            // during it now has a turn to follow: the stop would end that, so the process stays, its changes going on as
            // warm patches until the condition's rebase.
            Some(_) if ok && self.runs_detached().await => {
                let held = RebaseOutcome::Skipped(RebaseHeld::Background);
                return self.report(&rebase, RebaseVia::Compact, held);
            }
            Some(sid) if ok => {
                self.kill_agent().await;
                match self.rebased(&sid).await {
                    Ok(()) => RebaseOutcome::Done,
                    Err(error) => {
                        tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't record the rebase");
                        RebaseOutcome::Failed
                    }
                }
            }
            _ => RebaseOutcome::Failed,
        };
        self.report_folded(&rebase, RebaseVia::Compact, outcome);
    }

    /// No compact command: the agent stops and the chat goes on in a new session, which hears the conversation so
    /// far from Codync's recap (kept across a host restart) and opens with the current launch settings.
    async fn rebase_fresh(&mut self, rebase: Rebase) {
        // Its stop would end work the agent runs detached: held, as the condition holds for it.
        if self.runs_detached().await {
            return self.report(&rebase, RebaseVia::Fresh, RebaseOutcome::Skipped(RebaseHeld::Background));
        }
        let _ = self.dreamer.send(memory::DreamEvent::Flush);
        self.kill_agent().await;
        self.owe_rebase();
        self.forget_session();
        self.settings_waiting = false;
        self.report_folded(&rebase, RebaseVia::Fresh, RebaseOutcome::Done);
    }

    /// Session `sid` was compacted and its agent stopped: what it opened with starts over. Its instructions are
    /// rendered anew (taken on the agent's system channel as it starts, else in the next message's profile, which a
    /// compaction already owes), memory is heard at the current revision, the servers it reopens with become its
    /// record (and with them what it knows of its connectors), what it was told of its computers is what its new
    /// instructions say, and its cache's TTL is learned anew.
    async fn rebased(&mut self, sid: &str) -> anyhow::Result<()> {
        let (hub, cfg, session) = (self.hub.clone(), self.cfg.clone(), sid.to_owned());
        let snapshot = tokio::task::spawn_blocking(move || context::rebase(&hub.store, &cfg, &session)).await??;
        memory::rebased(&self.hub.store, self.cfg.owner(), sid, &snapshot.memory)?;
        super::opened_servers::forget_session(&self.hub.store, &self.cfg.id, sid);
        // Its connectors start over from the servers its next start sends (`opened_with`), and its computers are in the
        // instructions just rendered: neither is owed as a warm patch any more.
        crate::market::told::forget(&self.hub.store, &self.cfg.id, sid);
        if let Some(due) = crate::remote_work::notice::due(&self.hub, &self.cfg, sid) {
            crate::remote_work::notice::mark_told(&self.hub.store, &due.key, &due.told);
        }
        self.forget_ttl(sid);
        self.settings_waiting = false;
        Ok(())
    }

    /// What `rebase` folds in, read before it starts: the context and whether it is past the size, and the patches
    /// waiting.
    async fn read_reasons(&self, rebase: &mut Rebase) {
        let Some(sid) = self.session_id.clone() else { return };
        let c = self.conversation(&sid);
        rebase.patches = self.waiting_patches(&sid).await;
        rebase.context = c.used;
        rebase.size = self.idle().large(&c, now_ms());
    }

    /// A rebase's compaction that couldn't run (its session turned out new, with nothing to compact, or the turn
    /// couldn't start).
    pub(super) fn rebase_dropped(&mut self) {
        if let Some(rebase) = self.compacting.take() {
            self.report_folded(&rebase, RebaseVia::Compact, RebaseOutcome::Failed);
        }
    }

    /// `rebase` for one that ran, and on success the next turn marked as the first after it.
    fn report_folded(&self, rebase: &Rebase, via: RebaseVia, outcome: RebaseOutcome) {
        self.report(rebase, via, outcome);
        if outcome == RebaseOutcome::Done
            && let Err(error) = self.hub.store.kv_set(&after_key(&self.cfg.id), rebase.cache.as_str())
        {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't mark the rebase");
        }
    }

    /// Session `sid` is past the size at its time, and only too little new since its last compaction leaves it as it
    /// is: `rebase`, the one that would have run, says so once an absence.
    pub(super) fn report_little_new(&self, sid: &str, rebase: &Rebase, via: RebaseVia) {
        let mut c = self.conversation(sid);
        c.little_new = true;
        self.save_conversation(sid, &c);
        self.report(rebase, via, RebaseOutcome::Skipped(RebaseHeld::LittleNew));
    }

    pub(super) fn report(&self, rebase: &Rebase, via: RebaseVia, outcome: RebaseOutcome) {
        let Rebase { cause, cache, context, ref patches, size, idle, told: _ } = *rebase;
        let (agent, chat) = (self.cfg.backend.as_str(), self.cfg.chat_kind());
        let report = analytics::Rebase { agent, chat, cache, context, cause, via, patches, size, idle, outcome };
        analytics::rebase(&self.hub, &report);
    }

    /// The bot's own chat's turn that just finished is the first after a rebase: the cache it ran on, once.
    pub(super) fn take_rebased(&self) -> Option<Cache> {
        let key = after_key(&self.cfg.id);
        let cache = match self.hub.store.kv_get(&key)?.as_str() {
            "cold" => Cache::Cold,
            _ => Cache::Warm,
        };
        if let Err(error) = self.hub.store.kv_delete(&key) {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't clear the rebase mark");
        }
        Some(cache)
    }

    /// Something the rebase depends on changed (a warm patch was added, a message came): a rebase tried or held on the
    /// old inputs may run again.
    pub(super) fn rebase_input(&self) {
        let Some(sid) = &self.session_id else { return };
        let mut c = self.conversation(sid);
        if c.rebase_tried || c.rebase_held {
            c.new_input();
            self.save_conversation(sid, &c);
        }
    }

    /// Runs on every tick of the actor: a wall-clock gap since the last one is the computer waking (or the host
    /// starting), whose cache may have gone cold meanwhile.
    pub(super) async fn tend_wake(&mut self, done_tx: &mpsc::UnboundedSender<Done>) {
        let now = now_ms();
        let last = std::mem::replace(&mut self.ticked_at, now);
        if last == 0 || now - last > WOKE_AFTER_MS {
            // The time asleep is no silence of the agent's, and Windows' clock counts it.
            self.silence.starts_over();
            self.rebase_if_due(RebaseCause::Wake, done_tx).await;
        }
    }

    /// What decides when this chat is compacted while idle: *Compact while idle* with the time and size the user chose
    /// (read off the bot as saved, a fallback agent doesn't change it), and what is known of its session's cache.
    pub(super) fn idle(&self) -> Idle {
        let cache = self.prompt_cache();
        Idle {
            compaction: crate::agent::idle_compaction::setting(&self.hub.store, &self.cfg),
            ttl: cache.ttl,
            pays_from: cache.pays_from(),
        }
    }
}

/// Whether `text` the user typed is `command`, the agent's compaction. Codex's adapter compacts only on the bare
/// command (`input::is_compact`): with words after it, Codex takes it as a message, so it's no compaction there.
fn typed_compact(adapter: Adapter, command: &str, text: &str) -> bool {
    let name = |t: &str| crate::market::slash_command(t).map(|(name, _)| name.to_owned());
    let typed = name(text).is_some_and(|typed| Some(typed) == name(command));
    typed && (adapter != Adapter::Codex || text.trim() == command)
}

#[cfg(test)]
#[path = "rebase_tests.rs"]
mod tests;
