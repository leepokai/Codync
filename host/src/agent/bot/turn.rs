//! Starting a turn and wrapping it up: final reply, notices, the reply to a requesting bot or room, alerts and memory.

use super::background_work::Left;
use super::fallback::History;
use super::go_on::SessionLost;
use super::held::Held;
use super::held_up::watched;
use super::opening::Opened;
use super::{Actor, Conn, Done, HostTurn, Instructions, NoticeStyle, Reacted, Seg, SegKind};
use crate::agent::fallback::carry::Cut;
use crate::analytics::{self, AlertSkip, HeldUpBy, StepsClosed, TurboTurn, TurnEnd, TurnOutcome, TurnSource};
use crate::chat::context::{self, Missing, Snapshot};
use crate::chat::team::{Hold, conclusion};
use crate::chat::work::{self, Failure, Outcome, Source};
use crate::chat::{memory, rounds};
use crate::hub::BotStatus;
use crate::prompt::{Element, NoteKind, PatchKind, Tag, note};
use crate::remote::push::{self, AlertKind, AlertSource, Words};
use crate::store::{BotConfig, Entry, EntryKind, Lane, now_ms};
use anyhow::{Result, anyhow};
use codync_agent::acp::{self, StopReason};
use serde_json::{Value, json};
use std::time::{Duration, Instant, SystemTime};
use tokio::sync::mpsc;

/// Leads a `<bot_profile>` sent again after a compaction, so the agent drops an older copy it may still hold.
// interface-text-ok: the agent reads it
const PROFILE_AGAIN: &str = "Your context was summarized. This is your profile and memory again; it replaces any earlier bot profile in this conversation.";

impl Actor {
    /// Replaying a failed attempt must not revise an already delivered message:
    /// the parked session uses its revision to detect edits.
    pub(super) fn mark_inputs_sent(&self, entry_ids: &[String]) {
        for id in entry_ids {
            // Bot-message notices belong to `chat::team`; writing them here would race its final status.
            if let Some(mut e) = self.hub.store.entry(id).filter(|e| e.kind == EntryKind::User.as_str()) {
                if e.data["status"] != "sent" {
                    e.data["status"] = json!(crate::chat::team::RequestStatus::Sent);
                    self.hub.set_entry(id, &e.data);
                }
                self.answer_heard(&e);
            }
        }
    }

    /// This session's frozen instructions (reads memory files when re-rendering).
    pub(super) async fn snapshot(&self, session: &str) -> Result<Snapshot> {
        let (hub, cfg, session) = (self.hub.clone(), self.cfg.clone(), session.to_owned());
        tokio::task::spawn_blocking(move || context::resolve(&hub.store, &cfg, &session)).await?
    }

    /// The prompt for `text` in session `sid`: what the agent should hear first (its profile, a handoff, a memory
    /// change) and after (a profile update, how to share files).
    async fn compose(&mut self, sid: &str, text: &str) -> Result<String> {
        // An agent on its own (`BotConfig::plain`) hears the user's words alone, after what a new session carries in
        // (a recap after a switch of model or agent).
        if self.cfg.plain {
            self.session_fresh = false;
            return Ok(match self.relay.carried.take() {
                Some(carried) => format!("{carried}\n\n{text}"),
                None => text.to_owned(),
            });
        }
        let instructions = self.conn.as_ref().map_or(Instructions::FirstMessage, Conn::instructions);
        let mut snapshot = self.snapshot(sid).await?;
        // A thread's instructions are its own (`context::render`): most reminders are for a bot's own sessions.
        let own_chat = self.in_own_chat() && self.active_workflow.is_none() && !self.cfg.is_thread();
        let known = codync_agent::backends::harness(&self.cfg.backend).is_some();
        let (missing, reminders) = reminders(&snapshot.system, &snapshot.told, own_chat, known);
        let mut prompt = text.to_owned();
        // The user's handoff first, then what the fallback chain carries in.
        for first in [self.relay.carried.take(), self.handoff.take()].into_iter().flatten() {
            prompt = format!("{first}\n\n{prompt}");
        }
        // A compaction may have dropped what the session's first message carried: a fork's note, a profile.
        let compacted = self.compacted_away.remove(sid);
        let note_due = self.fork_note_due(sid);
        let fork_note = if snapshot.unprompted || note_due.is_some() { self.fork_note(sid) } else { None };
        self.turn_told.extend(note_due.map(|due| (due, String::new())));
        // A fork's copied history holds its source's profile, and the memory notices that session heard
        // (`context::fork`): only where it now is is news, unless its source had yet to send them (`uncopied`).
        let forked = snapshot.unprompted && !snapshot.uncopied && fork_note.is_some();
        if let Some(note) = fork_note {
            prompt = format!("{note}\n\n{prompt}");
        }
        let resend = instructions == Instructions::FirstMessage && compacted;
        if (snapshot.unprompted && !forked) || resend {
            // The instructions reaching the agent now hold memory as it was when they were rendered.
            memory::opened(&self.hub.store, self.cfg.owner(), sid, &snapshot.memory)?;
        }
        // A thread on a handed-out task holds neither memory nor who the bot is in its instructions, so no change to
        // them is news.
        let as_bot = context::as_bot(&self.cfg, &self.task_source);
        if as_bot && let Some(due) = memory::change_notice(&self.hub.store, &self.cfg.as_owner(), sid) {
            if let Some(text) = due.text {
                prompt = format!("{text}\n\n{prompt}");
            }
            self.turn_patches.extend(due.patches);
            if let Some(notice) = due.notice {
                analytics::memory_notice(&self.hub, notice);
            }
            self.turn_memory_revision = due.revision;
        }
        // What it may do on the other computers, and the connectors it has, changed since it was told: said first,
        // never by rewriting its instructions or its tools.
        let computers = crate::remote_work::notice::due(&self.hub, &self.cfg, sid);
        let connectors = crate::market::told::due(&self.hub.store, &self.cfg.id, sid, &self.connectors_enabled());
        let remote_rules = crate::remote_work::folder::instructions_due(&self.hub, &self.cfg, sid).await;
        let dues =
            [(Some(PatchKind::Computers), computers), (Some(PatchKind::Connectors), connectors), (None, remote_rules)];
        for (kind, due) in dues {
            let Some(due) = due else { continue };
            prompt = format!("{}\n\n{prompt}", due.text);
            self.turn_told.push((due.key, due.told));
            self.turn_patches.extend(kind);
        }
        // A prompt that failed may never have reached the agent: the instructions stay owed until one succeeds.
        self.session_fresh = false;
        if snapshot.unprompted {
            self.first_prompt = Some(snapshot.clone());
        }
        if snapshot.unprompted && !forked && instructions == Instructions::FirstMessage {
            // A rebased session (`context::rebase`) has had a profile before: this one replaces it.
            let again = resend || self.conversation(sid).last_turn != 0;
            let profile = Element::new(Tag::BotProfile);
            let profile = if again { profile.ours(PROFILE_AGAIN) } else { profile }.rendered(&snapshot.system);
            prompt = format!("{profile}\n\n{prompt}");
        } else if resend {
            context::mark_announced(&self.hub.store, self.cfg.owner(), &snapshot, snapshot.system_identity.clone())?;
            snapshot.announced = snapshot.system_identity.clone();
            let profile = Element::new(Tag::BotProfile).ours(PROFILE_AGAIN).rendered(&snapshot.system);
            prompt = format!("{profile}\n\n{prompt}");
        }
        self.turn_reminders = missing.len();
        if !missing.is_empty() {
            self.told = Some((snapshot.clone(), missing));
            self.turn_patches.push(PatchKind::Instructions);
        }
        if as_bot && let Some((update, identity)) = context::profile_update(&self.hub.store, &snapshot, &self.cfg) {
            if let Some(update) = update {
                prompt = format!("{prompt}\n\n{update}");
                self.turn_patches.push(PatchKind::Profile);
            }
            self.announce = Some((snapshot, identity));
        }
        for reminder in reminders {
            prompt = format!("{prompt}\n\n{reminder}");
        }
        // What came of its talks and work since, whatever the turn is for.
        if self.in_own_chat() && self.active_workflow.is_none() {
            if self.relay.retrying_turn() {
                // Another agent takes the turn on: it hears what the first one had.
                conclusion::read_over(&self.hub, &self.cfg.id, false);
            }
            if let Some(taken) = conclusion::take(&self.hub, &self.cfg.id) {
                prompt = format!("{prompt}\n\n{}", taken.prompt);
                self.records = taken.ids;
            }
        }
        // Its box and its open talks, so it can say what goes on and place more work without asking. Where `EACH_TURN`
        // goes: a custom command gets the message as written.
        if self.in_own_chat()
            && self.active_workflow.is_none()
            && known
            && let Some(lines) = work::going_on(&self.hub, &self.cfg, "Your", None)
        {
            // Task titles are the bot's words, a topic is a talk's: the list goes in as outside words.
            prompt = format!("{prompt}\n\n{}", NoteKind::EventBox.element().data(&lines));
        }
        Ok(prompt)
    }

    /// The turn beginning works on the bot's task (`work::source_of`): a thread's turn under its ceiling and, for a
    /// routine run, by its time limit from now.
    pub(super) fn begin_task_source(&mut self) {
        self.task_source = work::source_of(&self.hub.store, &self.cfg);
        if self.hold_turn() {
            analytics::app_thread_held_to_ask(&self.hub, &self.cfg.backend);
        }
        if self.cfg.is_thread() {
            // A run worked as a thread: its session's setup ends by the routine's time limit too, where the box's
            // timer (`work::sources::watch`) only reaches a turn that began. Any other task has none.
            self.routine_deadline = match &self.task_source {
                Source::Routine { run, .. } => Some(Instant::now() + self.hub.routines.timeout(run)),
                _ => None,
            };
        }
    }

    /// Holds the turn to all that holds it: what it was queued with (`turn_carried`), the room lines its prompt shows
    /// (`active_group`), what its conversation reads from the rules now (`side_hold`) and, for an app's thread, its own
    /// ceiling (`work::ceiling_of`) with the agent and folder it has now. The one place these meet: whatever brings a
    /// turn words says so in one of them, and `start_turn` holds the turn once more when its prompt is settled, before
    /// its session takes a mode. Whether a thread was held to Ask for want of the sandbox.
    pub(super) fn hold_turn(&self) -> bool {
        let read = self.active_group.as_ref().map(|turn| turn.asked.hold);
        let brought = [self.turn_carried, read, self.side_hold()];
        let hold = brought.into_iter().flatten().fold(Hold::FREE, Hold::joined);
        let (hold, held_to_ask) = if self.cfg.is_thread() && !self.cfg.is_group_chat() {
            let (own, held_to_ask) = work::ceiling_of(&self.hub, &self.cfg);
            (work::level::for_thread(own, hold), held_to_ask)
        } else {
            (hold, false)
        };
        self.hub.ceilings.hold(&self.cfg.id, hold);
        held_to_ask
    }

    /// The turn's session is live and its prompt settled. A session that had to start new reads its room again
    /// (`room_prompt_for_new_session`), which may hold the turn further than it was: then an agent process started
    /// freer is replaced before it hears anything. The rebuilt prompt, if it was.
    async fn settle_session(&mut self) -> Result<Option<String>> {
        let slot = self.slot();
        let mut rebuilt = None;
        loop {
            let opened = self.ensure_session(slot.as_deref()).await;
            if let Some(conn) = self.conn.as_mut() {
                conn.opening = false;
            }
            opened?;
            if self.leave_fixed_mode() {
                continue;
            }
            rebuilt = self.room_prompt_for_new_session().or(rebuilt);
            let before = self.hub.ceilings.held(&self.cfg.id);
            self.hold_turn();
            if self.hub.ceilings.held(&self.cfg.id) == before {
                return Ok(rebuilt);
            }
            self.enforce_turn_turbo_boundary().await;
            if self.conn.is_some() {
                return Ok(rebuilt);
            }
        }
    }

    /// Opens the turn's session, puts it in the bot's mode and Fast mode, and says what changed with it. The prompt
    /// rebuilt for it, if it was (`settle_session`).
    pub(super) async fn ready_session(&mut self, entry_ids: &[String], hidden: bool) -> Result<Option<String>> {
        let rebuilt = self.settle_session().await?;
        self.prompted(!entry_ids.is_empty() || self.active_group.is_some());
        if !hidden {
            self.tell_moved();
        }
        self.note_detached().await;
        let session = self.turn_session.clone();
        self.hub.set_runtime(&self.id(), |r| r.session.clone_from(&session));
        if let Some(sid) = session {
            self.sync_mode(&sid).await?;
            self.mark_held(entry_ids);
            self.turn_turbo = self.conn.as_ref().is_some_and(|c| c.turbo);
            self.sync_fast_mode(&sid).await;
        }
        Ok(rebuilt)
    }

    /// Computes the hold required by `entry_ids` on this thread (`Hold::FREE` for non-threads or group chats).
    pub(super) fn entries_hold(&self, entry_ids: &[String]) -> Hold {
        if !self.cfg.is_thread() || self.cfg.is_group_chat() {
            return Hold::FREE;
        }
        let by = work::external::of_thread(&self.hub.store, &self.cfg);
        let entries: Vec<Entry> = entry_ids.iter().filter_map(|id| self.hub.store.entry(id)).collect();
        work::level::hold(&self.hub.store, by.as_ref(), entries.iter().map(|e| &e.data))
    }

    /// Whether a message of this computer's own bots or threads is among `entry_ids`, on this thread.
    fn takes_own(&self, entry_ids: &[String]) -> bool {
        let by = work::external::of_thread(&self.hub.store, &self.cfg);
        let own = |entry: Entry| work::level::from_own(by.as_ref(), &entry.data);
        entry_ids.iter().filter_map(|id| self.hub.store.entry(id)).any(own)
    }

    /// A bot's own chat is never held (only its side sessions and threads are): a turn of it that starts held anyway is
    /// a bug, counted (`main_chat_held`) so it stays zero.
    pub(super) fn check_main_chat_unheld(&self) {
        if self.cfg.is_thread() || !self.hub.ceilings.holds(&self.cfg.id) {
            return;
        }
        let level = crate::access::Level::of(self.hub.ceilings.access(&self.cfg.id));
        tracing::warn!(bot = %self.cfg.id, level = level.word(), "a bot's own chat started a turn held");
        let properties = json!({"level": level.word(), "source": self.source().word()});
        analytics::capture(
            &self.hub,
            analytics::Event::MainChatHeld,
            properties.as_object().cloned().unwrap_or_default(),
        );
    }

    /// Starts a turn in `lane` for the given user entries (none for a hidden turn).
    pub(super) async fn start_turn(
        &mut self,
        lane: Lane,
        entry_ids: &[String],
        text: &str,
        hidden: bool,
        done_tx: &mpsc::UnboundedSender<Done>,
    ) -> Result<()> {
        // Drop any idle actor row before async session/mode setup begins, so a crash mid-setup stops the agent instead
        // of adopting a stale idle row.
        self.forget_row();
        // This turn's alone, however far it comes: the next one's message isn't sent bare.
        let raw = std::mem::take(&mut self.raw_prompt);
        if !entry_ids.is_empty() && self.cfg.is_thread() && !self.cfg.is_group_chat() {
            self.turn_carried = Some(self.entries_hold(entry_ids));
            self.own_row = self.takes_own(entry_ids);
        }
        self.begin_task_source();
        // What holds the turn is known now: a privileged process goes before any of its setup or prompt.
        self.enforce_turn_turbo_boundary().await;
        self.check_main_chat_unheld();
        let goes_on = self.goes_on.take();
        let turn = goes_on
            .map(|(turn, _)| turn)
            .or_else(|| Some(self.hub.store.entry(entry_ids.last()?)?.turn))
            .unwrap_or_else(|| {
                // A resumed turn (hidden) carries on in the one that was cut off.
                self.hub.store.max_turn(&lane.chat) + i64::from(!hidden && self.source() != TurnSource::User)
            });
        self.mark_inputs_sent(entry_ids);
        self.lane = lane.clone();
        self.turn = Some(turn);
        // Only the user's own words feed memory: not another bot's, a room's or a routine's.
        let from_user = !hidden && self.source() == TurnSource::User;
        // A group chat's dreaming is its bot's: the user's words in the room reach it (`Cmd::Dream`).
        self.turn_text = if from_user { Some(text.to_owned()) } else { self.room_words() };
        self.turn_entries = if from_user { entry_ids.to_vec() } else { Vec::new() };
        self.turn_all_entries = entry_ids.to_vec();
        // A room turn answers the user's message in the room; another turn, the messages it was given.
        let answered = self.active_group.as_ref().map_or(self.turn_entries.as_slice(), |g| g.answers.as_slice());
        let opens = self.prompt_call.take().filter(|call| crate::chat::calls::is_live(&self.hub.store, call));
        self.turn_call = crate::chat::calls::of_turn(&self.hub.store, answered).or(opens);
        self.reset_turn_state();
        let hops = self.active_group.as_ref().map_or(self.turn_hops, |turn| turn.asked.hops);
        self.hub.team.start_turn(&self.cfg.id, hops);
        work::thread_turn_starts(&self.hub, &self.cfg, entry_ids);
        if hidden {
            self.hidden_turn();
        } else {
            self.relay_turn(&lane, entry_ids, text).await;
        }
        // A turn on its records is marked only once its agent has them: a restart before that wakes the chat for them
        // again, and resuming as well would tell them twice.
        self.set_inflight(self.resumes() && !matches!(self.host_turn, Some(HostTurn::Records { .. })));
        // A message the host wrote in the user's place (`from: host`) isn't the user asking.
        let typed = |id: &&String| self.hub.store.entry(id).is_some_and(|e| e.data["from"] != "host");
        let message = if from_user { entry_ids.iter().rev().find(typed).cloned() } else { None };
        self.hub.set_runtime(&self.id(), |r| {
            r.status = BotStatus::Working;
            r.activity = match (self.compacting.is_some(), hidden) {
                (true, _) => super::compaction::SUMMARIZING,
                (false, true) => "Picking up where it left off…",
                (false, false) => "Starting…",
            }
            .into();
            r.started_at = Some(now_ms());
            r.lane = Some(lane.clone());
            r.message = message;
            r.mode_waits = None;
        });

        self.leave_gone_folder().await;
        // A new thread that works beside another in one repository does so in a worktree of its own.
        let text = &self.enter_worktree(text).await;
        // Memory files changed since (in an editor, say) reach the opening or the next notice.
        let (hub, cfg) = (self.hub.clone(), self.cfg.as_owner());
        let _ = tokio::task::spawn_blocking(move || memory::files::scan(&hub, &cfg)).await;
        let rebuilt = match self.open_session(entry_ids, hidden).await? {
            Opened::Up(rebuilt) => rebuilt,
            Opened::Cut => return Ok(()),
        };
        let text = rebuilt.as_deref().unwrap_or(text);
        let (written, users) = self.written_to_thread(entry_ids);
        // The user had the agent started again: its new session gets the turn's messages (`go_on`), if it has any.
        if self.session_fresh && matches!(goes_on, Some((_, Cut::Failed(_)))) && self.kept_turn().is_some() {
            return Err(SessionLost.into());
        }
        if hidden && self.session_fresh {
            // A new session must never silently repeat an interrupted turn, and has nothing to compact.
            if let Some((_, cut)) = goes_on {
                self.tell_lost(cut);
            }
            self.rebase_dropped();
            self.complete_group(Err(anyhow!(crate::store::INTERRUPTED)), false);
            self.turn_over(Outcome::Failed(Failure::Restart, work::CUT_OFF.into()));
            self.turn = None;
            self.end_host_turn(false);
            self.set_inflight(false);
            self.hub.end_turn(&self.cfg.id);
            self.hub.set_runtime(&self.id(), |r| {
                r.status = BotStatus::Idle;
                r.activity = String::new();
                r.started_at = None;
                r.lane = None;
                r.message = None;
                r.session = None;
                r.mode_waits = None;
            });
            return Ok(());
        }
        // Session-start chatter (banners, command lists) isn't part of the reply.
        // Some adapters (pi-acp) send it on a timer right after session/new.
        if self.session_fresh {
            tokio::time::sleep(Duration::from_millis(400)).await;
        }
        while let Some(inc) = self.conn.as_mut().and_then(|c| c.rx.try_recv().ok()) {
            self.hear_before_prompt(inc).await;
        }
        let sid = self.turn_session.clone().ok_or_else(|| anyhow!("no session"))?;
        // The user's own `/command` for the agent goes as typed, so the agent runs it; what Codync would add waits
        // for the next message.
        let agent_command = from_user && self.active_group.is_none() && self.is_agent_command(text);
        let history = if agent_command {
            // The profile stays owed: the first message the agent hears that isn't a command carries it.
            self.session_fresh = false;
            analytics::agent_command_sent(&self.hub, &self.cfg.backend);
            History::Untold
        } else if !hidden {
            // So does a recap: a command goes without it, and it waits in `relay.recap` for the next message.
            self.carry_in()
        } else {
            History::Untold
        };
        let picked_up = self.hear_thread(entry_ids, (&written, &users), history);
        let fresh_thread =
            written.is_empty() && self.session_fresh && self.cfg.is_thread() && history == History::Untold;
        // New words reopened its task (`update_task`), in a session that isn't the one that did it.
        let told = self.told_to_thread(entry_ids);
        let resumed = (fresh_thread && told > 0)
            .then(|| work::picked_up(&self.hub.store, &self.cfg, work::Writer::Chat { told }, entry_ids))
            .flatten();
        // A task that goes on from another in this thread, in a session that isn't the one that did that work.
        let went_on = fresh_thread.then(|| work::went_on(&self.hub.store, &self.cfg)).flatten();
        // What was written to a thread says by whom, after the work itself where the session doesn't hold it.
        let text = &if agent_command || self.cfg.plain {
            text.to_owned()
        } else if !written.is_empty() {
            work::in_thread(text, work::WrittenBy::of(!users.is_empty()), picked_up)
        } else if let Some(work) = resumed.or(went_on) {
            format!("{work}\n\n{text}")
        } else {
            text.to_owned()
        };
        let prompt = if raw || agent_command { text.to_owned() } else { self.compose(&sid, text).await? };
        let prompt = if let Some(step) = &self.active_workflow
            && !self.conn.as_ref().is_some_and(|c| c.adapter() == acp::Adapter::Claude)
            && let Some(profile) = crate::workflows::worker::profile(&self.hub.store, step, &self.cfg.id)?
        {
            format!("{}\n\n{prompt}", profile.portable()?)
        } else {
            prompt
        };
        self.turn_context_bytes = prompt.len().saturating_sub(text.len());
        let doing = if self.compacting.is_some() { super::compaction::SUMMARIZING } else { "Thinking…" };
        self.hub.set_runtime(&self.id(), |r| r.activity = doing.into());
        let acp = self.conn.as_ref().ok_or_else(super::StartFailure::not_running)?.acp.clone();
        let prompt = json!([{"type": "text", "text": prompt}]);
        // The bot's own folder is saved as it is, so what this turn changes there is a version of its own.
        let saved = self.versions.before(&self.hub, &self.cfg, text);
        if let Some(version) = watched(&self.hub, &self.cfg.id, HeldUpBy::FolderVersion, saved).await {
            self.note_version(&version);
        }
        // From here what changes in its memory folders is the bot's, however it changed them: a thread's too, as
        // its own turn's, in its own session. A thread only adds to memory, also in a turn the user's message to its
        // thread started: what the user wants forgotten, the bot does in the chat.
        let asked = self.hub.runtime(&self.cfg.id).message.filter(|_| !self.cfg.is_thread());
        memory::turns::begin_turn(&self.cfg, &sid, asked);
        // Until this prompt's id is in the actor row, a crash stops the agent and resumes the turn the old way.
        self.prompt_id = None;
        self.keep_row().await;
        // Written before this returns, so a Stop right after is sent after the prompt.
        let sent = SystemTime::now();
        self.network.turn_began();
        let schema = if self.conn.as_ref().is_some_and(|c| c.adapter() == acp::Adapter::Codex)
            && let Some(step) = &self.active_workflow
        {
            crate::workflows::output_schema(&self.hub, step)?
        } else {
            None
        };
        self.prompt_goes_out();
        let answer = acp.session(&sid).prompt_with_schema(prompt, schema).await?;
        if let Some(step) = &self.active_workflow {
            let name = crate::agent::fallback::called(&self.hub.store, &self.base, &self.cfg);
            crate::workflows::record_executor(&self.hub, step, &name);
        }
        work::round_started(&self.hub, &self.cfg);
        self.prompt_id = Some(answer.id());
        if !self.records.is_empty() {
            let running = self.resumes().then(|| self.inflight_row(true));
            conclusion::reading(&self.hub, &self.cfg.id, &std::mem::take(&mut self.records), running.as_slice());
        }
        self.prompt_sent = Some(sent);
        self.silence.starts_over();
        self.page_turn_began();
        self.keep_row().await;
        if std::mem::take(&mut self.relay.handing_off) {
            self.handed_off(true);
        }
        if !self.turn_memory_revision.is_empty()
            && let Err(error) =
                memory::mark_announced(&self.hub.store, self.cfg.owner(), &sid, &self.turn_memory_revision)
        {
            tracing::warn!(error = format!("{error:#}"), "could not acknowledge memory update notice");
        }
        for (key, told) in std::mem::take(&mut self.turn_told) {
            crate::remote_work::notice::mark_told(&self.hub.store, &key, &told);
        }
        // Each warm patch went out with the prompt.
        for &kind in &self.turn_patches {
            analytics::warm_patch(&self.hub, &self.cfg.backend, kind);
        }
        let done_tx = done_tx.clone();
        tokio::spawn(async move {
            let _ = done_tx.send(answer.response().await.and_then(acp::codebuddy::prompt_result));
        });
        Ok(())
    }

    /// What was written to this thread among `entry_ids`, when it is a thread: the user's or an outside app's (not
    /// what the host wrote there, a task as the thread is told it), then the user's own of those (`work::users_words`),
    /// which alone its task's report quotes.
    fn written_to_thread(&self, entry_ids: &[String]) -> (Vec<String>, Vec<String>) {
        if !self.cfg.is_thread() {
            return (Vec::new(), Vec::new());
        }
        let entries: Vec<Entry> = entry_ids.iter().filter_map(|id| self.hub.store.entry(id)).collect();
        let written = entries.iter().filter(|e| e.data["from"] != "host").map(|e| work::written(&e.data)).collect();
        let users = entries.iter().filter(|e| work::users_words(&e.data)).map(|e| work::written(&e.data)).collect();
        (written, users)
    }

    /// How many of its task's kept words `entry_ids` are, of what the bot's chat passed on (`update_task`, not a
    /// question).
    fn told_to_thread(&self, entry_ids: &[String]) -> usize {
        let entries: Vec<_> = entry_ids.iter().filter_map(|id| self.hub.store.entry(id)).collect();
        work::kept(entries.iter().map(|e| &e.data))
    }

    /// A thread's turn for what the user wrote to its thread (`written`, in the messages `now`) begins: its task keeps
    /// their words for its report (once per turn, not again on a fallback retry). What goes before the message: the work itself, when the
    /// session that did it couldn't be picked up and this one is new — unless `carry_in` already carried the thread's
    /// history (`history`) or a rewind recap is owed.
    fn hear_thread(
        &mut self,
        now: &[String],
        (written, users): (&[String], &[String]),
        history: History,
    ) -> Option<String> {
        if written.is_empty() {
            return None;
        }
        let fresh = self.session_fresh && !self.rewind_owed() && history == History::Untold;
        let writer = work::Writer::Direct { by: work::WrittenBy::of(!users.is_empty()), written };
        let picked_up = fresh.then(|| work::picked_up(&self.hub.store, &self.cfg, writer, now)).flatten();
        if !self.relay.retrying_turn() && !users.is_empty() {
            work::heard(&self.hub, &self.cfg, users);
        }
        picked_up
    }

    /// A thread whose folder went (a worktree it removed, as the project's rules asked), or is going, works where its row says now
    /// (`work::thread::back_to_folder`): its agent starts again there, resuming its session where the agent can
    /// (`work::went_on` tells a new one what came before).
    async fn leave_gone_folder(&mut self) {
        if !self.cfg.is_thread() {
            return;
        }
        let there = tokio::fs::metadata(&self.cfg.cwd).await.is_ok_and(|meta| meta.is_dir());
        if there && !work::leaves_worktree(&self.hub, &self.cfg) {
            return;
        }
        let row = match self.hub.store.bot(&self.cfg.id) {
            Ok(row) => row,
            Err(error) => {
                tracing::warn!(thread = %self.cfg.id, error = format!("{error:#}"), "couldn't read a thread's folder");
                return;
            }
        };
        let cwd = row.map(|row| row.config.cwd).filter(|cwd| *cwd != self.cfg.cwd);
        let cwd = match cwd {
            Some(cwd) => Some(cwd),
            None if work::is_worktree(&self.cfg.cwd) => work::back_to_task_folder(&self.hub, &self.cfg),
            None => None,
        };
        let Some(cwd) = cwd else { return };
        self.work_in(&cwd);
        self.kill_agent().await;
    }

    /// This actor's agent works in `cwd` from its next start.
    fn work_in(&mut self, cwd: &str) {
        cwd.clone_into(&mut self.base.cwd);
        cwd.clone_into(&mut self.cfg.cwd);
    }

    /// A thread's first turn: when its task gets a git worktree (`work::worktree`), the thread works there from here,
    /// and `text` says so. Otherwise `text` as it is.
    async fn enter_worktree(&mut self, text: &str) -> String {
        if !self.cfg.is_thread() {
            return text.to_owned();
        }
        // Its folder is on another computer: any worktree is made there, and it stays in its folder here.
        if let Some(brief) = crate::remote_work::folder::enter(&self.hub, &self.cfg).await {
            return format!("{text}\n\n{brief}");
        }
        let Some(worktree) = work::enter_worktree(&self.hub, &self.cfg).await else { return text.to_owned() };
        self.work_in(&worktree.cwd);
        // Its row too: a host restart resumes it there, and its dev servers and artifacts start from it. Only its
        // folder: its bot's fallbacks may have reached the row meanwhile (`work::bot_changed`).
        let saved = {
            let _g = crate::LockExt::locked(&self.hub.emit_lock);
            self.hub.store.bot(&self.cfg.id).and_then(|row| {
                let row = row.map_or_else(|| self.base.clone(), |row| row.config);
                self.hub.store.save_bot(&BotConfig { cwd: worktree.cwd.clone(), ..row })
            })
        };
        if let Err(error) = saved {
            tracing::warn!(thread = %self.cfg.id, error = format!("{error:#}"), "couldn't save a thread's worktree folder");
        }
        let brief = worktree.brief();
        if text.contains(&brief) {
            return text.to_owned();
        }
        let text = format!("{text}\n\n{brief}");
        self.relay_text(&text);
        text
    }

    /// Clears what the last turn left for the one beginning: everything its end reads that no prompt sets.
    pub(super) fn reset_turn_state(&mut self) {
        self.start_cut = false;
        self.prompt_id = None;
        self.prompt_sent = None;
        self.turn_turbo = false;
        self.turn_memory_revision.clear();
        self.turn_told.clear();
        self.turn_patches.clear();
        self.told = None;
        self.turn_reminders = 0;
        self.turn_context_bytes = 0;
        self.announce = None;
        self.first_prompt = None;
        self.stop_requested = false;
        self.stopped_for_message = false;
        self.cancel_deadline = None;
        self.heard = Instant::now();
        self.silence = super::silence::Silence::new();
        self.exit_tail = None;
        self.agent_error = None;
        self.joined_failure = None;
        self.passed_message = 0;
        self.seg = Seg::None;
        self.tools.clear();
        self.scripts.clear();
        self.allowed.clear();
        self.first_call = None;
        self.subagents.clear();
        self.plan_entry = None;
        self.last_text = None;
        self.turn_notes.clear();
        self.sent.clear();
        self.reacted = Reacted::No;
        self.joined = false;
        self.unheard.clear();
        self.files.summary = None;
        self.files.cancel();
        self.agent_text.clear();
        self.pending_limit_notice = None;
        self.last_chunk_unrecognized_limit = false;
        self.refusal_mentions_limit = false;
        self.end_turn_mentions_limit = false;
        self.not_compacted = None;
    }

    /// The running turn ended with `done`; `left`: what a thread's turn left running in the background
    /// ([`Self::left_running`]). Whether the thread's task goes on in this session: with that, or asked for its report
    /// ([`Held::Background`]).
    pub(super) fn finish_turn(&mut self, done: &Done, left: Option<&Left>) -> bool {
        if self.turn.is_none() {
            return false;
        }
        // Read before the turn's end clears it: the cards it raised are the ones made since.
        let started_at = self.hub.runtime(&self.id()).started_at;
        // A compaction is no use of the session: the agent still stops on the clock of the last turn before it.
        let compaction = self.compacting.is_some();
        let unasked = self.compacts_unasked();
        self.after_turn(done);
        self.forget_tried();
        self.versions.after(&self.hub);
        // The bot's own edits to its memory files, checked and shown in the chat it made them from.
        memory::turns::scan_after_turn(self.hub.clone(), &self.cfg);
        if !compaction
            && let (Some(conn), Some(sid)) = (self.conn.as_mut(), &self.turn_session)
            && let Some(used) = conn.loaded.get_mut(sid)
        {
            *used = Instant::now();
        }
        let cancelled = matches!(&done, Ok(v) if StopReason::of(v) == StopReason::Cancelled);
        if cancelled && !self.stop_requested {
            self.requeue_unheard();
        }
        let stopped = self.stop_requested || cancelled;
        // A compaction that didn't go through, as far as the host knows, may still run.
        let unsettled = stopped || matches!(self.rebase_ended, Some((_, false)));
        if let Some(conn) = self.conn.as_mut()
            && (unsettled || done.is_ok())
        {
            conn.stopped_last = unsettled;
        }
        self.close_attempt(stopped || done.is_err());
        let mut final_text = None;
        let grouped = self.active_group.is_some() || self.active_workflow.is_some();
        let sent = std::mem::take(&mut self.sent);
        let reacted = std::mem::take(&mut self.reacted);

        if !sent.is_empty() {
            if self.side_hold().is_some() {
                let (answer, _) = conclusion::messages(&sent);
                final_text = Some(answer);
            } else {
                final_text = Some(sent.join("\n\n"));
            }
        }
        // The bot talked through send_message, or a reaction (or one it held back) was its whole reply: what it wrote
        // stays in the trace. With a message that joined the turn, either may have answered only what came before it.
        if matches!(reacted, Reacted::With(_))
            && let Some(turn) = self.active_group.as_mut()
        {
            turn.page.reacts();
        }
        if !self.joined && (!sent.is_empty() || !matches!(reacted, Reacted::No)) {
            self.last_text = None;
        }
        if let Some(id) = self.last_text.take().filter(|_| !stopped)
            && let Some(mut e) = self.hub.store.entry(&id)
        {
            let text = e.data["text"].as_str().map(str::to_owned);
            // A pass stays in the trace: neither a room nor the user sees it. A routine's pass may follow a line of
            // text and the run still says nothing; any other reply that says something loses only the token.
            let pass: fn(&str) -> bool =
                if self.in_routine() { crate::chat::group::ends_in_pass } else { crate::chat::group::only_passes };
            if text.as_ref().is_some_and(|text| !text.trim().is_empty() && pass(text))
                && let Some(turn) = self.active_group.as_mut()
            {
                turn.page.passes();
            }
            if let Some(text) = text.filter(|text| !pass(text)) {
                let said = crate::chat::group::without_parting_pass(&text);
                if said.is_some() {
                    analytics::parting_pass_cut(&self.hub, &self.cfg.backend);
                }
                let text = said.unwrap_or(text);
                e.data["text"] = text.as_str().into();
                e.data["final"] = true.into();
                self.hub.set_entry(&id, &e.data);
                final_text = Some(text);
            }
        }
        if final_text.is_none() {
            final_text = self.files.summary.take();
        }
        let stop_reason = match &done {
            Ok(v) => StopReason::of(v).as_str().to_owned(),
            Err(_) => "error".into(),
        };
        match (&done, stop_reason.as_str()) {
            (Err(e), _) if !self.stop_requested => {
                let asked = self.note_routine_setup(e);
                let tail = self.exit_tail.take().filter(|t| !t.is_empty());
                if !self.invite_folder_trust(e) && (asked || !self.invite_sign_in(e)) {
                    let detail = tail.map(|t| format!("\n\n{}", acp::truncate(&t, 1200))).unwrap_or_default();
                    self.failure_notice(e, &(format!("The agent failed: {e}") + &detail), "error");
                }
            }
            // Stopped by Send now: the message going out next is what the user sees, not a line drawn under it (a
            // Stop or Remove since took it back).
            _ if self.stop_requested && self.stopped_for_message && self.message_waits() => {}
            // A stopped turn says so even when its agent still ended it normally: its reply is withheld above.
            (_, "cancelled") | (Err(_), _) => self.say_stopped(),
            (Ok(_), _) if self.stop_requested => self.say_stopped(),
            (_, reason) if cut_short(reason).is_some() => {
                self.stop_notice(cut_short(reason).unwrap_or_default(), reason);
            }
            (Ok(_), "end_turn") if !stopped => {
                crate::market::agent_sign_in::answered(&self.hub, &self.cfg);
                if final_text.is_none() {
                    self.tell_not_compacted();
                }
            }
            _ => {}
        }
        let failure = done.as_ref().err().filter(|_| !self.stop_requested);
        let failed = failure.is_some();
        self.report_turn(stopped, failure, &stop_reason);
        if done.is_ok() && stop_reason == "end_turn" {
            self.agent_answered();
        }
        if self.active_workflow.is_some() {
            let timed_out = self.routine_timed_out;
            let stopped_step = !timed_out && (stopped || self.stop_requested);
            let failed_step = timed_out || (!stopped_step && (failed || stop_reason != "end_turn"));
            let output = if stopped_step || failed_step || done.as_ref().is_ok_and(|v| v["_meta"]["schemaMiss"] == true)
            {
                None
            } else {
                done.as_ref()
                    .ok()
                    .and_then(|v| v["_meta"].get("structuredOutput"))
                    .map(Value::to_string)
                    .or_else(|| final_text.clone())
            };
            let error = if timed_out {
                Some("This step took too long".into())
            } else {
                failed_step.then(|| match &done {
                    Err(e) => format!("The agent failed: {e}"),
                    Ok(_) => cut_short(&stop_reason).unwrap_or("The agent didn't finish.").into(),
                })
            };
            self.settle_step(
                output.as_deref(),
                error.as_deref(),
                stopped_step,
                done.as_ref().ok().and_then(|a| a.get("usage")),
            );
        }
        if stopped || failed || stop_reason != "end_turn" {
            self.complete_group(Err(anyhow!("turn did not complete ({stop_reason})")), false);
        } else {
            self.complete_group(Ok(final_text.clone()), left.is_some());
        }
        let goes_on = self.end_task(|| {
            if stopped {
                Outcome::Stopped
            } else if let Some(error) = done.as_ref().err() {
                Outcome::Failed(Failure::Agent, format!("its agent failed: {error}"))
            } else if stop_reason != "end_turn" {
                Outcome::Failed(Failure::EndedEarly, format!("it ended early ({stop_reason})"))
            } else if left.is_some() {
                Outcome::Waiting { text: final_text.clone() }
            } else {
                Outcome::Done(final_text.clone())
            }
        });
        // Its task goes on with what it left running: nothing is done yet.
        let waits = goes_on == Some(Held::Background);
        if waits && let Some(Left::Detached(running)) = left {
            self.note_left_detached(running.clone());
        }
        self.keep_background_hold();
        self.turn = None;
        self.turn_carried = None;
        // One the user stopped had them too. One its agent didn't finish answered nobody: the next one reads them.
        let host_turn = self.end_host_turn(self.stop_requested || done.is_ok() && stop_reason == "end_turn");
        self.set_inflight(false);
        // Move the actor row off the finished turn before the bot reads as idle, so a crash right after keeps it idle.
        self.sync_row();
        // The message reached the agent: the profile update it carried is now known to it.
        if let (Ok(_), Some((snapshot, identity))) = (&done, self.announce.take())
            && let Err(error) = context::mark_announced(&self.hub.store, self.cfg.owner(), &snapshot, identity)
        {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't record the profile update");
        }
        if let (Ok(_), Some((snapshot, missing))) = (&done, self.told.take())
            && let Err(error) = context::mark_told(&self.hub.store, self.cfg.owner(), &snapshot, &missing)
        {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't record the paragraphs told");
        }
        if let (Ok(_), Some(sent)) = (&done, self.first_prompt.take())
            && let Err(error) = context::mark_prompted(&self.hub.store, self.cfg.owner(), &sent)
        {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't record the delivered instructions");
        }
        if done.is_ok() {
            self.file_codex_session();
        }
        if let (Some(user), Some(agent), "end_turn") = (self.turn_text.take(), &final_text, stop_reason.as_str()) {
            let turn = crate::chat::naming::Turn { user, agent: agent.clone() };
            if self.cfg.is_group_chat() {
                let _ = self.hub.send_cmd(self.cfg.owner(), super::Cmd::Dream(turn));
            } else {
                let _ = self.dreamer.send(memory::DreamEvent::Turn(turn));
            }
        }
        // A card the turn left open still needs the user between turns.
        let needs = self.needs_after(goes_on.as_ref());
        // Waiting for the network needs no one: the thread reads as working on, with what it waits for.
        let waits_alone = goes_on == Some(Held::Network);
        self.hub.set_runtime(&self.id(), |r| {
            r.status = if waits_alone {
                BotStatus::Working
            } else if needs.is_some() {
                BotStatus::NeedsYou
            } else if failed {
                BotStatus::Failed
            } else {
                BotStatus::Idle
            };
            r.activity = needs.unwrap_or_default();
            r.started_at = None;
            r.lane = None;
            r.message = None;
            r.session = None;
            r.mode_waits = None;
        });
        self.wait_for_sign_in(goes_on.as_ref());
        self.hub.end_turn(&self.cfg.id);
        // A room turn's news comes from the group once the room is done (see `group`).
        let more = self.message_waits();
        // It held back its only answer, a reaction: it said nothing, so there is nothing to tell either.
        let held_back = final_text.is_none() && matches!(reacted, Reacted::Refused);
        // A turn the host started that found nothing worth saying (a follow-up's `(pass)`): the same.
        let passed = final_text.is_none() && host_turn.is_some();
        // Its card already said the user is needed, so the turn that asked doesn't also say it is done.
        if !self.stop_requested
            && !grouped
            && host_turn.is_none_or(HostTurn::alerts)
            && let Some(kind) = turn_alert(failed, &stop_reason, more || held_back || passed)
        {
            // Codync's own compaction answers no one, unless a turn the agent began by itself joined it.
            if unasked && final_text.is_none() {
                analytics::alert_skipped(&self.hub, kind, AlertSkip::Compaction);
                return waits;
            }
            let ours = final_text.is_none();
            let body = final_text.unwrap_or_else(|| match (kind, reacted) {
                (AlertKind::Done, Reacted::With(emoji)) => format!("Reacted {emoji} to your message"),
                (AlertKind::Done, _) => "Finished.".into(),
                _ => "The agent didn't finish.".into(),
            });
            let waiting = (kind == AlertKind::Done)
                .then(|| match goes_on {
                    Some(Held::Choice) => Some(WaitingCard::Alerted),
                    _ => self.card_waits(started_at),
                })
                .flatten();
            let (kind, source, body, ours) = match waiting {
                Some(WaitingCard::Alerted) => {
                    analytics::alert_skipped(&self.hub, kind, AlertSkip::CardWaits);
                    return waits;
                }
                // A login, app or key request sends no alert of its own: this one says the user is needed.
                Some(WaitingCard::Silent { asks, ours }) => (AlertKind::NeedsInput, AlertSource::Card, asks, ours),
                None => (kind, alert_source(host_turn), body, ours),
            };
            let (name, body) = (Words::Theirs(&self.cfg.name), Words::of(&body, ours));
            push::notify(&self.hub, &self.cfg, None, name, body, kind, source, None);
        }
        waits
    }
}

impl Actor {
    /// The card raised in the turn begun at `started_at` (ms) that still waits on the user, if any. A request card
    /// waits in the turn's own chat; a thread's choice waits in its bot's chat (`add_for_user`), where the bot's own
    /// turn must not take it for its own.
    fn card_waits(&self, started_at: Option<i64>) -> Option<WaitingCard> {
        let started_at = started_at?;
        let mark = work::mark(&self.hub.store, &self.cfg);
        let chats = std::iter::once((self.cfg.id.as_str(), None))
            .chain(mark.as_ref().map(|mark| (mark.bot.as_str(), Some(mark.thread()))));
        let mut silent = None;
        for (chat, thread) in chats {
            let cards = self.hub.store.waiting_cards(chat).unwrap_or_else(|error| {
                tracing::warn!(error = format!("{error:#}"), "couldn't read the chat's waiting cards");
                Vec::new()
            });
            let own = |c: &Entry| c.created_at >= started_at && c.data["thread"]["id"].as_str() == thread;
            for card in cards.into_iter().filter(own) {
                if card.data["decision"] == true {
                    return Some(WaitingCard::Alerted);
                }
                if let Some((asks, ours)) = crate::market::requests::asks(&card) {
                    silent = Some(WaitingCard::Silent { asks, ours });
                }
            }
        }
        silent
    }

    /// Says why the running turn ended early; `stopReason` tells scripts (`codync-host send`) without the words.
    pub(super) fn stop_notice(&self, text: &str, reason: &str) {
        self.notice_data(json!({"text": text, "style": NoticeStyle::Info, "stopReason": reason}));
    }

    /// `stop_forced`, with what the turn was doing when its agent ignored the cancel.
    pub(super) fn report_stop_forced(&self) {
        let tools: Vec<Value> = self.tools.values().filter_map(|id| self.hub.store.entry(id)).map(|e| e.data).collect();
        let (tool, streaming) = activity(&tools, &self.seg);
        let silent = self.heard.elapsed().as_secs();
        analytics::stop_forced(&self.hub, &self.cfg.backend, self.adapter_name(), tool, streaming, silent);
    }

    /// Ends what an attempt left open: file shares, the last text, unanswered permission cards (they can't be
    /// answered after the turn) and tool calls the agent never closed out (they'd spin forever in the trace).
    pub(super) fn close_attempt(&mut self, failed: bool) {
        self.files.cancel();
        self.close_seg();
        self.silence_over(analytics::SilenceEnd::Ended);
        self.expire_decisions(crate::chat::decision::Expiry::TurnEnded);
        self.expire_perms();
        self.expire_network_cards();
        self.expire_unbound_kept(true);
        self.expire_action_cards(false);
        let mut unheard = 0;
        for entry_id in self.tools.values() {
            if let Some(mut e) = self.hub.store.entry(entry_id)
                && tool_open(&e.data)
            {
                e.data["status"] = if failed { "failed" } else { "completed" }.into();
                self.hub.set_entry(entry_id, &e.data);
                unheard += usize::from(self.end_unheard(&e.data));
            }
        }
        // A turn cut off cuts its subagents off too: only one that ran to its end should have heard theirs.
        if !failed {
            self.report_steps_closed(StepsClosed::WithTurn, unheard);
        }
    }

    /// The turn's cards of Codync's own actions expire with it (`restarted`: its agent goes with the host).
    pub(super) fn expire_action_cards(&mut self, restarted: bool) {
        self.action_cards.clear();
        crate::actions::turn_ended(&self.hub, &self.cfg.id, restarted);
    }

    /// Expires the permission cards still unanswered: no one can answer them once their turn, or the actor, is
    /// gone, and a pending card would stay in its chat's badge (`Store::badge`).
    pub(super) fn expire_perms(&mut self) {
        // The agent would wait on a card no one can answer any more: its request, dropped, answers `cancelled`.
        for (id, _answer) in self.perms.drain() {
            if let Some(mut e) = self.hub.store.entry(&id) {
                e.data["status"] = "expired".into();
                self.hub.set_entry(&id, &e.data);
            }
        }
    }

    /// The workflow step this turn ran is over: its run goes on from the `output`, or from the `error` that kept it from
    /// one. The step's session goes too, unless the run asks in it again.
    pub(super) fn settle_step(
        &mut self,
        output: Option<&str>,
        error: Option<&str>,
        stopped: bool,
        usage: Option<&Value>,
    ) {
        let Some(step) = self.active_workflow.take() else { return };
        self.routine_deadline = None;
        self.routine_timed_out = false;
        let usage = usage.map(|report| crate::workflows::Usage {
            report,
            cumulative_session: self.turn_session.as_deref().filter(|_| self.cfg.backend == "copilot"),
        });
        if !self.hub.workflows.finish(&self.hub, &step, output, error, stopped, usage) {
            let slot = crate::workflows::session_slot(&step);
            self.set_session(Some(&slot), None);
        }
    }

    /// `turn_finished`, while the turn's start time is still in the runtime.
    pub(super) fn report_turn(&self, stopped: bool, failure: Option<&anyhow::Error>, stop_reason: &str) {
        let outcome = if stopped {
            TurnOutcome::Stopped
        } else if failure.is_some() {
            TurnOutcome::Failed
        } else if stop_reason == "end_turn" {
            TurnOutcome::Done
        } else {
            TurnOutcome::Incomplete
        };
        let started = self.hub.runtime(&self.id()).started_at.unwrap_or_else(now_ms);
        let ms = now_ms() - started;
        let (source, work) = (self.source(), self.task_source.kind());
        let (context_bytes, reminders) = (self.turn_context_bytes, self.turn_reminders);
        let refusal_mentions_limit = self.refusal_mentions_limit;
        let end_turn_mentions_limit = self.end_turn_mentions_limit;
        let adapter = self.adapter_name();
        let turbo = if self.turn_turbo {
            TurboTurn::Active
        } else if !self.cfg.plan
            && codync_agent::turbo::is_mode(&self.cfg.backend, self.cfg.mode.as_deref())
            && self.cfg.command.as_deref().is_none_or(|c| c.trim().is_empty())
        {
            TurboTurn::Requested
        } else {
            TurboTurn::Off
        };
        let end = TurnEnd {
            outcome,
            stop_reason,
            failure,
            source,
            work,
            ms,
            context_bytes,
            reminders,
            patches: self.turn_patches.len(),
            refusal_mentions_limit,
            end_turn_mentions_limit,
            adapter,
            turbo,
            cache: self.in_main_chat().then(|| self.cache_ttl()),
            rebased: (self.in_main_chat() && self.compacting.is_none()).then(|| self.take_rebased()).flatten(),
        };
        analytics::turn_finished(&self.hub, &self.cfg, end);
    }

    /// A turn in a room or on a page that expected to go on in its session got a new one (a reload that failed, a new
    /// agent): its prompt is built again, to say what the session that is gone had read. One a restart cut off isn't
    /// said to another session.
    fn room_prompt_for_new_session(&mut self) -> Option<String> {
        if !self.session_fresh {
            return None;
        }
        let side = self.side().to_owned();
        let turn = self.active_group.as_mut().filter(|g| !g.fresh)?;
        if turn.page.is_cut_off() {
            return None;
        }
        match rounds::lost_session(&self.hub, turn, &side) {
            Ok(()) => Some(turn.prompt.clone()),
            Err(error) => {
                tracing::warn!(bot = self.cfg.id, error = format!("{error:#}"), "couldn't rebuild a group prompt");
                None
            }
        }
    }

    /// In a group chat's room turn, what the user wrote in the room that the turn answers.
    pub(super) fn room_words(&self) -> Option<String> {
        let turn = self.active_group.as_ref().filter(|_| self.cfg.is_group_chat())?;
        let words: Vec<String> = turn
            .answers
            .iter()
            .filter_map(|id| self.hub.store.entry(id))
            .filter_map(|e| e.data["text"].as_str().map(str::to_owned))
            .collect();
        (!words.is_empty()).then(|| words.join("\n\n"))
    }

    /// The turn is a thread's whose task is a routine's run.
    pub(super) fn in_routine(&self) -> bool {
        matches!(self.task_source, Source::Routine { .. })
    }

    /// The turn is the bot's own (a thread on the bot's own work counts): not a room's or a routine's run.
    pub(super) fn in_own_chat(&self) -> bool {
        self.active_group.is_none() && !self.in_routine()
    }

    /// What started the turn that is starting or running. A thread's turn is what its task came from.
    pub(super) fn source(&self) -> TurnSource {
        if self.in_routine() || self.active_workflow.is_some() {
            TurnSource::Routine
        } else if let Some(group) = &self.active_group {
            match group.asked.kind {
                crate::chat::group::TurnKind::Room => TurnSource::Group,
                // As the same turns in the bot's own chat.
                crate::chat::group::TurnKind::Report => TurnSource::Host,
                crate::chat::group::TurnKind::Exchange => TurnSource::Bot,
                crate::chat::group::TurnKind::FollowUp => TurnSource::FollowUp,
                crate::chat::group::TurnKind::Watchdog => TurnSource::Watchdog,
            }
        } else {
            self.host_turn.map_or(TurnSource::User, HostTurn::source)
        }
    }
}

/// What a turn's prompt ends with, for a session whose frozen instructions are `system` and which was already
/// `told` some paragraphs they lack: the paragraphs still owed (returned too, to record once delivered), then, in the
/// bot's own chat with a harness Codync knows (`known`), [`work::EACH_TURN`] unless the whole box brief goes now.
pub(super) fn reminders(system: &str, told: &[Missing], own_chat: bool, known: bool) -> (Vec<Missing>, Vec<String>) {
    let owed: Vec<Missing> = Missing::of(system, own_chat).into_iter().filter(|m| !told.contains(m)).collect();
    let mut texts: Vec<String> = Missing::patch(&owed).into_iter().collect();
    if own_chat && known && !owed.contains(&Missing::Work) {
        texts.push(note(NoteKind::EachTurn, work::EACH_TURN));
    }
    (owed, texts)
}

/// A card a turn left waiting on the user.
enum WaitingCard {
    /// A choice card: its own alert already went out.
    Alerted,
    /// A request card, which sends none: what it asks, in Codync's `ours` words or its bot's.
    Silent { asks: String, ours: bool },
}

/// What Codync says of a turn its agent ended before it was done.
fn cut_short(stop_reason: &str) -> Option<&'static str> {
    match stop_reason {
        "max_tokens" => Some("The agent hit its output limit."),
        "max_turn_requests" => Some("The agent hit its step limit for this turn."),
        "refusal" => Some("The agent declined to continue."),
        _ => None,
    }
}

/// What a turn's end is news of, by who started it: a message of the user's (or work it led to), else the host.
const fn alert_source(host_turn: Option<HostTurn>) -> AlertSource {
    match host_turn {
        None | Some(HostTurn::Opening | HostTurn::Own) => AlertSource::Reply,
        Some(HostTurn::FollowUp) => AlertSource::FollowUp,
        Some(HostTurn::Records { work: true }) => AlertSource::Report,
        Some(HostTurn::Records { work: false }) => AlertSource::Continuation,
    }
}

/// A finished turn alerts once the user's work is done: not when it's `quiet` (their next message
/// is already queued, or it said nothing on purpose). A turn that ended short of `end_turn` always
/// reports the failure.
fn turn_alert(failed: bool, stop_reason: &str, quiet: bool) -> Option<AlertKind> {
    if failed || !matches!(stop_reason, "end_turn" | "cancelled") {
        return Some(AlertKind::Failed);
    }
    (stop_reason == "end_turn" && !quiet).then_some(AlertKind::Done)
}

/// A tool call the agent hasn't closed out yet.
pub(super) fn tool_open(data: &Value) -> bool {
    matches!(data["status"].as_str(), Some("pending" | "in_progress"))
}

/// What a turn was doing: the kind of a tool call still open (given its tool entries' data), and what it was streaming.
fn activity<'a>(tools: &'a [Value], seg: &Seg) -> (Option<&'a str>, Option<SegKind>) {
    let tool = tools.iter().find(|data| tool_open(data)).map(|data| data["toolKind"].as_str().unwrap_or("other"));
    let streaming = match seg {
        Seg::Open { kind, .. } => Some(*kind),
        Seg::None => None,
    };
    (tool, streaming)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_forced_stop_names_what_the_turn_was_doing() {
        let tools = [
            json!({"status": "completed", "toolKind": "read"}),
            json!({"status": "in_progress", "toolKind": "execute"}),
        ];
        assert_eq!(activity(&tools, &Seg::None), (Some("execute"), None));
        assert_eq!(activity(&[json!({"status": "pending"})], &Seg::None), (Some("other"), None));
        let thought = Seg::Open {
            kind: SegKind::Thought,
            entry_id: String::new(),
            buf: String::new(),
            flushed: Instant::now(),
            dirty: false,
            parted: false,
        };
        assert_eq!(activity(&tools[..1], &thought), (None, Some(SegKind::Thought)));
    }

    #[test]
    fn only_finished_threads_alert() {
        assert_eq!(turn_alert(false, "end_turn", false), Some(AlertKind::Done));
        assert_eq!(turn_alert(false, "end_turn", true), None, "next message queued, or a reaction held back");
        assert_eq!(turn_alert(false, "cancelled", false), None);
        assert_eq!(turn_alert(false, "max_turn_requests", false), Some(AlertKind::Failed));
        assert_eq!(turn_alert(true, "error", true), Some(AlertKind::Failed));
    }

    #[test]
    fn a_session_from_before_a_paragraph_hears_it_once() {
        let hub = crate::chat::calls::context::tests::hub();
        let bot = crate::chat::calls::context::tests::bot("b1", "Mika", "/nowhere");
        let current = context::render(&hub.store, &bot);
        let precedence = Missing::patch(&[Missing::Precedence]).expect("owed");
        let each_turn = note(NoteKind::EachTurn, work::EACH_TURN);
        // A thread, a group's turn or a routine's run (not the bot's own chat): the user's settings, nothing else.
        assert_eq!(reminders("", &[], false, true).1, std::slice::from_ref(&precedence));
        let (owed, own) = reminders("", &[], true, true);
        assert_eq!(owed.len(), 5, "{owed:?}");
        assert_eq!(own, [Missing::patch(&owed).expect("owed")], "one warm patch tells them all: {own:?}");
        assert!(own[0].starts_with(&format!("<{} kind=\"instructions\">", Tag::WarmPatch.name())), "{own:?}");
        assert!(!own.contains(&each_turn), "the whole box brief goes instead");
        // Told once: the next turns carry the box's line alone, as a current session's do.
        assert_eq!(reminders("", &owed, true, true), (Vec::new(), vec![each_turn.clone()]));
        assert_eq!(reminders("", &owed, false, true).1, [] as [String; 0]);
        // A session that holds them hears none.
        assert_eq!(reminders(&current, &[], false, true).1, [] as [String; 0]);
        assert_eq!(reminders(&current, &[], true, true).1, [each_turn]);
        assert_eq!(reminders(&current, &[], true, false).1, [] as [String; 0], "a custom command");
        // Rules for messages written before the current ones: the bot's chat server no longer repeats them.
        let stale = current.replace(&crate::chat::outbox::instructions(false), "Older message rules.");
        assert_eq!(reminders(&stale, &[], true, false).0, [Missing::Messages]);

        // What was told stays told across turns, until the instructions are rendered anew.
        let mut old = context::resolve(&hub.store, &bot, "s1").expect("a snapshot");
        old.system = old.system.replace(crate::routines::BRIEF, "");
        hub.store.kv_set("context.b1.s1", &serde_json::to_string(&old).unwrap()).unwrap();
        let (owed, _) = reminders(&old.system, &old.told, true, true);
        assert_eq!(owed, [Missing::FollowUp]);
        context::mark_told(&hub.store, "b1", &old, &[Missing::FollowUp]).unwrap();
        let next = context::resolve(&hub.store, &bot, "s1").unwrap();
        assert!(reminders(&next.system, &next.told, true, true).0.is_empty(), "told once, not each turn");
        let fresh = context::rebase(&hub.store, &bot, "s1").unwrap();
        assert!(fresh.told.is_empty() && fresh.system.contains(crate::routines::BRIEF));
    }
}
